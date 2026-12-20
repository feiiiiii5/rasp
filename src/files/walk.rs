use std::borrow::Cow;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use crossbeam_channel::{Receiver, RecvTimeoutError, SendError, Sender, bounded};
use etcetera::BaseStrategy;
use ignore::overrides::{Override, OverrideBuilder};
use ignore::{WalkBuilder, WalkParallel, WalkState};

use crate::files::config::Config;
use crate::files::dir_entry::DirEntry;
use crate::files::exec;
use crate::files::exit_codes::{ExitCode, merge_exitcodes};
use crate::files::output;
use crate::files::patterns::Patterns;

pub(crate) static FOUND: AtomicUsize = AtomicUsize::new(0);

#[derive(PartialEq)]
enum ReceiverMode {
    Buffering,

    Streaming,
}

#[derive(Debug)]
pub(crate) enum WorkerResult {
    Entry(DirEntry),
    Error(ignore::Error),
}

#[derive(Clone)]
struct Batch {
    items: Arc<Mutex<Option<Vec<WorkerResult>>>>,
}

impl Batch {
    fn new() -> Self {
        Self {
            items: Arc::new(Mutex::new(Some(vec![]))),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Vec<WorkerResult>>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl IntoIterator for Batch {
    type Item = WorkerResult;
    type IntoIter = std::vec::IntoIter<WorkerResult>;

    fn into_iter(self) -> Self::IntoIter {
        self.lock().take().unwrap_or_default().into_iter()
    }
}

struct BatchSender {
    batch: Batch,
    tx: Sender<Batch>,
    limit: usize,
}

impl BatchSender {
    fn new(tx: Sender<Batch>, limit: usize) -> Self {
        Self {
            batch: Batch::new(),
            tx,
            limit,
        }
    }

    const fn needs_flush(&self, batch: Option<&Vec<WorkerResult>>) -> bool {
        match batch {
            Some(vec) => vec.len() >= self.limit,
            None => true,
        }
    }

    fn send(&mut self, item: WorkerResult) -> Result<(), SendError<()>> {
        let mut batch = self.batch.lock();

        if self.needs_flush(batch.as_ref()) {
            drop(batch);
            self.batch = Batch::new();
            batch = self.batch.lock();
        }

        let items = batch.get_or_insert_with(Vec::new);
        items.push(item);
        let first = items.len() == 1;
        drop(batch);

        if first {
            self.tx
                .send(self.batch.clone())
                .map_err(|_| SendError(()))?;
        }

        Ok(())
    }
}

const MAX_BUFFER_LENGTH: usize = 1000;
const DEFAULT_MAX_BUFFER_TIME: Duration = Duration::from_millis(100);

struct ReceiverBuffer<'a, W> {
    config: &'a Config,
    quit_flag: &'a AtomicBool,
    interrupt_flag: &'a AtomicBool,
    rx: Receiver<Batch>,
    stdout: W,
    mode: ReceiverMode,
    deadline: Instant,
    buffer: Vec<DirEntry>,
    num_results: usize,
}

impl<'a, W: Write> ReceiverBuffer<'a, W> {
    fn new(state: &'a WorkerState, rx: Receiver<Batch>, stdout: W) -> Self {
        let config = &state.config;
        let quit_flag = state.quit_flag.as_ref();
        let interrupt_flag = state.interrupt_flag.as_ref();
        let max_buffer_time = config.max_buffer_time.unwrap_or(DEFAULT_MAX_BUFFER_TIME);
        let deadline = Instant::now() + max_buffer_time;

        Self {
            config,
            quit_flag,
            interrupt_flag,
            rx,
            stdout,
            mode: ReceiverMode::Buffering,
            deadline,
            buffer: Vec::with_capacity(MAX_BUFFER_LENGTH),
            num_results: 0,
        }
    }

    fn process(&mut self) -> ExitCode {
        loop {
            if let Err(ec) = self.poll() {
                self.quit_flag.store(true, Ordering::Relaxed);
                return ec;
            }
        }
    }

    fn recv(&self) -> Result<Batch, RecvTimeoutError> {
        match self.mode {
            ReceiverMode::Buffering => self.rx.recv_deadline(self.deadline),
            ReceiverMode::Streaming => Ok(self.rx.recv()?),
        }
    }

    fn poll(&mut self) -> Result<(), ExitCode> {
        match self.recv() {
            Ok(batch) => {
                for result in batch {
                    match result {
                        WorkerResult::Entry(dir_entry) => self.accept(dir_entry)?,
                        WorkerResult::Error(err) => {
                            if self.config.show_filesystem_errors {
                                print_error!("{}", err);
                            }
                        }
                    }
                }

                if self.mode == ReceiverMode::Streaming && self.rx.is_empty() {
                    self.flush()?;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                self.stream()?;
            }
            Err(RecvTimeoutError::Disconnected) => {
                return self.stop();
            }
        }

        Ok(())
    }

    fn accept(&mut self, dir_entry: DirEntry) -> Result<(), ExitCode> {
        if self.config.quiet {
            return Err(ExitCode::HasResults(true));
        }
        match self.mode {
            ReceiverMode::Buffering => {
                self.buffer.push(dir_entry);
                if self.buffer.len() > MAX_BUFFER_LENGTH {
                    self.stream()?;
                }
            }
            ReceiverMode::Streaming => self.print(&dir_entry)?,
        }
        self.num_results += 1;
        FOUND.store(self.num_results, Ordering::Relaxed);
        if let Some(max_results) = self.config.max_results
            && self.num_results >= max_results
        {
            return self.stop();
        }
        Ok(())
    }

    fn print(&mut self, entry: &DirEntry) -> Result<(), ExitCode> {
        if let Err(e) = output::print_entry(&mut self.stdout, entry, self.config)
            && e.kind() != ::std::io::ErrorKind::BrokenPipe
        {
            print_error!("Could not write to output: {}", e);
            return Err(ExitCode::GeneralError);
        }

        if self.interrupt_flag.load(Ordering::Relaxed) {
            _ = self.flush();
            return Err(ExitCode::KilledBySigint);
        }

        Ok(())
    }

    fn stream(&mut self) -> Result<(), ExitCode> {
        self.mode = ReceiverMode::Streaming;

        let buffer = mem::take(&mut self.buffer);
        for path in buffer {
            self.print(&path)?;
        }

        self.flush()
    }

    fn stop(&mut self) -> Result<(), ExitCode> {
        if self.mode == ReceiverMode::Buffering {
            self.buffer.sort();
            self.stream()?;
        }

        if self.config.quiet {
            Err(ExitCode::HasResults(self.num_results > 0))
        } else {
            Err(ExitCode::Success)
        }
    }

    fn flush(&mut self) -> Result<(), ExitCode> {
        if self.stdout.flush().is_err() {
            return Err(ExitCode::GeneralError);
        }
        Ok(())
    }
}

struct WorkerState {
    patterns: Patterns,
    config: Config,
    quit_flag: Arc<AtomicBool>,
    interrupt_flag: Arc<AtomicBool>,
}

impl WorkerState {
    fn new(patterns: Patterns, config: Config) -> Self {
        let quit_flag = Arc::new(AtomicBool::new(false));
        let interrupt_flag = Arc::new(AtomicBool::new(false));

        Self {
            patterns,
            config,
            quit_flag,
            interrupt_flag,
        }
    }

    fn build_overrides(&self, first_path: &Path) -> Result<Override> {
        let config = &self.config;

        let mut builder = OverrideBuilder::new(first_path);

        for pattern in &config.exclude_patterns {
            _ = builder
                .add(pattern)
                .map_err(|e| anyhow!("Malformed exclude pattern: {e}"))?;
        }

        builder
            .build()
            .map_err(|_| anyhow!("Mismatch in exclude patterns"))
    }

    fn build_walker(&self, paths: &[PathBuf]) -> Result<WalkParallel> {
        let Some((first_path, other_paths)) = paths.split_first() else {
            return Err(anyhow!("No valid search paths given."));
        };
        let config = &self.config;
        let overrides = self.build_overrides(first_path)?;

        let mut builder = WalkBuilder::new(first_path);
        _ = builder
            .hidden(config.ignore_hidden)
            .ignore(config.read_fdignore)
            .parents(config.read_parent_ignore && (config.read_fdignore || config.read_vcsignore))
            .git_ignore(config.read_vcsignore)
            .git_global(config.read_vcsignore)
            .git_exclude(config.read_vcsignore)
            .require_git(config.require_git_to_read_vcsignore)
            .overrides(overrides)
            .follow_links(config.follow_links)
            .same_file_system(config.one_file_system)
            .max_depth(config.max_depth);

        if config.read_fdignore {
            _ = builder
                .add_custom_ignore_filename(".fdignore")
                .add_custom_ignore_filename(".raspignore");
        }

        if config.read_global_ignore
            && let Ok(basedirs) = etcetera::choose_base_strategy()
        {
            for global_ignore_file in
                ["fd", "rasp"].map(|tool| basedirs.config_dir().join(tool).join("ignore"))
            {
                if !global_ignore_file.is_file() {
                    continue;
                }
                if let Some(err) = builder.add_ignore(global_ignore_file)
                    && !matches!(err, ignore::Error::Partial(_))
                {
                    print_error!("Malformed pattern in global ignore file. {}.", err);
                }
            }
        }

        for ignore_file in &config.ignore_files {
            if let Some(err) = builder.add_ignore(ignore_file)
                && !matches!(err, ignore::Error::Partial(_))
            {
                print_error!("Malformed pattern in custom ignore file. {}.", err);
            }
        }

        for path in other_paths {
            _ = builder.add(path);
        }

        let walker = builder.threads(config.threads).build_parallel();
        Ok(walker)
    }

    fn receive(&self, rx: Receiver<Batch>) -> ExitCode {
        let config = &self.config;

        if let Some(cmd) = &config.command {
            if cmd.in_batch_mode() {
                exec::batch(rx.into_iter().flatten(), cmd, config)
            } else {
                thread::scope(|scope| {
                    let threads = config.threads;
                    let mut handles = Vec::with_capacity(threads);
                    for _ in 0..threads {
                        let rx = rx.clone();

                        let handle =
                            scope.spawn(|| exec::job(rx.into_iter().flatten(), cmd, config));

                        handles.push(handle);
                    }
                    let exit_codes = handles
                        .into_iter()
                        .map(|handle| handle.join().unwrap_or(ExitCode::GeneralError));
                    merge_exitcodes(exit_codes)
                })
            }
        } else {
            let stdout = io::stdout().lock();
            let stdout = io::BufWriter::new(stdout);

            ReceiverBuffer::new(self, rx, stdout).process()
        }
    }

    fn spawn_senders(&self, walker: WalkParallel, tx: &Sender<Batch>) {
        walker.run(|| {
            let patterns = &self.patterns;
            let config = &self.config;
            let quit_flag = self.quit_flag.as_ref();

            let limit = if config
                .command
                .as_ref()
                .is_some_and(|cmd| !cmd.in_batch_mode() && config.threads > 1)
            {
                1
            } else {
                0x100
            };
            let mut tx = BatchSender::new(tx.clone(), limit);

            Box::new(move |entry| {
                if quit_flag.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }

                if let Ok(e) = &entry {
                    if e.file_type().is_some_and(|t| t.is_dir())
                        && config
                            .ignore_contain
                            .iter()
                            .any(|ic| e.path().join(ic).exists())
                    {
                        return WalkState::Skip;
                    }
                    if e.depth() == 0 {
                        return WalkState::Continue;
                    }
                }
                let entry = match entry {
                    Ok(e) => DirEntry::normal(e),
                    Err(err) => match broken_symlink_from_err(err) {
                        Ok(entry) => entry,
                        Err(err) => {
                            return match tx.send(WorkerResult::Error(err)) {
                                Ok(()) => WalkState::Continue,
                                Err(_) => WalkState::Quit,
                            };
                        }
                    },
                };

                if !accepts(&entry, patterns, config) {
                    return WalkState::Continue;
                }

                if config.is_printing()
                    && let Some(ls_colors) = &config.ls_colors
                {
                    _ = entry.style(ls_colors);
                }

                let send_result = tx.send(WorkerResult::Entry(entry));

                if send_result.is_err() {
                    return WalkState::Quit;
                }

                if config.prune {
                    return WalkState::Skip;
                }

                WalkState::Continue
            })
        });
    }

    fn scan(&self, paths: &[PathBuf]) -> Result<ExitCode> {
        let config = &self.config;
        let walker = self.build_walker(paths)?;

        if config.ls_colors.is_some() && config.is_printing() {
            let quit_flag = Arc::clone(&self.quit_flag);
            let interrupt_flag = Arc::clone(&self.interrupt_flag);

            drop(ctrlc::set_handler(move || {
                quit_flag.store(true, Ordering::Relaxed);
                if interrupt_flag.fetch_or(true, Ordering::Relaxed) {
                    exit_on_second_interrupt();
                }
            }));
        }

        let (tx, rx) = bounded(2 * config.threads);

        let exit_code = thread::scope(|scope| {
            let receiver = scope.spawn(|| self.receive(rx));

            self.spawn_senders(walker, &tx);
            drop(tx);

            receiver.join().unwrap_or(ExitCode::GeneralError)
        });

        if self.interrupt_flag.load(Ordering::Relaxed) {
            Ok(ExitCode::KilledBySigint)
        } else {
            Ok(exit_code)
        }
    }
}

#[expect(
    clippy::exit,
    reason = "a second Ctrl-C must stop the search immediately, as fd does"
)]
fn exit_on_second_interrupt() {
    std::process::exit(130);
}

fn accepts(entry: &DirEntry, patterns: &Patterns, config: &Config) -> bool {
    if let Some(min_depth) = config.min_depth
        && entry.depth().is_none_or(|d| d < min_depth)
    {
        return false;
    }
    let entry_path = entry.path();
    let Some(search_str) = search_str_for_entry(entry_path, config.full_path_base.as_deref())
    else {
        return false;
    };
    if !patterns.matches_path(&search_str) {
        return false;
    }
    if let Some(exts_regex) = &config.extensions
        && !entry_path
            .file_name()
            .is_some_and(|name| exts_regex.is_match(name.as_encoded_bytes()))
    {
        return false;
    }
    if let Some(file_types) = &config.file_types
        && file_types.should_ignore(entry)
    {
        return false;
    }
    #[cfg(unix)]
    if let Some(owner_constraint) = &config.owner_constraint
        && !entry
            .metadata()
            .is_some_and(|metadata| owner_constraint.matches(metadata))
    {
        return false;
    }
    if !config.size_constraints.is_empty() {
        if !entry_path.is_file() {
            return false;
        }
        let Some(metadata) = entry.metadata() else {
            return false;
        };
        let file_size = metadata.len();
        if config
            .size_constraints
            .iter()
            .any(|sc| !sc.is_within(file_size))
        {
            return false;
        }
    }
    if !config.time_constraints.is_empty() {
        let matched = entry
            .metadata()
            .and_then(|metadata| metadata.modified().ok())
            .is_some_and(|modified| {
                config
                    .time_constraints
                    .iter()
                    .all(|tf| tf.applies_to(modified))
            });
        if !matched {
            return false;
        }
    }
    true
}

fn broken_symlink_from_err(mut err: ignore::Error) -> Result<DirEntry, ignore::Error> {
    use ignore::Error::{Io, WithDepth, WithPath};
    let mut depth = None;
    let mut path = None;
    let mut current = &mut err;
    loop {
        match current {
            WithPath { err, path: p } => {
                path = Some(p);
                current = err;
            }
            WithDepth { err, depth: d } => {
                depth = Some(*d);
                current = err;
            }
            Io(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(path) = path
                    && path
                        .symlink_metadata()
                        .is_ok_and(|m| m.file_type().is_symlink())
                {
                    return Ok(DirEntry::broken_symlink(mem::take(path), depth));
                }
                return Err(err);
            }
            _ => return Err(err),
        }
    }
}

fn search_str_for_entry<'a>(
    entry_path: &'a Path,
    full_path_base: Option<&Path>,
) -> Option<Cow<'a, OsStr>> {
    if let Some(cwd) = full_path_base {
        if entry_path.is_absolute() {
            return Some(Cow::Borrowed(entry_path.as_os_str()));
        }
        let path = entry_path.strip_prefix(".").unwrap_or(entry_path);
        Some(Cow::Owned(cwd.join(path).into()))
    } else {
        entry_path.file_name().map(Cow::Borrowed)
    }
}

pub(crate) fn scan(paths: &[PathBuf], patterns: Patterns, config: Config) -> Result<ExitCode> {
    WorkerState::new(patterns, config).scan(paths)
}

#[cfg(test)]
mod tests {
    use super::search_str_for_entry;
    use std::path::{Path, PathBuf};

    #[test]
    fn search_str_for_entry_with_relative_path() {
        let full_path_base = Some(Path::new("/home/user"));
        assert_eq!(
            search_str_for_entry(Path::new("foo/bar"), full_path_base).unwrap(),
            PathBuf::from("/home/user/foo/bar")
        );
    }

    #[test]
    fn search_str_for_entry_strips_dot_prefix() {
        let full_path_base = Some(Path::new("/home/user"));
        assert_eq!(
            search_str_for_entry(Path::new("./foo/bar"), full_path_base).unwrap(),
            PathBuf::from("/home/user/foo/bar")
        );
    }

    #[test]
    fn search_str_for_entry_with_absolute_path() {
        let full_path_base = Some(Path::new("/home/user"));
        assert_eq!(
            search_str_for_entry(Path::new("/absolute/path"), full_path_base).unwrap(),
            PathBuf::from("/absolute/path")
        );
    }

    #[test]
    fn search_str_no_base_dir() {
        assert_eq!(
            search_str_for_entry(Path::new("./foo/bar"), None).unwrap(),
            PathBuf::from("bar")
        );
    }

    #[test]
    fn search_str_no_base_dir_with_plain_relative_path() {
        assert_eq!(
            search_str_for_entry(Path::new("foo/bar"), None).unwrap(),
            PathBuf::from("bar")
        );
    }

    #[test]
    fn search_str_no_base_dir_with_file_in_current_dir() {
        assert_eq!(
            search_str_for_entry(Path::new("foo"), None).unwrap(),
            PathBuf::from("foo")
        );
    }
}
