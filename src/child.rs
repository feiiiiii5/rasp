use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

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

static LIVE: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

const MIB: u64 = 1024 * 1024;

const MEMORY_EVERY: Duration = Duration::from_millis(100);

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
    {
        use std::os::unix::process::CommandExt as _;
        _ = command.process_group(0);
        watch_signals();
    }
    let tool = std::path::Path::new(command.get_program())
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let mut child = crate::tools::managed::spawn(command)?;
    let id = child.id();
    if let Ok(mut live) = LIVE.lock() {
        _ = live.insert(id);
    }
    let writer = stdin.zip(child.stdin.take()).map(|(text, mut pipe)| {
        let text = text.to_owned();
        thread::spawn(move || pipe.write_all(text.as_bytes()))
    });
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let waited = supervise(&mut child, limits);
    if !matches!(waited, Ok(Ok(_))) {
        kill_tree(&mut child);
        drop(child.wait());
    }
    if let Ok(mut live) = LIVE.lock() {
        _ = live.remove(&id);
    }
    if let Some(writer) = writer {
        drop(writer.join());
    }
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    match waited? {
        Ok(status) => Ok(Output {
            status,
            stdout,
            stderr,
        }),
        Err(reason) => Err(Stopped { tool, reason }.into()),
    }
}

fn supervise(child: &mut Child, limits: Limits) -> std::io::Result<Result<ExitStatus, Reason>> {
    let started = Instant::now();
    let mut system = limits.memory.map(|_| sysinfo::System::new());
    let pid = sysinfo::Pid::from_u32(child.id());
    let mut measured = started;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Ok(status));
        }
        if let Some(limit) = limits.time.filter(|limit| started.elapsed() >= *limit) {
            return Ok(Err(Reason::Time(limit)));
        }
        if let (Some(limit), Some(system)) = (limits.memory, system.as_mut())
            && measured.elapsed() >= MEMORY_EVERY
        {
            measured = Instant::now();
            _ = system.refresh_processes_specifics(
                sysinfo::ProcessesToUpdate::Some(&[pid]),
                true,
                sysinfo::ProcessRefreshKind::nothing().with_memory(),
            );
            if system
                .process(pid)
                .is_some_and(|process| process.memory() > limit.saturating_mul(MIB))
            {
                return Ok(Err(Reason::Memory(limit)));
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    kill_group(child.id());
    #[cfg(windows)]
    drop(
        Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
    drop(child.kill());
}

#[cfg(unix)]
fn kill_group(id: u32) {
    if let Ok(pid) = i32::try_from(id) {
        _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}

#[cfg(unix)]
fn watch_signals() {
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
                        if let Ok(live) = LIVE.lock() {
                            live.iter().copied().for_each(kill_group);
                        }
                        drop(signal_hook::low_level::emulate_default_handler(signal));
                    }
                }),
        );
    });
}
