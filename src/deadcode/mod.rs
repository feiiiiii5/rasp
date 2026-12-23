mod discover;
pub(crate) mod glob;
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
use crate::style::plural;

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

struct Target {
    lang: Lang,
    root: PathBuf,
    discovered: bool,
    python_paths: Option<Vec<PathBuf>>,
}

fn targets(args: &DeadcodeArgs, base: &Path, paths: &[PathBuf]) -> Vec<Target> {
    let explicit_python = paths
        .iter()
        .any(|p| p.is_file() && p.extension().is_some_and(|e| e == "py"));
    let mut requested = if args.lang.is_empty() {
        vec![Lang::Js, Lang::Python, Lang::Rust]
    } else {
        args.lang.clone()
    };
    requested.sort();
    requested.dedup();
    let at_base: Vec<Lang> = requested
        .iter()
        .copied()
        .filter(|&lang| discover::has_manifest(base, lang))
        .collect();
    let at = |lang: Lang, root: PathBuf, discovered: bool| Target {
        lang,
        root,
        discovered,
        python_paths: None,
    };
    if !at_base.is_empty() {
        return at_base
            .into_iter()
            .map(|lang| at(lang, base.to_path_buf(), false))
            .collect();
    }
    if explicit_python && requested.contains(&Lang::Python) {
        return vec![at(Lang::Python, base.to_path_buf(), false)];
    }
    let nested = discover::nested(base, &requested);
    let mut found = Vec::new();
    for &lang in &requested {
        match nested.roots.get(&lang) {
            Some(roots) if !roots.is_empty() => {
                found.extend(roots.iter().map(|root| at(lang, root.clone(), true)));
            }
            _ if !args.lang.is_empty() => found.push(at(lang, base.to_path_buf(), false)),
            _ => {}
        }
    }
    if found.is_empty() && requested.contains(&Lang::Python) && !nested.python_files.is_empty() {
        found.push(Target {
            python_paths: Some(nested.python_files),
            ..at(Lang::Python, base.to_path_buf(), true)
        });
    }
    found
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
    let targets = targets(args, &base, &paths);
    let mut report = Report::default();
    let mut err = std::io::stderr();
    if targets.is_empty() {
        drop(writeln!(
            err,
            "rasp deadcode: found no {} in {} or its subfolders, nothing to analyze",
            discover::LOOKED_FOR,
            base.display()
        ));
    }
    for target in targets {
        let lang_started = Instant::now();
        let name = match target.lang {
            Lang::Js => "js",
            Lang::Python => "python",
            Lang::Rust => "rust",
        };
        if !report.langs.contains(&name) {
            report.langs.push(name);
        }
        let label = if target.discovered {
            format!(
                "{name} ({})",
                target
                    .root
                    .strip_prefix(&cwd)
                    .unwrap_or(&target.root)
                    .display()
            )
        } else {
            name.to_owned()
        };
        match target.lang {
            Lang::Js => {
                #[cfg(feature = "js")]
                {
                    let root = if target.discovered {
                        target.root
                    } else {
                        js::root_of(&target.root)?
                    };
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
                        if applied.kept > 0 {
                            writeln!(
                                err,
                                "rasp deadcode: kept {} dependencies because their packages are not installed; install them and run again",
                                applied.kept
                            )?;
                        }
                    }
                    if args.stats {
                        writeln!(
                            err,
                            "{label}: {} in {}, {} known, {} in {}",
                            plural(analysis.files, "file"),
                            plural(analysis.workspaces, "workspace"),
                            plural(js::plugin_count(), "plugin"),
                            plural(issues.len(), "issue"),
                            crate::style::duration(lang_started.elapsed())
                        )?;
                    }
                    report.js.get_or_insert_with(Vec::new).extend(issues);
                }
                #[cfg(not(feature = "js"))]
                anyhow::bail!("this rasp build has no JS support");
            }
            Lang::Python => {
                #[cfg(feature = "python")]
                {
                    let python_paths = target.python_paths.clone().unwrap_or_else(|| {
                        if target.discovered || paths.is_empty() {
                            vec![target.root.clone()]
                        } else {
                            paths.clone()
                        }
                    });
                    let options = PythonOptions {
                        paths: python_paths,
                        min_confidence: args.min_confidence,
                        ignore_names: args.ignore_names.clone(),
                        ignore_decorators: args.ignore_decorators.clone(),
                        exclude: args.exclude_paths.clone(),
                        deps: !args.no_deps && !args.make_whitelist,
                    };
                    let findings = python::analyze(&target.root, &cwd, &options);
                    if args.stats {
                        writeln!(
                            err,
                            "{label}: {} in {}",
                            plural(findings.len(), "finding"),
                            crate::style::duration(lang_started.elapsed())
                        )?;
                    }
                    report.findings.extend(findings);
                }
                #[cfg(not(feature = "python"))]
                anyhow::bail!("this rasp build has no Python support");
            }
            Lang::Rust => {
                let findings = rust::analyze(&target.root, &cwd)?;
                if args.stats {
                    writeln!(
                        err,
                        "{label}: {} in {}",
                        plural(findings.len(), "finding"),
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
    if matches!(
        reporter,
        Reporter::Symbols | Reporter::Compact | Reporter::Markdown
    ) {
        crate::footer::say_beside_data(format!("Found {}", plural(report.total(), "unused item")));
    }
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
