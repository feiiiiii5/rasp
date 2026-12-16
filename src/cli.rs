use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::agents::{self, hook};
use crate::config;
use crate::diagnostic::Severity;
use crate::engine::{self, Request};
use crate::files::{self, FilesArgs};
use crate::fmt;
use crate::lint;
use crate::loc::{self, LocArgs};
use crate::output::{self, Format};
use crate::progress::Spinner;
use crate::rules::{self, CATALOG};
use crate::spell;
use crate::style::Style;

#[derive(Debug, Parser)]
#[command(
    name = "rasp",
    version,
    about = "One fast binary that keeps any project clean",
    propagate_version = true,
    args_conflicts_with_subcommands = true
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    check: CheckArgs,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Run the native checks (the default command)")]
    Check(CheckArgs),
    #[command(about = "List every rule with its default levels")]
    Rules {
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Explain one rule")]
    Explain { rule: String },
    #[command(about = "Format files with the bundled formatters")]
    Fmt(FmtArgs),
    #[command(about = "Lint files with the bundled linters")]
    Lint(CheckArgs),
    #[command(about = "Find misspelled words")]
    Spell(CheckArgs),
    #[command(about = "Print the JSON Schema for rasp.toml")]
    Schema,
    #[command(about = "Run an MCP server over stdio for coding agents")]
    Mcp,
    #[command(about = "Run as a coding agent hook, reading the hook payload on stdin")]
    Hook {
        #[arg(value_enum)]
        agent: hook::Agent,
        #[arg(value_enum)]
        event: hook::Event,
    },
    #[command(about = "Set up rasp in this project")]
    Init {
        #[arg(
            long,
            help = "Wire Claude Code hooks into .claude/settings.json and add rasp to .mcp.json"
        )]
        agents: bool,
    },
    #[command(
        about = "Search file contents with a regex, with full ripgrep parity",
        disable_help_flag = true
    )]
    Grep {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<std::ffi::OsString>,
    },
    #[command(
        about = "Find files and directories by name, like fd",
        args_override_self = true
    )]
    Files(Box<FilesArgs>),
    #[command(about = "Count lines of code per language, like tokei")]
    Loc(LocArgs),
}

#[derive(Debug, Args, Clone)]
pub(crate) struct FmtArgs {
    #[arg(help = "Files or directories to format, defaults to the project root")]
    paths: Vec<PathBuf>,
    #[arg(long, help = "Report unformatted files without writing them")]
    check: bool,
    #[arg(long, num_args = 0..=1, default_missing_value = "HEAD", value_name = "REF", help = "Only format files changed since REF (default HEAD) plus untracked files")]
    changed: Option<String>,
    #[arg(long, help = "Only format files staged in git")]
    staged: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    config: Option<PathBuf>,
    #[arg(long, short, help = "Print only the summary line")]
    quiet: bool,
}

#[derive(Debug, Args, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct CheckArgs {
    #[arg(help = "Files or directories to check, defaults to the project root")]
    paths: Vec<PathBuf>,
    #[arg(long, help = "Apply safe fixes in place")]
    fix: bool,
    #[arg(
        long,
        value_enum,
        help = "Output format, defaults to pretty, or github inside GitHub Actions"
    )]
    format: Option<Format>,
    #[arg(long, num_args = 0..=1, default_missing_value = "HEAD", value_name = "REF", help = "Only check files changed since REF (default HEAD) plus untracked files")]
    changed: Option<String>,
    #[arg(long, help = "Only check files staged in git")]
    staged: bool,
    #[arg(long = "rule", value_name = "ID", help = "Only run these rules")]
    rules: Vec<String>,
    #[arg(long, help = "Path to a rasp.toml")]
    config: Option<PathBuf>,
    #[arg(long, help = "Exit non-zero when warnings are found")]
    deny_warnings: bool,
    #[arg(long, short, help = "Print only the summary line")]
    quiet: bool,
}

pub(crate) fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        None => diagnose(&cli.check, "checking files", engine::run),
        Some(Command::Check(args)) => diagnose(&args, "checking files", engine::run),
        Some(Command::Lint(args)) => diagnose(&args, "linting files", lint::run),
        Some(Command::Spell(args)) => diagnose(&args, "spell checking", spell::run),
        Some(Command::Fmt(args)) => format_files(&args),
        Some(Command::Rules { json }) => list_rules(json),
        Some(Command::Explain { rule }) => explain(&rule),
        Some(Command::Mcp) => agents::mcp::serve(),
        Some(Command::Hook { agent, event }) => hook::run(agent, event),
        Some(Command::Init { agents: true }) => {
            let cwd = std::env::current_dir()?;
            let root = git_toplevel(&cwd).unwrap_or(cwd);
            agents::setup::run(&root)
        }
        Some(Command::Init { agents: false }) => {
            bail!("nothing to set up; run `rasp init --agents` to wire Claude Code hooks and MCP")
        }
        Some(Command::Schema) => {
            let mut out = std::io::stdout().lock();
            out.write_all(SCHEMA.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Some(Command::Grep { args }) => Ok(rasp_grep::main(args)),
        Some(Command::Files(args)) => Ok(files::run(*args)),
        Some(Command::Loc(args)) => loc::run(&args),
    }
}

pub(crate) const SCHEMA: &str = include_str!("../schema/rasp.schema.json");

pub(crate) fn git_files(root: &Path, args: &[&str]) -> Result<Vec<PathBuf>> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .context("cannot run git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| root.join(l))
        .collect())
}

pub(crate) fn git_toplevel(dir: &Path) -> Result<PathBuf> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(dir)
        .output()
        .context("cannot run git")?;
    if !output.status.success() {
        bail!("not inside a git repository");
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}

fn selection(root: &Path, staged: bool, changed: Option<&str>) -> Result<Option<HashSet<PathBuf>>> {
    if !staged && changed.is_none() {
        return Ok(None);
    }
    let top = git_toplevel(root)?;
    let mut files = Vec::new();
    if staged {
        files.extend(git_files(
            &top,
            &["diff", "--cached", "--name-only", "--diff-filter=d"],
        )?);
    }
    if let Some(base) = changed {
        files.extend(git_files(
            &top,
            &["diff", "--name-only", "--diff-filter=d", base],
        )?);
        files.extend(git_files(
            &top,
            &["ls-files", "--others", "--exclude-standard"],
        )?);
    }
    Ok(Some(
        files
            .into_iter()
            .filter_map(|p| p.canonicalize().ok())
            .collect(),
    ))
}

#[derive(Debug)]
struct Scope {
    root: PathBuf,
    config: config::Config,
    paths: Vec<PathBuf>,
    only: Option<HashSet<PathBuf>>,
}

fn scope(
    config_path: Option<&Path>,
    paths: &[PathBuf],
    staged: bool,
    changed: Option<&str>,
) -> Result<Scope> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = config::load(&cwd, config_path)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let paths = paths
        .iter()
        .map(|p| {
            cwd.join(p)
                .canonicalize()
                .with_context(|| format!("no such path {}", p.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let only = selection(&root, staged, changed)?;
    Ok(Scope {
        root,
        config: loaded.config,
        paths,
        only,
    })
}

type Engine = fn(&Request<'_>, &(dyn Fn(usize) + Sync)) -> Result<engine::Outcome>;

fn diagnose(args: &CheckArgs, label: &str, run: Engine) -> Result<ExitCode> {
    let scope = scope(
        args.config.as_deref(),
        &args.paths,
        args.staged,
        args.changed.as_deref(),
    )?;
    let format = args.format.unwrap_or_else(|| {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            Format::Github
        } else {
            Format::Pretty
        }
    });
    let spinner = Spinner::start(label, format == Format::Pretty && !args.quiet);
    let request = Request {
        root: &scope.root,
        config: &scope.config,
        paths: scope.paths,
        only: scope.only,
        fix: args.fix,
        rule_filter: args.rules.clone(),
    };
    let outcome = run(&request, &|done| spinner.files(done))?;
    spinner.finish();
    let mut out = std::io::stdout().lock();
    if args.quiet {
        output::summary(&mut out, &outcome, Style::stdout())?;
    } else {
        output::render(&mut out, format, &outcome, &scope.root.to_string_lossy())?;
    }
    let failed = outcome.count(Severity::Error) > 0
        || (args.deny_warnings && outcome.count(Severity::Warn) > 0);
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn format_files(args: &FmtArgs) -> Result<ExitCode> {
    let scope = scope(
        args.config.as_deref(),
        &args.paths,
        args.staged,
        args.changed.as_deref(),
    )?;
    let spinner = Spinner::start("formatting files", !args.quiet);
    let request = Request {
        root: &scope.root,
        config: &scope.config,
        paths: scope.paths,
        only: scope.only,
        fix: false,
        rule_filter: Vec::new(),
    };
    let report = fmt::run(&request, !args.check, &|done| spinner.files(done))?;
    spinner.finish();
    let mut out = std::io::stdout().lock();
    output::fmt_report(&mut out, &report, args.check, args.quiet, Style::stdout())?;
    let failed = !report.failed.is_empty() || (args.check && !report.changed.is_empty());
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn list_rules(json: bool) -> Result<ExitCode> {
    let mut out = std::io::stdout().lock();
    if json {
        let rows: Vec<_> = CATALOG
            .iter()
            .map(|m| serde_json::json!({ "id": m.id, "summary": m.summary, "recommended": m.recommended, "strict": m.strict, "fixable": m.fixable }))
            .collect();
        serde_json::to_writer_pretty(&mut out, &rows)?;
        writeln!(out)?;
        return Ok(ExitCode::SUCCESS);
    }
    let style = Style::stdout();
    for m in CATALOG {
        let fix = if m.fixable {
            style.green(" fix")
        } else {
            "    ".to_owned()
        };
        writeln!(
            out,
            "{:<22}{:<9}{:<9}{}  {}",
            style.bold(m.id),
            m.recommended.label(),
            m.strict.label(),
            fix,
            style.dim(m.summary)
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

fn explain(rule: &str) -> Result<ExitCode> {
    let Some(meta) = rules::meta(rule) else {
        bail!("unknown rule `{rule}`; run `rasp rules` to list them");
    };
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}\n\n{}\n", meta.id, meta.summary)?;
    writeln!(
        out,
        "recommended preset: {}\nstrict preset:      {}\nautofix:            {}",
        meta.recommended.label(),
        meta.strict.label(),
        if meta.fixable { "yes" } else { "no" }
    )?;
    writeln!(
        out,
        "\nConfigure in rasp.toml:\n\n[rules]\n{} = \"error\"\n\nSuppress one line with a `rasp-ignore {}` comment.",
        meta.id, meta.id
    )?;
    Ok(ExitCode::SUCCESS)
}
