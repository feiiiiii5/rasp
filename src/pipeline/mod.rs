pub(crate) mod cache;
pub(crate) mod config;
mod exec;
mod graph;
pub(crate) mod init;
mod report;

pub(crate) use exec::{parse_lint, resolve_links};

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use clap::Args;
use serde_json::json;

use self::cache::{Cache, KeyParts, Record};
use self::exec::Finished;
use self::graph::{Graph, Node};
use crate::cli::git_toplevel;
use crate::style::{Style, duration, plural};

#[derive(Debug, Args)]
pub(crate) struct Selection {
    #[arg(
        default_value = config::DEFAULT_PIPELINE,
        help = "Task or pipeline to run, such as ci, lint or build#web"
    )]
    target: String,
    #[arg(long, num_args = 0..=1, default_missing_value = "HEAD", value_name = "REF", help = "Only run workspace tasks for packages changed since REF (default HEAD) and their dependents, and pass --affected to built-in steps")]
    affected: Option<String>,
    #[arg(
        long,
        short = 'j',
        value_name = "N",
        help = "Run at most N tasks at once"
    )]
    parallel: Option<usize>,
    #[arg(long, help = "Path to a rasp.toml")]
    config: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct RunArgs {
    #[command(flatten)]
    selection: Selection,
    #[arg(long, help = "Ignore cached results and run every task")]
    force: bool,
    #[arg(long, help = "Neither read nor write the cache")]
    no_cache: bool,
    #[arg(
        long,
        conflicts_with = "no_fail_fast",
        help = "Stop starting new tasks after the first failure"
    )]
    fail_fast: bool,
    #[arg(long, help = "Keep running independent tasks after a failure")]
    no_fail_fast: bool,
    #[arg(
        long = "report",
        value_name = "FORMAT=PATH",
        help = "Write a report file; FORMAT is junit, sarif, gitlab, json or markdown. Repeatable"
    )]
    reports: Vec<String>,
    #[arg(long, help = "Print only the final summary line per task")]
    quiet: bool,
}

#[derive(Debug, Args)]
pub(crate) struct PlanArgs {
    #[command(flatten)]
    selection: Selection,
    #[arg(long, help = "Print the plan as JSON")]
    json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Passed,
    Cached,
    Failed,
    Skipped,
}

impl Status {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Cached => "cached",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Outcome {
    pub(crate) id: String,
    pub(crate) command: String,
    pub(crate) status: Status,
    pub(crate) code: Option<i32>,
    pub(crate) log: String,
    pub(crate) diagnostics: Vec<crate::diagnostic::Diagnostic>,
    pub(crate) failed: Vec<crate::engine::ToolFailure>,
    pub(crate) duration: Duration,
    pub(crate) reason: Option<String>,
}

#[derive(Debug)]
struct Loaded {
    root: PathBuf,
    config: crate::config::Config,
    config_text: String,
}

fn load(selection: &Selection) -> Result<Loaded> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = crate::config::load(&cwd, selection.config.as_deref())?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let config_text = crate::config::FILE_NAMES
        .iter()
        .map(|name| root.join(name))
        .chain(selection.config.clone())
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Loaded {
        root,
        config: loaded.config,
        config_text,
    })
}

fn build(selection: &Selection, loaded: &Loaded, fail_fast: Option<bool>) -> Result<Graph> {
    graph::build(&graph::Options {
        root: &loaded.root,
        config: &loaded.config,
        target: &selection.target,
        affected: selection.affected.as_deref(),
        parallel: selection.parallel,
        fail_fast,
    })
}

fn resolve_base(root: &Path, base: &str) -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "--verify", "-q", &format!("{base}^{{commit}}")])
        .current_dir(git_toplevel(root).unwrap_or_else(|_| root.to_path_buf()))
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map_or_else(
            || base.to_owned(),
            |out| String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        )
}

fn inputs_for(node: &Node) -> Option<Vec<String>> {
    if node.spec.cache == Some(false) {
        return None;
    }
    match (&node.spec.inputs, node.spec.step, &node.spec.run) {
        (Some(inputs), _, _) => Some(inputs.clone()),
        (None, Some(_), None) => Some(vec!["**".to_owned()]),
        (None, None, None) => Some(Vec::new()),
        (None, _, Some(_)) => (node.spec.cache == Some(true)).then(|| vec!["**".to_owned()]),
    }
}

#[derive(Debug)]
struct Keys {
    keys: Vec<Option<String>>,
}

fn affected_base(graph: &Graph, loaded: &Loaded) -> Option<String> {
    graph
        .affected
        .as_ref()
        .map(|scope| resolve_base(&loaded.root, &scope.base))
}

fn node_key(
    graph: &Graph,
    index: usize,
    keys: &[Option<String>],
    loaded: &Loaded,
    base: Option<&String>,
) -> Result<Option<String>> {
    let Some(node) = graph.nodes.get(index) else {
        return Ok(None);
    };
    let Some(inputs) = inputs_for(node) else {
        return Ok(None);
    };
    let dep_keys: Option<Vec<String>> = node
        .deps
        .iter()
        .map(|dep| keys.get(*dep).cloned().flatten())
        .collect();
    let Some(dep_keys) = dep_keys else {
        return Ok(None);
    };
    let inputs_hash = if inputs.is_empty() {
        String::new()
    } else {
        cache::hash_inputs(&node.dir, &inputs, &node.spec.outputs)?.0
    };
    Ok(Some(cache::key(&KeyParts {
        node,
        dep_keys,
        inputs: inputs_hash,
        config: loaded.config_text.clone(),
        extra: base.into_iter().cloned().collect(),
    })?))
}

fn compute_keys(graph: &Graph, loaded: &Loaded) -> Result<Keys> {
    let base = affected_base(graph, loaded);
    let mut keys: Vec<Option<String>> = vec![None; graph.nodes.len()];
    for level in &graph.levels {
        for index in level {
            let key = node_key(graph, *index, &keys, loaded, base.as_ref())?;
            if let Some(slot) = keys.get_mut(*index) {
                *slot = key;
            }
        }
    }
    Ok(Keys { keys })
}

fn relative_dir(root: &Path, dir: &Path) -> String {
    let relative = crate::engine::relative(root, dir);
    if relative.is_empty() {
        ".".to_owned()
    } else {
        relative
    }
}

pub(crate) fn plan(args: &PlanArgs) -> Result<ExitCode> {
    let loaded = load(&args.selection)?;
    let graph = build(&args.selection, &loaded, None)?;
    let keys = compute_keys(&graph, &loaded)?;
    let cache = Cache::new(&loaded.root);
    let status = |index: usize| -> &'static str {
        match keys.keys.get(index).cloned().flatten() {
            None => "uncached",
            Some(key) if cache.load(&key).is_some() => "cached",
            Some(_) => "run",
        }
    };
    let mut out = std::io::stdout().lock();
    if args.json {
        let nodes: Vec<_> = graph
            .levels
            .iter()
            .enumerate()
            .flat_map(|(level, bucket)| bucket.iter().map(move |index| (level, *index)))
            .filter_map(|(level, index)| graph.nodes.get(index).map(|node| (level, index, node)))
            .map(|(level, index, node)| {
                json!({
                    "id": node.id,
                    "task": node.task,
                    "package": node.package,
                    "dir": relative_dir(&loaded.root, &node.dir),
                    "command": node.spec.command_label(),
                    "kind": if node.spec.run.is_some() { "run" } else if node.spec.step.is_some() { "step" } else { "group" },
                    "deps": node.deps.iter().filter_map(|d| graph.nodes.get(*d)).map(|d| d.id.clone()).collect::<Vec<_>>(),
                    "level": level + 1,
                    "inputs": inputs_for(node),
                    "outputs": node.spec.outputs,
                    "key": keys.keys.get(index).cloned().flatten(),
                    "status": status(index),
                })
            })
            .collect();
        let value = json!({
            "target": graph.name,
            "kind": graph.kind.label(),
            "description": graph.description,
            "parallel": graph.parallel,
            "failFast": graph.fail_fast,
            "affected": graph.affected.as_ref().map(|scope| json!({
                "base": scope.base,
                "all": scope.all,
                "packages": scope.packages,
            })),
            "levels": graph.levels.len(),
            "nodes": nodes,
        });
        writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    let style = Style::stdout();
    let would_run = (0..graph.nodes.len())
        .filter(|i| status(*i) != "cached")
        .count();
    crate::footer::say(format!("Planned {}", plural(graph.nodes.len(), "task")));
    writeln!(
        out,
        "{} {}{}: {}, {} would run, {} cached, up to {} at once",
        style.bold(graph.kind.label()),
        style.bold(&graph.name),
        graph
            .description
            .as_deref()
            .map_or_default(|d| format!(" {}", style.dim(&format!("({d})")))),
        plural(graph.nodes.len(), "task"),
        would_run,
        graph.nodes.len() - would_run,
        graph.parallel
    )?;
    if let Some(scope) = &graph.affected {
        let packages: Vec<&str> = scope.packages.iter().map(String::as_str).collect();
        writeln!(
            out,
            "affected since {}: {}",
            scope.base,
            if scope.all {
                "every package (a workspace-wide file changed)".to_owned()
            } else if packages.is_empty() {
                "no workspace packages".to_owned()
            } else {
                packages.join(", ")
            }
        )?;
    }
    let width = graph.nodes.iter().map(|n| n.id.len()).max().unwrap_or(0);
    for (level, bucket) in graph.levels.iter().enumerate() {
        writeln!(out, "{}", style.dim(&format!("level {}", level + 1)))?;
        for index in bucket {
            let Some(node) = graph.nodes.get(*index) else {
                continue;
            };
            let state = match status(*index) {
                "cached" => style.green("cached  "),
                "run" => style.yellow("run     "),
                _ => style.cyan("uncached"),
            };
            let mut line = format!(
                "  {:width$}  {state}  {}",
                node.id,
                style.dim(&node.spec.command_label())
            );
            if !node.deps.is_empty() {
                let deps: Vec<&str> = node
                    .deps
                    .iter()
                    .filter_map(|d| graph.nodes.get(*d))
                    .map(|d| d.id.as_str())
                    .collect();
                _ = write!(line, "  <- {}", deps.join(", "));
            }
            writeln!(out, "{}", line.trim_end())?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Debug)]
struct Message {
    index: usize,
    result: Result<Finished>,
}

#[derive(Debug, Clone, Copy)]
struct Printer {
    style: Style,
    quiet: bool,
    grouped: bool,
}

impl Printer {
    fn print(self, out: &mut dyn std::io::Write, outcome: &Outcome) -> Result<()> {
        let style = self.style;
        let mark = match outcome.status {
            Status::Passed | Status::Cached => style.green("✓"),
            Status::Failed => style.red("✗"),
            Status::Skipped => style.dim("-"),
        };
        let detail = match outcome.status {
            Status::Cached => style.dim("cached"),
            Status::Skipped => style.dim(outcome.reason.as_deref().unwrap_or("skipped")),
            Status::Failed => {
                let verdict = if outcome.failed.is_empty() {
                    "failed".to_owned()
                } else {
                    format!("incomplete: {}", crate::engine::describe(&outcome.failed))
                };
                style.red(&outcome.code.map_or_else(
                    || format!("{verdict}, {}", duration(outcome.duration)),
                    |code| format!("{verdict}, exit {code}, {}", duration(outcome.duration)),
                ))
            }
            Status::Passed => style.dim(&duration(outcome.duration)),
        };
        let body = !self.quiet
            && outcome.status != Status::Skipped
            && (!outcome.log.trim().is_empty() || !outcome.diagnostics.is_empty());
        if self.grouped && body {
            writeln!(out, "::group::{} {}", outcome.id, outcome.status.label())?;
        }
        writeln!(out, "{mark} {} {}", style.bold(&outcome.id), detail)?;
        if body {
            for line in outcome.log.trim_end().lines() {
                writeln!(out, "  {line}")?;
            }
            for d in &outcome.diagnostics {
                writeln!(out, "  {}", crate::output::diagnostic_line(d))?;
            }
        }
        if self.grouped && body {
            writeln!(out, "::endgroup::")?;
        }
        Ok(())
    }
}

fn parse_reports(raw: &[String]) -> Result<Vec<(report::Kind, PathBuf)>> {
    raw.iter()
        .map(|item| {
            let (format, path) = item.split_once('=').with_context(|| {
                format!("--report takes FORMAT=PATH, like junit=rasp.xml, not `{item}`")
            })?;
            Ok((report::Kind::parse(format)?, PathBuf::from(path)))
        })
        .collect()
}

#[derive(Debug)]
struct Scheduler<'a> {
    graph: &'a Graph,
    loaded: &'a Loaded,
    cache: Cache,
    base: Option<String>,
    use_cache: bool,
    force: bool,
    printer: Printer,
    keys: Vec<Option<String>>,
    outcomes: Vec<Option<Outcome>>,
    started: Vec<bool>,
    stopped: bool,
    running: usize,
}

#[derive(Debug, Clone, Copy)]
enum Next {
    Wait,
    Done,
    Start,
}

impl Scheduler<'_> {
    fn finish(
        &mut self,
        out: &mut dyn std::io::Write,
        index: usize,
        outcome: Outcome,
    ) -> Result<()> {
        self.printer.print(out, &outcome)?;
        if let Some(slot) = self.started.get_mut(index) {
            *slot = true;
        }
        if let Some(slot) = self.outcomes.get_mut(index) {
            *slot = Some(outcome);
        }
        Ok(())
    }

    fn skipped(node: &Node, blocked_by: Option<String>) -> Outcome {
        let reason = blocked_by.map_or_else(
            || "skipped after an earlier failure".to_owned(),
            |dep| format!("skipped, {dep} did not pass"),
        );
        Outcome {
            id: node.id.clone(),
            command: node.spec.command_label(),
            status: Status::Skipped,
            code: None,
            log: String::new(),
            diagnostics: Vec::new(),
            failed: Vec::new(),
            duration: Duration::ZERO,
            reason: Some(reason),
        }
    }

    fn cached(
        &self,
        node: &Node,
        key: &str,
        out: &mut dyn std::io::Write,
    ) -> Result<Option<Outcome>> {
        if self.force {
            return Ok(None);
        }
        let Some(record) = self.cache.load(key) else {
            return Ok(None);
        };
        if let Err(error) = self.cache.restore(node, &record) {
            writeln!(
                out,
                "{} {}",
                self.printer.style.yellow("!"),
                self.printer.style.dim(&format!("{}: {error:#}", node.id))
            )?;
            return Ok(None);
        }
        Ok(Some(Outcome {
            id: node.id.clone(),
            command: node.spec.command_label(),
            status: Status::Cached,
            code: Some(0),
            log: record.log,
            diagnostics: record.diagnostics,
            failed: Vec::new(),
            duration: Duration::from_millis(u64::try_from(record.duration_ms).unwrap_or(u64::MAX)),
            reason: None,
        }))
    }

    fn next(&mut self, index: usize, out: &mut dyn std::io::Write) -> Result<Next> {
        let graph = self.graph;
        let Some(node) = graph.nodes.get(index) else {
            return Ok(Next::Wait);
        };
        if self.started.get(index).copied().unwrap_or(true) {
            return Ok(Next::Wait);
        }
        let deps: Vec<Option<&Outcome>> = node
            .deps
            .iter()
            .map(|dep| self.outcomes.get(*dep).and_then(Option::as_ref))
            .collect();
        let blocked_by = deps
            .iter()
            .flatten()
            .find(|o| matches!(o.status, Status::Failed | Status::Skipped))
            .map(|o| o.id.clone());
        if blocked_by.is_some() || self.stopped {
            let outcome = Self::skipped(node, blocked_by);
            self.finish(out, index, outcome)?;
            return Ok(Next::Done);
        }
        if deps.iter().any(Option::is_none) || self.running >= graph.parallel {
            return Ok(Next::Wait);
        }
        let key = if self.use_cache {
            node_key(graph, index, &self.keys, self.loaded, self.base.as_ref())?
        } else {
            None
        };
        if let Some(slot) = self.keys.get_mut(index) {
            slot.clone_from(&key);
        }
        if let Some(key) = &key
            && let Some(outcome) = self.cached(node, key, out)?
        {
            self.finish(out, index, outcome)?;
            return Ok(Next::Done);
        }
        if let Some(slot) = self.started.get_mut(index) {
            *slot = true;
        }
        self.running += 1;
        Ok(Next::Start)
    }

    fn complete(&mut self, out: &mut dyn std::io::Write, message: Message) -> Result<()> {
        self.running -= 1;
        let Some(node) = self.graph.nodes.get(message.index) else {
            return Ok(());
        };
        let finished = message.result.unwrap_or_else(|error| Finished {
            success: false,
            code: None,
            log: format!("{error:#}"),
            diagnostics: Vec::new(),
            failed: Vec::new(),
            duration: Duration::ZERO,
        });
        if finished.success
            && let Some(key) = self.keys.get(message.index).cloned().flatten()
        {
            let mut record = Record {
                key,
                id: node.id.clone(),
                duration_ms: finished.duration.as_millis(),
                log: finished.log.clone(),
                diagnostics: finished.diagnostics.clone(),
                outputs: Vec::new(),
            };
            if let Err(error) = self.cache.store(node, &mut record) {
                writeln!(
                    out,
                    "{} {}",
                    self.printer.style.yellow("!"),
                    self.printer
                        .style
                        .dim(&format!("cannot cache {}: {error:#}", node.id))
                )?;
            }
        }
        if !finished.success && self.graph.fail_fast {
            self.stopped = true;
        }
        let outcome = Outcome {
            id: node.id.clone(),
            command: node.spec.command_label(),
            status: if finished.success {
                Status::Passed
            } else {
                Status::Failed
            },
            code: finished.code,
            log: finished.log,
            diagnostics: finished.diagnostics,
            failed: finished.failed,
            duration: finished.duration,
            reason: None,
        };
        self.finish(out, message.index, outcome)
    }
}

fn write_reports(
    reports: &[(report::Kind, PathBuf)],
    graph: &Graph,
    outcomes: &[Outcome],
    elapsed: Duration,
) -> Result<()> {
    for (kind, path) in reports {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            std::env::current_dir()?.join(path)
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = report::render(*kind, graph, outcomes, elapsed)?;
        crate::write::replace(&path, text)
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(())
}

fn github_report(
    out: &mut dyn std::io::Write,
    graph: &Graph,
    outcomes: &[Outcome],
    elapsed: Duration,
) -> Result<()> {
    let mut diagnostics: Vec<_> = outcomes
        .iter()
        .flat_map(|o| o.diagnostics.clone())
        .collect();
    diagnostics.sort();
    let summary = report::markdown(graph, outcomes, elapsed);
    crate::github::annotate(
        out,
        &format!("rasp run {}", graph.name),
        &diagnostics,
        &std::env::current_dir()?,
        &summary,
        outcomes.iter().any(|o| o.status == Status::Failed),
    )?;
    for outcome in outcomes.iter().filter(|o| o.status == Status::Failed) {
        crate::output::annotation(
            out,
            "error",
            &format!("rasp task {} failed", outcome.id),
            &report::tail(&outcome.log, 20),
        )?;
    }
    crate::output::append_step_summary(&summary)
}

fn worker<'a>(
    index: usize,
    node: &'a Node,
    ctx: &'a exec::Context<'a>,
    sender: mpsc::Sender<Message>,
) -> impl FnOnce() + Send + 'a {
    move || {
        drop(sender.send(Message {
            index,
            result: exec::run(node, ctx),
        }));
    }
}

pub(crate) fn run(args: &RunArgs) -> Result<ExitCode> {
    let reports = parse_reports(&args.reports)?;
    let loaded = load(&args.selection)?;
    let fail_fast = if args.fail_fast {
        Some(true)
    } else if args.no_fail_fast {
        Some(false)
    } else {
        None
    };
    let graph = build(&args.selection, &loaded, fail_fast)?;
    let started = Instant::now();
    let github = std::env::var_os("GITHUB_ACTIONS").is_some();
    let style = Style::stdout();
    let ctx = exec::Context {
        root: &loaded.root,
        affected: args.selection.affected.as_deref(),
    };
    let mut scheduler = Scheduler {
        graph: &graph,
        loaded: &loaded,
        cache: Cache::new(&loaded.root),
        base: affected_base(&graph, &loaded),
        use_cache: !args.no_cache,
        force: args.force,
        printer: Printer {
            style,
            quiet: args.quiet,
            grouped: github,
        },
        keys: vec![None; graph.nodes.len()],
        outcomes: vec![None; graph.nodes.len()],
        started: vec![false; graph.nodes.len()],
        stopped: false,
        running: 0,
    };
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "{} {}: {}, up to {} at once",
        style.bold(&format!("rasp run {}", graph.name)),
        style.dim(graph.kind.label()),
        plural(graph.nodes.len(), "task"),
        graph.parallel
    )?;
    std::thread::scope(|scope| -> Result<()> {
        let (sender, receiver) = mpsc::channel::<Message>();
        loop {
            let mut progressed = true;
            while progressed {
                progressed = false;
                for index in 0..graph.nodes.len() {
                    let next = scheduler.next(index, &mut out)?;
                    progressed |= matches!(next, Next::Done | Next::Start);
                    if matches!(next, Next::Start) {
                        let node = graph.nodes.get(index).context("missing task")?;
                        let _worker = scope.spawn(worker(index, node, &ctx, sender.clone()));
                    }
                }
            }
            if scheduler.running == 0 {
                return Ok(());
            }
            let message = receiver
                .recv()
                .context("a task worker stopped unexpectedly")?;
            scheduler.complete(&mut out, message)?;
        }
    })?;
    let outcomes: Vec<Outcome> = scheduler.outcomes.into_iter().flatten().collect();
    let elapsed = started.elapsed();
    let count = |status: Status| outcomes.iter().filter(|o| o.status == status).count();
    let failed = count(Status::Failed);
    let summary = format!(
        "{} {}: {} passed ({} cached), {} failed, {} skipped in {}",
        graph.kind.label(),
        graph.name,
        count(Status::Passed) + count(Status::Cached),
        count(Status::Cached),
        failed,
        count(Status::Skipped),
        duration(elapsed)
    );
    let mark = if failed > 0 {
        style.red("✗")
    } else {
        style.green("✓")
    };
    writeln!(out, "{mark} {summary}")?;
    if github {
        github_report(&mut out, &graph, &outcomes, elapsed)?;
    }
    write_reports(&reports, &graph, &outcomes, elapsed)?;
    Ok(if failed > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

pub(crate) fn cache_dir(root: &Path) -> PathBuf {
    Cache::new(root).dir
}

pub(crate) fn clean(root: &Path) -> Result<(PathBuf, bool)> {
    let cache = Cache::new(root);
    let removed = cache.clean()?;
    Ok((cache.dir, removed))
}

pub(crate) fn list() -> Result<ExitCode> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = crate::config::load(&cwd, None)?;
    let (pipelines, tasks) = graph::known_targets(&loaded.config);
    let style = Style::stdout();
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", style.bold("pipelines"))?;
    for name in &pipelines {
        let spec = graph::pipeline_spec(&loaded.config, name);
        let detail = spec.map_or_default(|p| p.tasks.join(", "));
        writeln!(out, "  {name:16} {}", style.dim(&detail))?;
    }
    writeln!(out, "{}", style.bold("tasks"))?;
    let described: BTreeMap<String, String> = tasks
        .iter()
        .filter_map(|name| {
            graph::task_spec(&loaded.config, name).map(|t| {
                (
                    name.clone(),
                    t.description.clone().unwrap_or_else(|| t.command_label()),
                )
            })
        })
        .collect();
    for (name, detail) in described {
        writeln!(out, "  {name:16} {}", style.dim(&detail))?;
    }
    if pipelines.is_empty() && tasks.is_empty() {
        bail!("nothing to list");
    }
    crate::footer::say(format!(
        "Listed {} and {}",
        plural(tasks.len(), "task"),
        plural(pipelines.len(), "pipeline")
    ));
    Ok(ExitCode::SUCCESS)
}
