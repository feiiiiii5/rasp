mod glob;
#[cfg(feature = "js")]
mod js;
#[cfg(feature = "python")]
mod python;
mod report;
mod rust;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context as _, Result};
use clap::{Args, ValueEnum};

use self::report::{Report, Reporter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub(crate) enum Lang {
    Js,
    Python,
    Rust,
}

#[derive(Debug, Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct DeadcodeArgs {
    #[arg(
        help = "Directories or files to analyze (Python files given here also act as whitelists); defaults to the project root"
    )]
    paths: Vec<PathBuf>,
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        help = "Languages to analyze, defaults to every language found"
    )]
    lang: Vec<Lang>,
    #[arg(long, value_enum, default_value = "symbols", help = "Output format")]
    reporter: Reporter,
    #[arg(long, help = "Remove unused exports and dependencies in place")]
    fix: bool,
    #[arg(
        long = "fix-type",
        value_delimiter = ',',
        value_name = "TYPE",
        help = "Only fix these issue types: exports, types, dependencies, devDependencies, files"
    )]
    fix_type: Vec<String>,
    #[arg(long, help = "Let --fix delete unused files")]
    allow_remove_files: bool,
    #[arg(
        long,
        help = "JS: analyze only production code (production entries, no tests, no devDependencies)"
    )]
    production: bool,
    #[arg(
        long,
        help = "JS: only count dependencies listed in each workspace itself"
    )]
    strict: bool,
    #[arg(long, help = "JS: report unused exports of entry files too")]
    include_entry_exports: bool,
    #[arg(
        long,
        short = 'W',
        value_name = "NAME",
        help = "JS: only report issues for this workspace (name or directory)"
    )]
    workspace: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "TYPE",
        help = "JS: report only these issue types"
    )]
    include: Vec<String>,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "TYPE",
        help = "JS: skip these issue types"
    )]
    exclude: Vec<String>,
    #[arg(long, help = "JS: report only dependency issues")]
    dependencies: bool,
    #[arg(long, help = "JS: report only export issues")]
    exports: bool,
    #[arg(long, help = "JS: report only unused files")]
    files: bool,
    #[arg(
        long,
        short = 'c',
        value_name = "FILE",
        help = "JS: path to a knip config (knip.json, knip.jsonc, knip.ts)"
    )]
    config: Option<PathBuf>,
    #[arg(long, help = "Exit 0 even when issues are found")]
    no_exit_code: bool,
    #[arg(
        long,
        value_name = "N",
        help = "Exit 0 when the number of issues is at most N"
    )]
    max_issues: Option<usize>,
    #[arg(
        long,
        default_value_t = 0,
        value_name = "N",
        help = "Python: minimum confidence (0-100) for reported code"
    )]
    min_confidence: u8,
    #[arg(long, help = "Python: sort unused code by size")]
    sort_by_size: bool,
    #[arg(long, help = "Python: print a whitelist for the reported code")]
    make_whitelist: bool,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "PATTERN",
        help = "Python: names to ignore (fnmatch patterns)"
    )]
    ignore_names: Vec<String>,
    #[arg(
        long,
        value_delimiter = ',',
        value_name = "PATTERN",
        help = "Python: decorators whose functions and classes are ignored"
    )]
    ignore_decorators: Vec<String>,
    #[arg(
        long = "exclude-path",
        value_delimiter = ',',
        value_name = "PATTERN",
        help = "Python: paths to skip (fnmatch patterns)"
    )]
    exclude_paths: Vec<String>,
    #[arg(long, help = "Python: skip the dependency checks")]
    no_deps: bool,
    #[arg(long, help = "Print timing and counts to stderr")]
    stats: bool,
}

fn detect(root: &Path) -> Vec<Lang> {
    let mut langs = Vec::new();
    if root.join("package.json").is_file() {
        langs.push(Lang::Js);
    }
    let python = [
        "pyproject.toml",
        "setup.py",
        "setup.cfg",
        "requirements.txt",
    ]
    .iter()
    .any(|f| root.join(f).is_file());
    if python {
        langs.push(Lang::Python);
    }
    if root.join("Cargo.toml").is_file() {
        langs.push(Lang::Rust);
    }
    langs
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PythonOptions {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) min_confidence: u8,
    pub(crate) ignore_names: Vec<String>,
    pub(crate) ignore_decorators: Vec<String>,
    pub(crate) exclude: Vec<String>,
    pub(crate) deps: bool,
}

#[expect(
    clippy::too_many_lines,
    reason = "dispatches every language and reporter"
)]
pub(crate) fn run(args: &DeadcodeArgs) -> Result<ExitCode> {
    let started = Instant::now();
    let cwd = dunce::canonicalize(std::env::current_dir()?)?;
    let paths: Vec<PathBuf> = args
        .paths
        .iter()
        .map(|p| {
            dunce::canonicalize(cwd.join(p))
                .with_context(|| format!("no such path {}", p.display()))
        })
        .collect::<Result<_>>()?;
    let base = paths
        .iter()
        .find(|p| p.is_dir())
        .cloned()
        .unwrap_or_else(|| cwd.clone());
    let mut langs = if args.lang.is_empty() {
        let mut found = detect(&base);
        if found.is_empty()
            && paths
                .iter()
                .any(|p| p.extension().is_some_and(|e| e == "py"))
        {
            found.push(Lang::Python);
        }
        found
    } else {
        args.lang.clone()
    };
    langs.sort();
    langs.dedup();
    let mut report = Report::default();
    let mut err = std::io::stderr().lock();
    if langs.is_empty() {
        drop(writeln!(
            err,
            "rasp deadcode: no JS, TS, Python or Rust project in {}, nothing to analyze",
            base.display()
        ));
    }
    for lang in &langs {
        let lang_started = Instant::now();
        match lang {
            Lang::Js => {
                report.langs.push("js");
                #[cfg(feature = "js")]
                {
                    let root = js::root_of(&base)?;
                    let options = js::Options {
                        config: args.config.clone(),
                        production: args.production,
                        strict: args.strict,
                        include_entry_exports: args.include_entry_exports,
                        workspace: args.workspace.clone(),
                        include: args.include.clone(),
                        exclude: args.exclude.clone(),
                        only_dependencies: args.dependencies,
                        only_exports: args.exports,
                        only_files: args.files,
                    };
                    let analysis = js::analyze(&root, &options)?;
                    let mut issues = analysis.issues;
                    for issue in &mut issues {
                        if let Ok(rel) = root.join(&issue.file).strip_prefix(&cwd) {
                            issue.file = rel.to_string_lossy().replace('\\', "/");
                        }
                    }
                    if args.fix {
                        let types: BTreeSet<String> = args.fix_type.iter().cloned().collect();
                        let applied = analysis.fixes.apply(&types, args.allow_remove_files)?;
                        writeln!(
                            err,
                            "rasp deadcode: removed {} exports, {} dependencies and {} files",
                            applied.exports, applied.dependencies, applied.files
                        )?;
                    }
                    if args.stats {
                        writeln!(
                            err,
                            "js: {} files in {} workspaces, {} plugins known, {} issues in {}",
                            analysis.files,
                            analysis.workspaces,
                            js::plugin_count(),
                            issues.len(),
                            crate::style::duration(lang_started.elapsed())
                        )?;
                    }
                    report.js = Some(issues);
                }
                #[cfg(not(feature = "js"))]
                anyhow::bail!("this rasp build has no JS support");
            }
            Lang::Python => {
                report.langs.push("python");
                #[cfg(feature = "python")]
                {
                    let options = PythonOptions {
                        paths: if paths.is_empty() {
                            vec![base.clone()]
                        } else {
                            paths.clone()
                        },
                        min_confidence: args.min_confidence,
                        ignore_names: args.ignore_names.clone(),
                        ignore_decorators: args.ignore_decorators.clone(),
                        exclude: args.exclude_paths.clone(),
                        deps: !args.no_deps && !args.make_whitelist,
                    };
                    let findings = python::analyze(&base, &cwd, &options);
                    if args.stats {
                        writeln!(
                            err,
                            "python: {} findings in {}",
                            findings.len(),
                            crate::style::duration(lang_started.elapsed())
                        )?;
                    }
                    report.findings.extend(findings);
                }
                #[cfg(not(feature = "python"))]
                anyhow::bail!("this rasp build has no Python support");
            }
            Lang::Rust => {
                report.langs.push("rust");
                let findings = rust::analyze(&base, &cwd)?;
                if args.stats {
                    writeln!(
                        err,
                        "rust: {} findings in {}",
                        findings.len(),
                        crate::style::duration(lang_started.elapsed())
                    )?;
                }
                if args.fix {
                    let removed = rust::fix(&findings, &cwd)?;
                    writeln!(err, "rasp deadcode: removed {removed} Rust dependencies")?;
                }
                report.findings.extend(findings);
            }
        }
    }
    let reporter = if args.make_whitelist {
        Reporter::Whitelist
    } else {
        args.reporter
    };
    let mut out = std::io::stdout().lock();
    report::render(&mut out, &report, reporter, args.sort_by_size)?;
    if args.stats {
        writeln!(err, "done in {}", crate::style::duration(started.elapsed()))?;
    }
    let errors = report.errors();
    let failed = !args.no_exit_code && errors > args.max_issues.unwrap_or(0) && !args.fix;
    if reporter == Reporter::Symbols
        && report.total() == 0
        && std::io::IsTerminal::is_terminal(&std::io::stdout())
    {
        writeln!(
            out,
            "{}",
            crate::style::Style::stdout().green("No dead code found")
        )?;
    }
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
