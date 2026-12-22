use std::collections::BTreeSet;
use std::io::{IsTerminal as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use globset::GlobSet;
use regex::Regex;

use super::config::{HookCommand, HookConfig, Skip, SkipWhen};
use super::{commit_msg, git};
use crate::config;
use crate::style::{self, Style};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

const ZERO_SHA: &str = "0000000000000000000000000000000000000000";
const STDIN_HOOKS: &[&str] = &["pre-push", "post-rewrite", "reference-transaction"];
const STAGED_HOOKS: &[&str] = &[
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
];

#[derive(Debug)]
pub(crate) struct Options {
    pub(crate) hook: String,
    pub(crate) args: Vec<String>,
    pub(crate) all_files: bool,
}

#[derive(Debug)]
enum Skipping {
    All,
    Names(BTreeSet<String>),
}

impl Skipping {
    fn from_env() -> Option<Self> {
        let value = std::env::var("RASP_SKIP_HOOKS").ok()?;
        let value = value.trim();
        if value.is_empty() || value == "0" || value.eq_ignore_ascii_case("false") {
            return None;
        }
        if ["1", "true", "all", "*"]
            .iter()
            .any(|all| value.eq_ignore_ascii_case(all))
        {
            return Some(Self::All);
        }
        Some(Self::Names(
            value
                .split(',')
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())
                .collect(),
        ))
    }

    fn skips(&self, name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Names(names) => names.contains(name),
        }
    }
}

#[derive(Debug, Default)]
struct Lists {
    staged: Option<Vec<String>>,
    all: Option<Vec<String>>,
    push: Option<Vec<String>>,
    natural: Option<Vec<String>>,
}

#[derive(Debug)]
struct Context<'a> {
    top: &'a Path,
    hook: &'a str,
    args: &'a [String],
    stdin: Option<Vec<u8>>,
    all_files: bool,
}

impl Context<'_> {
    fn existing(&self, files: Vec<String>) -> Vec<String> {
        let mut seen = BTreeSet::new();
        files
            .into_iter()
            .filter(|file| self.top.join(file).exists())
            .filter(|file| seen.insert(file.clone()))
            .collect()
    }

    fn staged(&self, lists: &mut Lists) -> Result<Vec<String>> {
        if lists.staged.is_none() {
            lists.staged = Some(git::paths(
                self.top,
                &[
                    "diff",
                    "--cached",
                    "--name-only",
                    "-z",
                    "--diff-filter=ACMR",
                ],
            )?);
        }
        Ok(lists.staged.clone().unwrap_or_default())
    }

    fn all(&self, lists: &mut Lists) -> Result<Vec<String>> {
        if lists.all.is_none() {
            let files = git::paths(self.top, &["ls-files", "-z", "--cached"])?;
            lists.all = Some(self.existing(files));
        }
        Ok(lists.all.clone().unwrap_or_default())
    }

    fn push(&self, lists: &mut Lists) -> Result<Vec<String>> {
        if lists.push.is_none() {
            let files = self.push_files()?;
            lists.push = Some(self.existing(files));
        }
        Ok(lists.push.clone().unwrap_or_default())
    }

    fn push_files(&self) -> Result<Vec<String>> {
        let refs = self
            .stdin
            .as_deref()
            .map_or_default(String::from_utf8_lossy);
        let mut files = Vec::new();
        let mut any = false;
        for line in refs.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let [_, local, _, remote] = parts.as_slice() else {
                continue;
            };
            any = true;
            if *local == ZERO_SHA {
                continue;
            }
            if *remote != ZERO_SHA && git::succeeds(self.top, &["cat-file", "-e", remote]) {
                files.extend(git::paths(
                    self.top,
                    &["diff", "--name-only", "-z", remote, local, "--"],
                )?);
            } else {
                files.extend(new_commit_files(self.top, local)?);
            }
        }
        if !any {
            if git::succeeds(self.top, &["rev-parse", "--verify", "-q", "@{upstream}"]) {
                files.extend(git::paths(
                    self.top,
                    &["diff", "--name-only", "-z", "@{upstream}...HEAD", "--"],
                )?);
            } else {
                files.extend(new_commit_files(self.top, "HEAD")?);
            }
        }
        Ok(files)
    }

    fn natural(&self, lists: &mut Lists) -> Result<Vec<String>> {
        if let Some(files) = &lists.natural {
            return Ok(files.clone());
        }
        let files = if self.all_files {
            self.all(lists)?
        } else if STAGED_HOOKS.contains(&self.hook) {
            self.staged(lists)?
        } else if self.hook == "pre-push" {
            self.push(lists)?
        } else if self.hook == "post-checkout" {
            match self.args {
                [previous, next, flag, ..] if flag == "1" && previous != next => {
                    if previous == ZERO_SHA {
                        self.all(lists)?
                    } else {
                        let changed = git::paths(
                            self.top,
                            &["diff", "--name-only", "-z", previous, next, "--"],
                        )?;
                        self.existing(changed)
                    }
                }
                _ => Vec::new(),
            }
        } else if matches!(self.hook, "post-merge" | "post-rewrite") {
            if git::succeeds(self.top, &["rev-parse", "--verify", "-q", "ORIG_HEAD"]) {
                let changed = git::paths(
                    self.top,
                    &["diff", "--name-only", "-z", "ORIG_HEAD", "HEAD", "--"],
                )?;
                self.existing(changed)
            } else {
                Vec::new()
            }
        } else {
            self.all(lists)?
        };
        lists.natural = Some(files.clone());
        Ok(files)
    }
}

fn new_commit_files(top: &Path, tip: &str) -> Result<Vec<String>> {
    git::paths(
        top,
        &[
            "log",
            "--name-only",
            "--format=",
            "-z",
            tip,
            "--not",
            "--remotes",
            "--",
        ],
    )
}

#[derive(Debug)]
struct Filter {
    root: Option<String>,
    glob: Option<GlobSet>,
    exclude: Option<GlobSet>,
    regex: Option<Regex>,
    exclude_regex: Option<Regex>,
}

impl Filter {
    fn new(command: &HookCommand) -> Result<Self> {
        let root = command
            .root
            .as_ref()
            .map(|root| root.trim_matches('/').trim_start_matches("./").to_owned())
            .filter(|root| !root.is_empty() && root != ".");
        let set = |patterns: &[String]| -> Result<Option<GlobSet>> {
            if patterns.is_empty() {
                Ok(None)
            } else {
                Ok(Some(config::globset(patterns)?))
            }
        };
        let compile = |pattern: &Option<String>| -> Result<Option<Regex>> {
            pattern
                .as_deref()
                .map(|p| Regex::new(p).with_context(|| format!("bad regex `{p}`")))
                .transpose()
        };
        Ok(Self {
            root,
            glob: set(&command.glob)?,
            exclude: set(&command.exclude)?,
            regex: compile(&command.regex)?,
            exclude_regex: compile(&command.exclude_regex)?,
        })
    }

    const fn active(&self) -> bool {
        self.root.is_some()
            || self.glob.is_some()
            || self.exclude.is_some()
            || self.regex.is_some()
            || self.exclude_regex.is_some()
    }

    fn relative<'f>(&self, file: &'f str) -> Option<&'f str> {
        self.root.as_ref().map_or(Some(file), |root| {
            file.strip_prefix(root.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
        })
    }

    fn apply(&self, files: &[String]) -> Vec<(String, String)> {
        files
            .iter()
            .filter_map(|file| {
                let relative = self.relative(file)?;
                let keep = self.glob.as_ref().is_none_or(|g| g.is_match(relative))
                    && self.exclude.as_ref().is_none_or(|g| !g.is_match(relative))
                    && self.regex.as_ref().is_none_or(|r| r.is_match(file))
                    && self
                        .exclude_regex
                        .as_ref()
                        .is_none_or(|r| !r.is_match(file));
                keep.then(|| (file.clone(), relative.to_owned()))
            })
            .collect()
    }
}

pub(crate) fn quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:@+,%".contains(&b))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

fn join(files: &[(String, String)]) -> String {
    files
        .iter()
        .map(|(_, relative)| quote(relative))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug)]
enum Plan {
    Skip(String),
    Run(Prepared),
}

#[derive(Debug)]
struct Prepared {
    script: String,
    dir: PathBuf,
    env: Vec<(String, String)>,
    restage: Vec<String>,
}

const FILE_PLACEHOLDERS: &[&str] = &["{staged_files}", "{push_files}", "{all_files}", "{files}"];

fn in_progress(top: &Path, when: SkipWhen) -> bool {
    let names: &[&str] = match when {
        SkipWhen::Merge => &["MERGE_HEAD"],
        SkipWhen::Rebase => &["rebase-merge", "rebase-apply"],
    };
    names
        .iter()
        .any(|name| git::git_path(top, name).is_ok_and(|path| path.exists()))
}

fn plan(
    ctx: &Context<'_>,
    lists: &mut Lists,
    command: &HookCommand,
    label: &str,
    stage_fixed: bool,
    skipping: Option<&Skipping>,
) -> Result<Plan> {
    if skipping.is_some_and(|s| s.skips(label)) {
        return Ok(Plan::Skip("skipped by RASP_SKIP_HOOKS".to_owned()));
    }
    match &command.skip {
        Some(Skip::Always(true)) => return Ok(Plan::Skip("skip = true".to_owned())),
        Some(Skip::When(conditions)) => {
            if let Some(when) = conditions.iter().find(|w| in_progress(ctx.top, **w)) {
                let name = match when {
                    SkipWhen::Merge => "merge",
                    SkipWhen::Rebase => "rebase",
                };
                return Ok(Plan::Skip(format!("{name} in progress")));
            }
        }
        _ => {}
    }
    let filter = Filter::new(command)?;
    let mut script = command.run.clone();
    let mut used_files = false;
    let mut chosen: Vec<(String, String)> = Vec::new();
    for placeholder in FILE_PLACEHOLDERS {
        if !script.contains(placeholder) {
            continue;
        }
        used_files = true;
        let source = match *placeholder {
            "{staged_files}" => ctx.staged(lists)?,
            "{push_files}" => ctx.push(lists)?,
            "{all_files}" => ctx.all(lists)?,
            _ => ctx.natural(lists)?,
        };
        let files = filter.apply(&source);
        if files.is_empty() {
            return Ok(Plan::Skip("no matching files".to_owned()));
        }
        script = script.replace(placeholder, &join(&files));
        chosen.extend(files);
    }
    if !used_files && filter.active() {
        let files = filter.apply(&ctx.natural(lists)?);
        if files.is_empty() {
            return Ok(Plan::Skip("no matching files".to_owned()));
        }
        chosen = files;
    }
    script = script.replace(
        "{0}",
        &ctx.args
            .iter()
            .map(|arg| quote(arg))
            .collect::<Vec<_>>()
            .join(" "),
    );
    for index in 1..=9 {
        let value = ctx.args.get(index - 1).map_or_default(|arg| quote(arg));
        script = script.replace(&format!("{{{index}}}"), &value);
    }
    let restage = if command.stage_fixed.unwrap_or(stage_fixed) {
        let staged: BTreeSet<String> = ctx.staged(lists)?.into_iter().collect();
        let mut candidates: Vec<String> = chosen
            .into_iter()
            .map(|(file, _)| file)
            .filter(|file| staged.contains(file))
            .collect();
        if candidates.is_empty() && !used_files && !filter.active() {
            candidates = staged.into_iter().collect();
        }
        candidates
    } else {
        Vec::new()
    };
    let dir = filter
        .root
        .as_ref()
        .map_or_else(|| ctx.top.to_path_buf(), |root| ctx.top.join(root));
    Ok(Plan::Run(Prepared {
        script,
        dir,
        env: command
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        restage,
    }))
}

pub(crate) fn shell() -> PathBuf {
    if !cfg!(windows) {
        return PathBuf::from("sh");
    }
    let on_path = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("sh.exe"))
            .find(|candidate| candidate.is_file())
    });
    if let Some(found) = on_path {
        return found;
    }
    Command::new("git")
        .arg("--exec-path")
        .output()
        .ok()
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
        .and_then(|exec| {
            exec.ancestors()
                .take(5)
                .map(|dir| dir.join("bin").join("sh.exe"))
                .find(|candidate| candidate.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("sh"))
}

fn path_with_rasp() -> Option<std::ffi::OsString> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut entries: Vec<PathBuf> = std::env::split_paths(&inherited).collect();
    if entries.contains(&dir) {
        return None;
    }
    entries.push(dir);
    std::env::join_paths(entries).ok()
}

fn spawn(ctx: &Context<'_>, prepared: &Prepared, capture: bool) -> Result<Child> {
    let mut command = Command::new(shell());
    _ = command
        .arg("-c")
        .arg(&prepared.script)
        .arg(ctx.hook)
        .args(ctx.args)
        .current_dir(&prepared.dir)
        .env("RASP_HOOK", ctx.hook);
    if let Some(path) = path_with_rasp() {
        _ = command.env("PATH", path);
    }
    _ = command.envs(prepared.env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    if ctx.stdin.is_some() {
        _ = command.stdin(Stdio::piped());
    }
    if capture {
        _ = command.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            _ = command.process_group(0);
        }
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot start {}", shell().display()))?;
    if let (Some(data), Some(mut pipe)) = (ctx.stdin.clone(), child.stdin.take()) {
        drop(std::thread::spawn(move || drop(pipe.write_all(&data))));
    }
    Ok(child)
}

#[derive(Debug)]
enum Status {
    Passed(Duration),
    Failed(Duration, Option<i32>),
    Skipped(String),
    NotRun,
}

#[derive(Debug)]
struct Outcome {
    label: String,
    status: Status,
    output: Vec<u8>,
}

fn run_sequential(
    ctx: &Context<'_>,
    plans: Vec<(String, Plan)>,
    fail_fast: bool,
    style: Style,
    restage: &mut Vec<String>,
) -> Result<Vec<Outcome>> {
    let mut outcomes = Vec::new();
    let mut stop = false;
    for (label, plan) in plans {
        let status = match plan {
            _ if stop => Status::NotRun,
            Plan::Skip(reason) => Status::Skipped(reason),
            Plan::Run(prepared) => {
                announce(style, &label)?;
                let started = Instant::now();
                let status = spawn(ctx, &prepared, false)?.wait()?;
                if status.success() {
                    restage.extend(prepared.restage);
                    Status::Passed(started.elapsed())
                } else {
                    stop = fail_fast;
                    Status::Failed(started.elapsed(), status.code())
                }
            }
        };
        outcomes.push(Outcome {
            label,
            status,
            output: Vec::new(),
        });
    }
    Ok(outcomes)
}

fn announce(style: Style, label: &str) -> Result<()> {
    let mut err = std::io::stderr().lock();
    writeln!(err, "{} {}", style.cyan(">"), style.bold(label))?;
    Ok(())
}

#[derive(Debug)]
struct Running {
    index: usize,
    child: Child,
    started: Instant,
    readers: Vec<std::thread::JoinHandle<Vec<u8>>>,
    restage: Vec<String>,
}

fn drain<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut pipe) = pipe {
            drop(pipe.read_to_end(&mut buffer));
        }
        buffer
    })
}

fn run_parallel(
    ctx: &Context<'_>,
    plans: Vec<(String, Plan)>,
    fail_fast: bool,
    restage: &mut Vec<String>,
) -> Result<Vec<Outcome>> {
    let mut outcomes: Vec<Outcome> = Vec::new();
    let mut running: Vec<Running> = Vec::new();
    for (index, (label, plan)) in plans.into_iter().enumerate() {
        let status = match plan {
            Plan::Skip(reason) => Status::Skipped(reason),
            Plan::Run(prepared) => {
                let mut child = spawn(ctx, &prepared, true)?;
                let readers = vec![drain(child.stdout.take()), drain(child.stderr.take())];
                running.push(Running {
                    index,
                    child,
                    started: Instant::now(),
                    readers,
                    restage: prepared.restage,
                });
                Status::NotRun
            }
        };
        outcomes.push(Outcome {
            label,
            status,
            output: Vec::new(),
        });
    }
    let mut failed = false;
    while !running.is_empty() {
        let mut still = Vec::new();
        for mut job in running {
            let interrupted = INTERRUPTED.load(Ordering::SeqCst);
            match job.child.try_wait()? {
                None if (failed && fail_fast) || interrupted => {
                    terminate(&mut job.child);
                    failed |= interrupted;
                    if let Some(outcome) = outcomes.get_mut(job.index) {
                        outcome.status = Status::NotRun;
                    }
                    drop(job.readers);
                }
                None => still.push(job),
                Some(status) => {
                    let elapsed = job.started.elapsed();
                    let result = if status.success() {
                        restage.append(&mut job.restage);
                        Status::Passed(elapsed)
                    } else {
                        failed = true;
                        Status::Failed(elapsed, status.code())
                    };
                    finish_job(&mut outcomes, job, result);
                }
            }
        }
        running = still;
        if !running.is_empty() {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    Ok(outcomes)
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    #[cfg(windows)]
    drop(
        Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    );
    drop(child.kill());
    drop(child.wait());
}

fn finish_job(outcomes: &mut [Outcome], job: Running, status: Status) {
    let output: Vec<u8> = job
        .readers
        .into_iter()
        .flat_map(|reader| reader.join().unwrap_or_default())
        .collect();
    if let Some(outcome) = outcomes.get_mut(job.index) {
        outcome.status = status;
        outcome.output = output;
    }
}

#[derive(Debug)]
struct Stash {
    patch: PathBuf,
    files: Vec<String>,
}

fn stash_path(top: &Path) -> Result<PathBuf> {
    git::git_path(top, "rasp-unstaged.patch")
}

fn stash_unstaged(top: &Path, staged: &[String]) -> Result<(Option<Stash>, BTreeSet<String>)> {
    let unstaged: BTreeSet<String> = git::paths(top, &["diff", "--name-only", "-z"])?
        .into_iter()
        .collect();
    let partial: Vec<String> = staged
        .iter()
        .filter(|file| unstaged.contains(*file))
        .cloned()
        .collect();
    if partial.is_empty() {
        return Ok((None, unstaged));
    }
    let patch = stash_path(top)?;
    let mut args = vec![
        "diff",
        "--binary",
        "--no-color",
        "--no-ext-diff",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--",
    ];
    args.extend(partial.iter().map(String::as_str));
    let diff = git::output(top, &args)?;
    std::fs::write(&patch, &diff).with_context(|| format!("cannot write {}", patch.display()))?;
    let mut checkout = vec!["checkout", "--"];
    checkout.extend(partial.iter().map(String::as_str));
    drop(git::output(top, &checkout)?);
    let remaining = unstaged
        .into_iter()
        .filter(|file| !partial.contains(file))
        .collect();
    Ok((
        Some(Stash {
            patch,
            files: partial,
        }),
        remaining,
    ))
}

fn restore(top: &Path, stash: &Stash, style: Style) -> Result<bool> {
    let patch = stash.patch.to_string_lossy().into_owned();
    let applied = git::succeeds(top, &["apply", "--whitespace=nowarn", &patch])
        || git::succeeds(
            top,
            &["apply", "--whitespace=nowarn", "--recount", "-C1", &patch],
        );
    let mut err = std::io::stderr().lock();
    if applied {
        drop(std::fs::remove_file(&stash.patch));
        return Ok(true);
    }
    writeln!(
        err,
        "{} could not restore unstaged changes in {} because a hook changed lines on or right next to them; they are saved in {}, apply them with `git apply --3way {}`",
        style.red("error:"),
        stash.files.join(", "),
        patch,
        patch
    )?;
    Ok(false)
}

fn restage_files(top: &Path, candidates: &[String], dirty: &BTreeSet<String>) -> Result<usize> {
    let files: Vec<&str> = candidates
        .iter()
        .filter(|file| !dirty.contains(*file))
        .map(String::as_str)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if files.is_empty() {
        return Ok(0);
    }
    let mut diff = vec!["diff", "--name-only", "-z", "--"];
    diff.extend(files.iter().copied());
    let changed = git::paths(top, &diff)?;
    if changed.is_empty() {
        return Ok(0);
    }
    let mut add = vec!["add", "--"];
    add.extend(changed.iter().map(String::as_str));
    drop(git::output(top, &add)?);
    Ok(changed.len())
}

fn read_stdin(hook: &str) -> Option<Vec<u8>> {
    if !STDIN_HOOKS.contains(&hook) || std::io::stdin().is_terminal() {
        return None;
    }
    let mut data = Vec::new();
    drop(std::io::stdin().read_to_end(&mut data));
    Some(data)
}

pub(crate) fn run(options: &Options) -> Result<ExitCode> {
    let style = Style::detect(std::io::stderr().is_terminal());
    let skipping = Skipping::from_env();
    if skipping.as_ref().is_some_and(|s| s.skips(&options.hook)) {
        return Ok(ExitCode::SUCCESS);
    }
    let cwd = std::env::current_dir()?;
    let top = git::toplevel(&cwd)?;
    let loaded = config::load(&top, None)?;
    let Some(hook) = loaded.config.hooks.get(&options.hook) else {
        return Ok(ExitCode::SUCCESS);
    };
    let stdin = read_stdin(&options.hook);
    let ctx = Context {
        top: &top,
        hook: &options.hook,
        args: &options.args,
        stdin,
        all_files: options.all_files,
    };
    let leftover = stash_path(&top)?;
    if leftover.exists() {
        bail!(
            "a previous hook run left unstaged changes in {}; apply them with `git apply --3way {}` and delete the file",
            leftover.display(),
            leftover.display()
        );
    }
    let problems = match options.args.first() {
        Some(file) if options.hook == "commit-msg" => {
            commit_msg::check(&top, &loaded.config, hook, &top.join(file), style)?
        }
        _ => 0,
    };
    if hook.commands.is_empty() {
        return Ok(if problems > 0 {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        });
    }
    run_commands(&ctx, hook, skipping.as_ref(), problems, style)
}

fn run_commands(
    ctx: &Context<'_>,
    hook: &HookConfig,
    skipping: Option<&Skipping>,
    problems: usize,
    style: Style,
) -> Result<ExitCode> {
    let pre_commit = ctx.hook == "pre-commit";
    let fail_fast = hook.fail_fast.unwrap_or(true);
    if problems > 0 && fail_fast {
        return Ok(ExitCode::from(1));
    }
    let mut lists = Lists::default();
    let stage_fixed = hook.stage_fixed.unwrap_or(pre_commit) && !ctx.all_files;
    let mut plans = Vec::new();
    for (index, command) in hook.commands.iter().enumerate() {
        let label = command.label(index);
        let plan = plan(ctx, &mut lists, command, &label, stage_fixed, skipping)?;
        plans.push((label, plan));
    }
    let any_runs = plans.iter().any(|(_, plan)| matches!(plan, Plan::Run(_)));
    let (stash, dirty) = if pre_commit && any_runs && hook.stash_unstaged.unwrap_or(true) {
        let staged = ctx.staged(&mut lists)?;
        stash_unstaged(ctx.top, &staged)?
    } else if stage_fixed {
        let dirty = git::paths(ctx.top, &["diff", "--name-only", "-z"])?
            .into_iter()
            .collect();
        (None, dirty)
    } else {
        (None, BTreeSet::new())
    };
    drop(ctrlc::set_handler(|| {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }));
    let mut err = std::io::stderr().lock();
    writeln!(err, "{} {}", style.dim("rasp hooks"), style.bold(ctx.hook))?;
    drop(err);
    let started = Instant::now();
    let mut restage = Vec::new();
    let outcomes = if hook.parallel {
        run_parallel(ctx, plans, fail_fast, &mut restage)
    } else {
        run_sequential(ctx, plans, fail_fast, style, &mut restage)
    };
    let failed = outcomes.as_ref().map_or(true, |outcomes| {
        outcomes
            .iter()
            .any(|o| matches!(o.status, Status::Failed(..)))
    });
    let restaged = if failed {
        0
    } else {
        restage_files(ctx.top, &restage, &dirty)?
    };
    let restored = match &stash {
        Some(stash) => restore(ctx.top, stash, style)?,
        None => true,
    };
    let outcomes = outcomes?;
    report(&outcomes, restaged, started.elapsed(), style)?;
    Ok(if failed || !restored || problems > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn report(outcomes: &[Outcome], restaged: usize, elapsed: Duration, style: Style) -> Result<()> {
    let mut err = std::io::stderr().lock();
    for outcome in outcomes {
        if !outcome.output.is_empty() {
            writeln!(err, "{} {}", style.cyan(">"), style.bold(&outcome.label))?;
            err.write_all(&outcome.output)?;
            if !outcome.output.ends_with(b"\n") {
                writeln!(err)?;
            }
        }
    }
    for outcome in outcomes {
        let line = match &outcome.status {
            Status::Passed(took) => format!(
                "  {} {} {}",
                style.green("pass"),
                outcome.label,
                style.dim(&style::duration(*took))
            ),
            Status::Failed(took, code) => format!(
                "  {} {} {}",
                style.red("fail"),
                outcome.label,
                style.dim(&code.map_or_else(
                    || format!("killed, {}", style::duration(*took)),
                    |code| format!("exit {code}, {}", style::duration(*took)),
                ))
            ),
            Status::Skipped(reason) => format!(
                "  {} {} {}",
                style.dim("skip"),
                outcome.label,
                style.dim(&format!("({reason})"))
            ),
            Status::NotRun => format!(
                "  {} {} {}",
                style.dim("stop"),
                outcome.label,
                style.dim("(not run after a failure)")
            ),
        };
        writeln!(err, "{line}")?;
    }
    if restaged > 0 {
        writeln!(
            err,
            "  {} {}",
            style.yellow("restaged"),
            style::plural(restaged, "fixed file")
        )?;
    }
    let ran = outcomes
        .iter()
        .filter(|outcome| !matches!(outcome.status, Status::Skipped(_) | Status::NotRun))
        .count();
    writeln!(
        err,
        "{}",
        style::timing(
            style,
            &format!("Ran {}", style::plural(ran, "command")),
            elapsed
        )
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quotes_only_when_needed() {
        assert_eq!(quote("src/a.ts"), "src/a.ts", "plain");
        assert_eq!(quote("a b.ts"), "'a b.ts'", "space");
        assert_eq!(quote("it's"), r"'it'\''s'", "quote");
        assert_eq!(quote(""), "''", "empty");
    }
}
