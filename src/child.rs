use std::collections::BTreeMap;
use std::io::{BufReader, ErrorKind, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{
    Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Output, Stdio,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::process_tree::ProcessTree;
#[cfg(unix)]
use crate::process_tree::{ask_to_end, kill_group};

const SPAWNED: &str = "RASP_SPAWNED_BY_RASP";

pub(crate) fn rasp() -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    _ = command.env(SPAWNED, "1");
    Ok(command)
}

#[cfg(target_os = "linux")]
pub(crate) fn end_with_parent() {
    if std::env::var_os(SPAWNED).is_some() {
        _ = nix::sys::prctl::set_pdeathsig(nix::sys::signal::Signal::SIGTERM);
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) const fn end_with_parent() {}

pub(crate) struct Finished {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

pub(crate) enum Outcome {
    Finished(Finished),
    Missing,
    TimedOut,
    Failed(String),
}

pub(crate) fn run(command: &mut Command, limit: Duration) -> Outcome {
    _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => return Outcome::Missing,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    match wait(&mut child, limit) {
        Ok(Some(status)) => Outcome::Finished(Finished {
            status,
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        }),
        Ok(None) => Outcome::TimedOut,
        Err(error) => Outcome::Failed(error),
    }
}

pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            drop(pipe.read_to_end(&mut bytes));
        }
        bytes
    })
}

fn wait(child: &mut Child, limit: Duration) -> Result<Option<ExitStatus>, String> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) if started.elapsed() >= limit => {
                drop(child.kill());
                drop(child.wait());
                return Ok(None);
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(error) => return Err(error.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    time: Option<Duration>,
    memory: Option<u64>,
}

static LIMITS: OnceLock<crate::config::Limits> = OnceLock::new();

struct Running {
    pid: Option<u32>,
    tool: String,
    filter: bool,
    rss: u64,
}

static RUNNING: Mutex<BTreeMap<u64, Running>> = Mutex::new(BTreeMap::new());

static COMPANIONS: Mutex<BTreeMap<u32, PathBuf>> = Mutex::new(BTreeMap::new());

static PEAKS: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

static SLOTS: AtomicU64 = AtomicU64::new(0);

const MIB: u64 = 1024 * 1024;

const LEAST: u64 = 600 * MIB;

const LEAST_JAVA: u64 = 2300 * MIB;

const GRACE: Duration = Duration::from_secs(2);

const ADMIT_EVERY: Duration = Duration::from_millis(20);

const MEMORY_EVERY: Duration = Duration::from_millis(100);

pub(crate) fn run_unless(
    command: &mut Command,
    cancelled: &AtomicBool,
) -> std::io::Result<Option<Finished>> {
    let mut child = ProcessTree::foreground(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let stdout = drain(child.take_stdout());
    let stderr = drain(child.take_stderr());
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if cancelled.load(Ordering::Acquire) {
            end(&mut child)?;
            break None;
        }
        thread::sleep(Duration::from_millis(5));
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    Ok(status.map(|status| Finished {
        status,
        stdout,
        stderr,
    }))
}

fn end(child: &mut ProcessTree) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGTERM,
        );
        let asked = Instant::now();
        while asked.elapsed() < GRACE {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    child.kill();
    Ok(())
}

#[cfg(not(target_os = "linux"))]
const SCAN_SHARE: u32 = 20;

pub(crate) fn configure(limits: crate::config::Limits) {
    _ = LIMITS.set(limits);
}

impl Limits {
    pub(crate) fn per_file(files: usize) -> Self {
        let configured = LIMITS.get().copied().unwrap_or_default();
        let files = u32::try_from(files.max(1)).unwrap_or(u32::MAX);
        Self {
            time: (configured.timeout > 0)
                .then(|| Duration::from_secs(configured.timeout).saturating_mul(files)),
            memory: (configured.memory > 0).then_some(configured.memory),
        }
    }

    pub(crate) fn per_batch(files: usize) -> Self {
        let (alone, all) = (Self::per_file(1), Self::per_file(files));
        let shared = alone
            .time
            .zip(all.time)
            .map(|(alone, all)| all.min(alone + all / 64));
        Self {
            time: shared,
            memory: all.memory,
        }
    }

    pub(crate) fn seconds(self) -> Option<u64> {
        self.time.map(|time| time.as_secs())
    }

    pub(crate) fn timed_out(self, program: &Path) -> anyhow::Error {
        Stopped {
            tool: tool_name(program),
            reason: Reason::Time(self.time.unwrap_or_default()),
        }
        .into()
    }
}

fn tool_name(program: &Path) -> String {
    program
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

#[derive(Debug, Clone)]
pub(crate) struct Stopped {
    tool: String,
    reason: Reason,
}

#[derive(Debug, Clone, Copy)]
enum Reason {
    Time(Duration),
    Memory(u64),
}

impl Stopped {
    pub(crate) const fn ran_out_of_time(&self) -> bool {
        matches!(self.reason, Reason::Time(_))
    }
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.reason {
            Reason::Time(limit) => write!(f, "{} timed out after {}s", self.tool, limit.as_secs()),
            Reason::Memory(limit) => {
                write!(f, "{} used more than {limit} MiB of memory", self.tool)
            }
        }
    }
}

impl std::error::Error for Stopped {}

pub(crate) fn output(
    command: &mut Command,
    stdin: Option<&str>,
    limits: Limits,
) -> anyhow::Result<Output> {
    _ = command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    watch_signals();
    let tool = tool_name(Path::new(command.get_program()));
    let mut needed = 0;
    loop {
        let slot = admit(&tool, stdin.is_some(), needed);
        match attempt(command, stdin, limits, slot, &tool)? {
            Ok(output) => return Ok(output),
            Err(End::Crowded(rss)) => needed = needed.max(rss),
            Err(End::Stopped(reason)) => return Err(Stopped { tool, reason }.into()),
        }
    }
}

pub(crate) fn converse<T: Send>(
    command: &mut Command,
    limits: Limits,
    talk: impl FnOnce(ChildStdin, BufReader<ChildStdout>) -> anyhow::Result<T> + Send,
) -> anyhow::Result<T> {
    _ = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    watch_signals();
    let tool = tool_name(Path::new(command.get_program()));
    let slot = admit(&tool, false, 0);
    let mut child = start(command, slot)?;
    let pipes = child.take_stdin().zip(child.take_stdout());
    let stderr = drain(child.take_stderr());
    let answered = AtomicBool::new(false);
    let (waited, talked) = thread::scope(|scope| {
        let talking = scope.spawn(|| {
            let talked = pipes.map(|(input, output)| talk(input, BufReader::new(output)));
            answered.store(true, Ordering::Release);
            talked
        });
        let waited = supervise(&mut child, limits, slot, &tool, Some(&answered));
        child.kill();
        (waited, talking.join().ok().flatten())
    });
    release(slot);
    let ended = Instant::now();
    while !stderr.is_finished() && ended.elapsed() < GRACE {
        thread::sleep(pause(ended.elapsed()));
    }
    let stderr = if stderr.is_finished() {
        stderr.join().unwrap_or_default()
    } else {
        Vec::new()
    };
    match (talked, waited?) {
        (Some(Ok(answer)), _) => Ok(answer),
        (_, Err(End::Stopped(reason))) => Err(Stopped { tool, reason }.into()),
        (Some(Err(error)), _) => match String::from_utf8_lossy(&stderr).trim() {
            "" => Err(error),
            said => Err(anyhow::anyhow!("{error:#}: {said}")),
        },
        (None, _) => Err(anyhow::anyhow!("{tool} stopped before it answered")),
    }
}

fn start(command: &mut Command, slot: u64) -> std::io::Result<ProcessTree> {
    let child = crate::tools::managed::spawn(command).inspect_err(|_| release(slot))?;
    if let Some(running) = RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&slot)
    {
        running.pid = Some(child.id());
    }
    Ok(child)
}

fn attempt(
    command: &mut Command,
    stdin: Option<&str>,
    limits: Limits,
    slot: u64,
    tool: &str,
) -> std::io::Result<Result<Output, End>> {
    let mut child = start(command, slot)?;
    let writer = stdin.zip(child.take_stdin()).map(|(text, mut pipe)| {
        let text = text.to_owned();
        thread::spawn(move || pipe.write_all(text.as_bytes()))
    });
    let stdout = drain(child.take_stdout());
    let stderr = drain(child.take_stderr());
    let waited = supervise(&mut child, limits, slot, tool, None);
    if !matches!(waited, Ok(Ok(_))) {
        child.kill();
    }
    release(slot);
    if let Some(writer) = writer {
        drop(writer.join());
    }
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    Ok(waited?.map(|status| Output {
        status,
        stdout,
        stderr,
    }))
}

enum End {
    Stopped(Reason),
    Crowded(u64),
}

fn pause(running: Duration) -> Duration {
    running
        .div_f32(10.0)
        .clamp(Duration::from_micros(500), Duration::from_millis(10))
}

fn supervise(
    child: &mut ProcessTree,
    limits: Limits,
    slot: u64,
    tool: &str,
    answered: Option<&AtomicBool>,
) -> std::io::Result<Result<ExitStatus, End>> {
    let started = Instant::now();
    let mut silent = None;
    let watched = limits.memory.is_some() || budget().is_some();
    let mut measured = started;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Ok(status));
        }
        if answered.is_some_and(|answered| answered.load(Ordering::Acquire))
            && silent.get_or_insert_with(Instant::now).elapsed() >= GRACE
        {
            child.kill();
        }
        if let Some(limit) = limits.time.filter(|limit| started.elapsed() >= *limit) {
            return Ok(Err(End::Stopped(Reason::Time(limit))));
        }
        if watched && measured.elapsed() >= MEMORY_EVERY {
            measured = Instant::now();
            let rss = group_memory(child.id());
            record(slot, tool, rss);
            if let Some(limit) = limits
                .memory
                .filter(|limit| rss > limit.saturating_mul(MIB))
            {
                return Ok(Err(End::Stopped(Reason::Memory(limit))));
            }
            if gives_way(slot) {
                return Ok(Err(End::Crowded(rss)));
            }
        }
        thread::sleep(pause(started.elapsed()));
    }
}

fn memory_only() -> sysinfo::ProcessRefreshKind {
    sysinfo::ProcessRefreshKind::nothing()
        .without_tasks()
        .with_memory()
}

#[cfg(target_os = "linux")]
fn process_ids() -> Vec<u32> {
    std::fs::read_dir("/proc").map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        },
    )
}

#[cfg(target_os = "linux")]
fn group_memory(leader: u32) -> u64 {
    static LISTED: Mutex<Option<(Instant, Vec<u32>)>> = Mutex::new(None);
    let mut listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    let fresh = listed
        .take()
        .filter(|(listed_at, _)| listed_at.elapsed() < MEMORY_EVERY)
        .unwrap_or_else(|| (Instant::now(), process_ids()));
    let members: Vec<sysinfo::Pid> = fresh
        .1
        .iter()
        .filter(|pid| in_group(**pid, leader))
        .map(|pid| sysinfo::Pid::from_u32(*pid))
        .collect();
    *listed = Some(fresh);
    drop(listed);
    let mut system = sysinfo::System::new();
    _ = system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&members),
        true,
        memory_only(),
    );
    members
        .iter()
        .filter_map(|pid| system.process(*pid))
        .map(sysinfo::Process::memory)
        .fold(0, u64::saturating_add)
}

#[cfg(not(target_os = "linux"))]
fn group_memory(leader: u32) -> u64 {
    struct Sample {
        system: sysinfo::System,
        stale_at: Instant,
    }
    static SAMPLE: Mutex<Option<Sample>> = Mutex::new(None);
    let mut slot = SAMPLE.lock().unwrap_or_else(PoisonError::into_inner);
    let sample = slot.get_or_insert_with(|| Sample {
        system: sysinfo::System::new(),
        stale_at: Instant::now(),
    });
    let started = Instant::now();
    if started >= sample.stale_at {
        _ = sample.system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::All,
            true,
            memory_only(),
        );
        let spent = started.elapsed();
        sample.stale_at = started + MEMORY_EVERY.max(spent.saturating_mul(SCAN_SHARE));
    }
    let total = group_total(&sample.system, leader);
    drop(slot);
    total
}

#[cfg(unix)]
fn in_group(pid: u32, leader: u32) -> bool {
    let (Ok(pid), Ok(leader)) = (i32::try_from(pid), i32::try_from(leader)) else {
        return false;
    };
    nix::unistd::getpgid(Some(nix::unistd::Pid::from_raw(pid)))
        == Ok(nix::unistd::Pid::from_raw(leader))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn group_total(system: &sysinfo::System, leader: u32) -> u64 {
    system
        .processes()
        .iter()
        .filter(|(pid, _)| in_group(pid.as_u32(), leader))
        .map(|(_, process)| process.memory())
        .fold(0, u64::saturating_add)
}

#[cfg(windows)]
fn group_total(system: &sysinfo::System, leader: u32) -> u64 {
    let mut family = std::collections::BTreeSet::from([sysinfo::Pid::from_u32(leader)]);
    loop {
        let known = family.len();
        let children: Vec<sysinfo::Pid> = system
            .processes()
            .iter()
            .filter(|(_, process)| process.parent().is_some_and(|pid| family.contains(&pid)))
            .map(|(pid, _)| *pid)
            .collect();
        family.extend(children);
        if family.len() == known {
            break;
        }
    }
    family
        .iter()
        .filter_map(|pid| system.process(*pid))
        .map(sysinfo::Process::memory)
        .fold(0, u64::saturating_add)
}

fn budget() -> Option<u64> {
    static BUDGET: OnceLock<Option<u64>> = OnceLock::new();
    *BUDGET.get_or_init(
        || match LIMITS.get().and_then(|limits| limits.total_memory) {
            Some(0) => None,
            Some(mib) => Some(mib.saturating_mul(MIB)),
            None => {
                let mut system = sysinfo::System::new();
                system.refresh_memory();
                let machine = Some(system.total_memory()).filter(|total| *total > 0)?;
                let container = system.cgroup_limits().map(|limits| limits.total_memory);
                Some(half_available(machine, container))
            }
        },
    )
}

fn half_available(machine: u64, container: Option<u64>) -> u64 {
    container
        .map_or(machine, |limit| limit.min(machine))
        .div_euclid(2)
}

fn gives_way(slot: u64) -> bool {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let used = running
        .values()
        .map(|running| running.rss)
        .fold(0_u64, u64::saturating_add);
    let newest = running.iter().rfind(|(_, running)| running.filter);
    running.len() > 1
        && newest.is_some_and(|(newest, _)| *newest == slot)
        && budget().is_some_and(|budget| used > budget)
}

fn admit(tool: &str, filter: bool, needed: u64) -> u64 {
    let slot = SLOTS.fetch_add(1, Ordering::Relaxed);
    while !try_admit(slot, tool, filter, needed) {
        thread::sleep(ADMIT_EVERY);
    }
    slot
}

fn try_admit(slot: u64, tool: &str, filter: bool, needed: u64) -> bool {
    let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    let fitting = {
        let peaks = PEAKS.lock().unwrap_or_else(PoisonError::into_inner);
        let live: Vec<(&str, u64)> = running
            .values()
            .map(|running| (running.tool.as_str(), running.rss))
            .collect();
        fits(&live, &peaks, tool, needed, budget())
    };
    if fitting {
        drop(running.insert(
            slot,
            Running {
                pid: None,
                tool: tool.to_owned(),
                filter,
                rss: 0,
            },
        ));
    }
    drop(running);
    fitting
}

fn fits(
    live: &[(&str, u64)],
    peaks: &BTreeMap<String, u64>,
    tool: &str,
    needed: u64,
    budget: Option<u64>,
) -> bool {
    let Some(budget) = budget else {
        return true;
    };
    if live.is_empty() {
        return true;
    }
    let estimate = |tool: &str| {
        let least = if tool == "java" { LEAST_JAVA } else { LEAST };
        peaks.get(tool).copied().unwrap_or(0).max(least)
    };
    let reserved = live
        .iter()
        .map(|(tool, rss)| (*rss).max(estimate(tool)))
        .fold(0_u64, u64::saturating_add);
    reserved.saturating_add(estimate(tool).max(needed)) <= budget
}

fn record(slot: u64, tool: &str, rss: u64) {
    if let Some(running) = RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&slot)
    {
        running.rss = rss;
        if running.filter {
            return;
        }
    }
    _ = PEAKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(tool.to_owned())
        .and_modify(|peak| *peak = (*peak).max(rss))
        .or_insert(rss);
}

fn release(slot: u64) {
    drop(
        RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&slot),
    );
}

fn unused_folder() -> PathBuf {
    use std::hash::{BuildHasher as _, Hasher as _};
    let random = std::hash::RandomState::new().build_hasher().finish();
    let name = format!("rasp-{:08x}", random >> 32_u32);
    let usual = std::env::temp_dir();
    let short = Path::new("/tmp").join(&name);
    if cfg!(unix)
        && usual.as_os_str().len() > LONGEST_TEMPORARY
        && private_folder(&short).is_ok()
        && std::fs::remove_dir(&short).is_ok()
    {
        return short;
    }
    usual.join(name)
}

#[cfg(unix)]
pub(crate) fn private_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
pub(crate) fn private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().create(path)
}

const LONGEST_TEMPORARY: usize = 40;

const TIDY_WITHIN: Duration = Duration::from_secs(5);

fn let_them_tidy(companions: &[(u32, &Path)]) {
    let mut left: Vec<(sysinfo::Pid, &Path, usize)> = companions
        .iter()
        .map(|(id, folder)| (sysinfo::Pid::from_u32(*id), *folder, 0))
        .collect();
    let mut system = sysinfo::System::new();
    let started = Instant::now();
    while started.elapsed() < TIDY_WITHIN {
        let pids: Vec<sysinfo::Pid> = left.iter().map(|(pid, ..)| *pid).collect();
        _ = system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&pids),
            true,
            sysinfo::ProcessRefreshKind::nothing().without_tasks(),
        );
        left.retain_mut(|(pid, folder, gone)| {
            *gone = if folder.exists() { 0 } else { *gone + 1 };
            *gone < GONE_FOR
                && system
                    .process(*pid)
                    .is_some_and(|process| process.status() != sysinfo::ProcessStatus::Zombie)
        });
        if left.is_empty() {
            break;
        }
        thread::sleep(CLEAR_EVERY);
    }
}

const CLEAR_WITHIN: Duration = Duration::from_secs(10);

const CLEAR_EVERY: Duration = Duration::from_millis(25);

const GONE_FOR: usize = 4;

fn clear(folder: &Path) {
    let started = Instant::now();
    let mut gone = 0;
    while gone < GONE_FOR && started.elapsed() < CLEAR_WITHIN {
        if let Err(error) = std::fs::remove_dir_all(folder)
            && error.kind() == ErrorKind::NotFound
            && !folder.exists()
        {
            gone += 1;
        } else {
            gone = 0;
        }
        if gone < GONE_FOR {
            thread::sleep(CLEAR_EVERY);
        }
    }
}

#[derive(Debug)]
pub(crate) struct Companion {
    tree: ProcessTree,
    scratch: PathBuf,
    requests: Option<ChildStdin>,
}

impl Companion {
    pub(crate) fn start(
        command: impl FnOnce(&Path) -> std::io::Result<Command>,
    ) -> std::io::Result<Self> {
        watch_signals();
        let mut companions = COMPANIONS.lock().unwrap_or_else(PoisonError::into_inner);
        let scratch = unused_folder();
        let mut command = command(&scratch)?;
        let tree = crate::tools::managed::spawn(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )
        .inspect_err(|_| drop(std::fs::remove_dir_all(&scratch)))?;
        #[cfg(windows)]
        tree.keep_background_processes();
        drop(companions.insert(tree.id(), scratch.clone()));
        drop(companions);
        Ok(Self {
            tree,
            scratch,
            requests: None,
        })
    }

    pub(crate) fn pipes(&mut self) -> Option<(ChildStdout, ChildStderr)> {
        self.requests = self.tree.take_stdin();
        self.tree.take_stdout().zip(self.tree.take_stderr())
    }

    pub(crate) fn ask(&mut self, request: &[u8]) -> std::io::Result<()> {
        let requests = self.requests.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        requests.write_all(request)?;
        requests.flush()
    }

    pub(crate) fn end(&mut self) {
        let mut companions = COMPANIONS.lock().unwrap_or_else(PoisonError::into_inner);
        if companions.remove(&self.tree.id()).is_some() {
            drop(self.requests.take());
            #[cfg(unix)]
            ask_to_end(self.tree.id());
            let_them_tidy(&[(self.tree.id(), &self.scratch)]);
            self.tree.kill();
            clear(&self.scratch);
        }
        drop(companions);
    }
}

impl Drop for Companion {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(not(unix))]
pub(crate) const fn watch_signals() {}

#[cfg(unix)]
pub(crate) fn watch_signals() {
    static WATCHING: std::sync::Once = std::sync::Once::new();
    WATCHING.call_once(|| {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGHUP]) else {
            return;
        };
        drop(
            thread::Builder::new()
                .name("rasp-signals".to_owned())
                .spawn(move || {
                    if let Some(signal) = signals.forever().next() {
                        if let Ok(running) = RUNNING.lock() {
                            running
                                .values()
                                .filter_map(|running| running.pid)
                                .for_each(kill_group);
                        }
                        let companions = COMPANIONS.lock().unwrap_or_else(PoisonError::into_inner);
                        companions.keys().copied().for_each(ask_to_end);
                        let all: Vec<(u32, &Path)> = companions
                            .iter()
                            .map(|(id, folder)| (*id, folder.as_path()))
                            .collect();
                        let_them_tidy(&all);
                        companions.keys().copied().for_each(kill_group);
                        companions.values().for_each(|folder| clear(folder));
                        let _written = rasp_write::wait_and_block();
                        drop(signal_hook::low_level::emulate_default_handler(signal));
                        drop(companions);
                    }
                }),
        );
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use super::{LEAST_JAVA, MIB, fits, half_available, pause};

    #[test]
    fn a_quick_child_is_noticed_as_soon_as_it_ends() {
        let ends_after = |run: Duration| {
            let mut at = Duration::ZERO;
            while at < run {
                at += pause(at);
            }
            at.saturating_sub(run)
        };
        assert!(ends_after(Duration::from_millis(4)) < Duration::from_millis(1));
        assert!(ends_after(Duration::from_millis(12)) < Duration::from_millis(2));
        assert_eq!(pause(Duration::from_secs(5)), Duration::from_millis(10));
    }

    #[test]
    fn a_child_starts_only_while_the_running_ones_and_it_fit_the_budget() {
        let mut peaks = BTreeMap::new();
        let budget = Some(2048 * MIB);
        assert!(fits(&[], &peaks, "clang-tidy", 0, Some(MIB)));
        assert!(fits(
            &[("clang-tidy", 50 * MIB)],
            &peaks,
            "clang-tidy",
            0,
            budget
        ));
        assert!(fits(
            &[("clang-tidy", 50 * MIB), ("clang-tidy", 50 * MIB)],
            &peaks,
            "clang-tidy",
            0,
            budget
        ));
        assert!(!fits(
            &[
                ("clang-tidy", 50 * MIB),
                ("clang-tidy", 50 * MIB),
                ("clang-tidy", 50 * MIB)
            ],
            &peaks,
            "clang-tidy",
            0,
            budget
        ));
        assert!(!fits(
            &[("clang-tidy", 1200 * MIB), ("clang-tidy", 300 * MIB)],
            &peaks,
            "clang-tidy",
            0,
            budget
        ));
        _ = peaks.insert("clang-tidy".to_owned(), 1500 * MIB);
        assert!(!fits(
            &[("clang-tidy", 100 * MIB)],
            &peaks,
            "clang-tidy",
            0,
            budget
        ));
        assert!(fits(&[("shfmt", 10 * MIB)], &peaks, "shfmt", 0, budget));
        assert!(fits(
            &[("clang-tidy", 4096 * MIB), ("clang-tidy", 4096 * MIB)],
            &peaks,
            "clang-tidy",
            0,
            None
        ));
    }

    #[test]
    fn a_container_limit_below_the_machine_sets_the_budget() {
        assert_eq!(half_available(32768 * MIB, None), 16384 * MIB);
        assert_eq!(half_available(32768 * MIB, Some(2048 * MIB)), 1024 * MIB);
        assert_eq!(half_available(32768 * MIB, Some(u64::MAX)), 16384 * MIB);
    }

    #[test]
    fn a_child_that_gave_way_waits_for_the_memory_it_had_reached() {
        let peaks = BTreeMap::new();
        let budget = Some(4096 * MIB);
        let live = [("clang-format", 2048 * MIB)];
        assert!(fits(&live, &peaks, "clang-format", 0, budget));
        assert!(!fits(&live, &peaks, "clang-format", 2100 * MIB, budget));
        assert!(fits(&[], &peaks, "clang-format", 9000 * MIB, budget));
    }

    #[test]
    fn java_processes_started_together_reserve_what_one_grows_to() {
        let peaks = BTreeMap::from([("java".to_owned(), 40 * MIB)]);
        let budget = Some(3 * LEAST_JAVA);
        let running = [("java", 0), ("java", 40 * MIB), ("java", 0)];
        assert!(fits(&running[..2], &peaks, "java", 0, budget));
        assert!(!fits(&running, &peaks, "java", 0, budget));
        assert!(fits(&[], &peaks, "java", 0, Some(MIB)));
    }
}
