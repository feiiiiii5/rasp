#[cfg(feature = "js")]
mod ast;
pub(crate) mod check;
pub(crate) mod config;
pub(crate) mod discover;
pub(crate) mod extract;
pub(crate) mod formats;
pub(crate) mod message;
pub(crate) mod plural;
pub(crate) mod split;
pub(crate) mod translate;
pub(crate) mod usage;
pub(crate) mod write;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result};
use clap::{Args, Subcommand};

use check::LoadedBundle;

use crate::diagnostic::Severity;
use crate::output::{self, Format};
use crate::style::Style;

pub(crate) use check::rule_summary;

#[derive(Debug, Subcommand)]
pub(crate) enum I18nCommand {
    #[command(about = "Verify every locale is complete and consistent with the source locale")]
    Check(CheckArgs),
    #[command(
        about = "Find hardcoded user-facing strings in JSX, TSX, Vue and Svelte and move them into the source locale"
    )]
    Extract(ExtractArgs),
    #[command(
        about = "Split a large locale JSON file into namespace files by key prefix or by route"
    )]
    Split(SplitArgs),
    #[command(about = "Merge namespace JSON files back into one locale file")]
    Merge(MergeArgs),
    #[command(
        about = "Hand missing translations to a coding agent, validate its reply and write it"
    )]
    Translate(TranslateArgs),
}

#[derive(Debug, Args, Clone)]
pub(crate) struct ExtractArgs {
    #[arg(help = "Files or directories to scan, defaults to the project root")]
    pub(crate) paths: Vec<PathBuf>,
    #[arg(
        long,
        help = "Rewrite the files to translation calls and add the keys to the source locale"
    )]
    pub(crate) write: bool,
    #[arg(long, help = "Exit non-zero when hardcoded strings are found")]
    pub(crate) check: bool,
    #[arg(
        long,
        help = "Locale file that receives new keys, defaults to the source locale file"
    )]
    pub(crate) catalog: Option<PathBuf>,
    #[arg(long, help = "Translation function for JSX, default t")]
    pub(crate) function: Option<String>,
    #[arg(long, help = "Print the findings as JSON")]
    pub(crate) json: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct SplitArgs {
    #[arg(help = "The locale JSON file to split")]
    pub(crate) file: PathBuf,
    #[arg(
        long,
        value_enum,
        default_value = "prefix",
        help = "Group keys by their leading segments or by the routes that use them"
    )]
    pub(crate) by: split::By,
    #[arg(
        long,
        default_value_t = 1,
        help = "How many leading key segments name a namespace"
    )]
    pub(crate) depth: usize,
    #[arg(
        long,
        help = "Directory for the namespace files, defaults to a folder named after the file"
    )]
    pub(crate) out: Option<PathBuf>,
    #[arg(long, help = "Keep the full key path inside each namespace file")]
    pub(crate) keep_prefix: bool,
    #[arg(
        long,
        help = "Split the matching file of every other locale the same way"
    )]
    pub(crate) all_locales: bool,
    #[arg(long, help = "Delete the original file after splitting")]
    pub(crate) remove: bool,
    #[arg(long, help = "Show the plan without writing")]
    pub(crate) dry_run: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct MergeArgs {
    #[arg(help = "Directory of namespace JSON files")]
    pub(crate) dir: PathBuf,
    #[arg(long, help = "Output file, defaults to the directory name with .json")]
    pub(crate) out: Option<PathBuf>,
    #[arg(
        long,
        help = "The files already hold full key paths, as written by split --keep-prefix or --by route"
    )]
    pub(crate) keep_prefix: bool,
    #[arg(long, help = "Show the result without writing")]
    pub(crate) dry_run: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct TranslateArgs {
    #[arg(
        long,
        help = "Agent to run: claude, codex, gemini, cursor-agent, opencode, qwen, copilot, amp or one from [i18n.translate.agents]"
    )]
    pub(crate) agent: Option<String>,
    #[arg(long = "locale", value_name = "LOCALE", help = "Only these locales")]
    pub(crate) locales: Vec<String>,
    #[arg(
        long = "key",
        value_name = "GLOB",
        help = "Only keys matching these globs"
    )]
    pub(crate) keys: Vec<String>,
    #[arg(long, help = "Also retranslate values identical to the source")]
    pub(crate) include_untranslated: bool,
    #[arg(long, help = "Skip values marked fuzzy or needing review")]
    pub(crate) skip_fuzzy: bool,
    #[arg(long, help = "Print the generated prompt and exit")]
    pub(crate) print_prompt: bool,
    #[arg(
        long,
        value_name = "FILE",
        help = "Validate and write an agent reply saved in FILE instead of running an agent"
    )]
    pub(crate) apply: Option<PathBuf>,
    #[arg(long, help = "Validate without writing")]
    pub(crate) dry_run: bool,
    #[arg(long, short, help = "Run without prompts, for CI")]
    pub(crate) yes: bool,
    #[arg(long, help = "Keys per agent call")]
    pub(crate) batch_size: Option<usize>,
    #[arg(long, help = "List the agents found on PATH and exit")]
    pub(crate) list_agents: bool,
    #[arg(long, help = "Print the result as JSON")]
    pub(crate) json: bool,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
}

#[derive(Debug, Args, Clone)]
pub(crate) struct CheckArgs {
    #[arg(
        long,
        value_enum,
        help = "Output format, defaults to pretty, or github inside GitHub Actions"
    )]
    pub(crate) format: Option<Format>,
    #[arg(long, help = "Path to a rasp.toml")]
    pub(crate) config: Option<PathBuf>,
    #[arg(long, help = "Exit non-zero when warnings are found")]
    pub(crate) deny_warnings: bool,
    #[arg(
        long,
        short,
        help = "Print only the problem count; machine formats print in full"
    )]
    pub(crate) quiet: bool,
    #[arg(long, help = "Skip scanning code for used and unused keys")]
    pub(crate) no_usage: bool,
    #[arg(
        long = "locale",
        value_name = "LOCALE",
        help = "Only check these locales"
    )]
    pub(crate) locales: Vec<String>,
}

pub(crate) struct Context {
    pub(crate) root: PathBuf,
    pub(crate) config: crate::config::Config,
}

pub(crate) fn context(config_path: Option<&Path>) -> Result<Context> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = crate::config::load(&cwd, config_path)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    Ok(Context {
        root,
        config: loaded.config,
    })
}

pub(crate) fn command(command: I18nCommand) -> Result<ExitCode> {
    match command {
        I18nCommand::Check(args) => run_check(&args),
        I18nCommand::Extract(args) => run_extract(&args),
        I18nCommand::Split(args) => run_split(&args),
        I18nCommand::Merge(args) => run_merge(&args),
        I18nCommand::Translate(args) => run_translate(&args),
    }
}

fn default_format(format: Option<Format>) -> Format {
    format.unwrap_or_else(|| {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            Format::Github
        } else {
            Format::Pretty
        }
    })
}

fn pick_locales(ctx: &mut Context, locales: &[String]) -> Result<()> {
    if locales.is_empty() {
        return Ok(());
    }
    let mut every = ctx.config.clone();
    every.i18n.locales.clear();
    let found: std::collections::BTreeSet<String> = discover::discover(&ctx.root, &every)?
        .bundles
        .iter()
        .flat_map(|bundle| bundle.files.iter().filter_map(|f| f.locale.clone()))
        .filter(|l| l != discover::SOURCE_MARKER && l != discover::TEMPLATE_MARKER)
        .collect();
    let unknown: Vec<&str> = locales
        .iter()
        .filter(|l| !found.contains(*l))
        .map(String::as_str)
        .collect();
    if !found.is_empty() && !unknown.is_empty() {
        anyhow::bail!(
            "unknown locale {}; found {}",
            unknown.join(", "),
            found.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    ctx.config.i18n.locales = locales.to_vec();
    Ok(())
}

fn run_check(args: &CheckArgs) -> Result<ExitCode> {
    let mut ctx = context(args.config.as_deref())?;
    pick_locales(&mut ctx, &args.locales)?;
    let format = default_format(args.format);
    let report = check::run(&ctx.root, &ctx.config, !args.no_usage)?;
    let mut out = std::io::stdout().lock();
    let style = Style::stdout();
    if report.bundles.is_empty() && format == Format::Pretty {
        writeln!(
            out,
            "{} no locale files found; set [i18n] paths in rasp.toml if they use a custom layout",
            style.yellow("!")
        )?;
        crate::footer::say("Found no locale files");
        return Ok(ExitCode::SUCCESS);
    }
    if args.quiet {
        output::render_quiet(
            &mut out,
            format,
            &report.outcome,
            &ctx.root.to_string_lossy(),
        )?;
    } else if format == Format::Pretty {
        output::findings(&mut out, &report.outcome, style)?;
        print_stats(&mut out, &report, style)?;
        output::summary(&mut out, &report.outcome, style)?;
    } else {
        output::render(
            &mut out,
            format,
            &report.outcome,
            &ctx.root.to_string_lossy(),
        )?;
    }
    let failed = report.outcome.count(Severity::Error) > 0
        || (args.deny_warnings && report.outcome.count(Severity::Warn) > 0);
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn print_stats(out: &mut dyn Write, report: &check::Report, style: Style) -> Result<()> {
    if report.stats.is_empty() {
        return Ok(());
    }
    for bundle in &report.bundles {
        let framework = bundle
            .bundle
            .framework
            .map_or_default(|f| format!(" ({f})"));
        writeln!(
            out,
            "{}{}  source {}",
            style.bold(&bundle.bundle.template),
            style.dim(&framework),
            LoadedBundle::display_locale(&bundle.source)
        )?;
        for stat in report
            .stats
            .iter()
            .filter(|s| s.bundle == bundle.bundle.template)
        {
            let percent = if stat.total == 0 {
                100.0
            } else {
                f64::from(u32::try_from(stat.translated).unwrap_or(u32::MAX)) * 100.0
                    / f64::from(u32::try_from(stat.total).unwrap_or(u32::MAX).max(1))
            };
            let line = format!(
                "  {:<10} {:>6.1}%  {}/{} translated",
                stat.locale, percent, stat.translated, stat.total
            );
            if stat.translated == stat.total {
                writeln!(out, "{}", style.green(&line))?;
            } else {
                writeln!(out, "{line}")?;
            }
        }
    }
    writeln!(out)?;
    Ok(())
}

pub(crate) fn source_catalog(
    root: &Path,
    config: &crate::config::Config,
    explicit: Option<PathBuf>,
) -> Result<Option<(PathBuf, formats::Kind, String)>> {
    if let Some(path) = explicit {
        let kind = formats::Kind::from_path(&path)
            .ok_or_else(|| anyhow::anyhow!("{} is not a supported locale file", path.display()))?;
        let locale = config
            .i18n
            .source
            .clone()
            .unwrap_or_else(|| "en".to_owned());
        return Ok(Some((path, kind, locale)));
    }
    let project = discover::discover(root, config)?;
    let mut errors = Vec::new();
    let bundles = check::load(&project, &config.i18n, &mut errors);
    for bundle in &bundles {
        if !bundle.bundle.kind.key_based() {
            continue;
        }
        if let Some((_, namespace)) = bundle
            .locales
            .get(&bundle.source)
            .and_then(|n| n.iter().next())
            && let Some((_, path)) = namespace.files.first()
        {
            let locale = LoadedBundle::plural_locale(&bundle.source, &config.i18n).to_owned();
            return Ok(Some((path.clone(), bundle.bundle.kind, locale)));
        }
    }
    Ok(None)
}

#[expect(
    clippy::too_many_lines,
    reason = "prints the plan, rewrites files and reports in the order the user reads them"
)]
fn run_extract(args: &ExtractArgs) -> Result<ExitCode> {
    let ctx = context(args.config.as_deref())?;
    let i18n = &ctx.config.i18n;
    let cwd = std::env::current_dir()?.canonicalize()?;
    let roots: Vec<PathBuf> = if args.paths.is_empty() {
        vec![ctx.root.clone()]
    } else {
        args.paths
            .iter()
            .map(|p| {
                cwd.join(p)
                    .canonicalize()
                    .with_context(|| format!("no such path {}", p.display()))
            })
            .collect::<Result<_>>()?
    };
    let mut ignored = vec![
        "**/*.test.*".to_owned(),
        "**/*.spec.*".to_owned(),
        "**/*.stories.*".to_owned(),
        "**/*.d.ts".to_owned(),
    ];
    ignored.extend(i18n.extract.ignore.iter().cloned());
    let ignored = crate::config::globset(&ignored)?;
    let files: Vec<(PathBuf, String)> = discover::code_files(&ctx.root, &ctx.config)?
        .into_iter()
        .filter(|(path, rel)| {
            extract::syntax_of(path).is_some()
                && !ignored.is_match(rel)
                && roots.iter().any(|r| path.starts_with(r))
        })
        .collect();
    let explicit = args.catalog.as_deref().map_or_else(
        || {
            i18n.extract
                .catalog
                .as_deref()
                .map(|path| ctx.root.join(path))
        },
        |path| Some(cwd.join(path)),
    );
    let catalog = source_catalog(&ctx.root, &ctx.config, explicit)?;
    let separator = i18n.separator();
    let existing: std::collections::BTreeMap<String, String> = match &catalog {
        Some((path, kind, locale)) if path.exists() => {
            let doc = formats::parse(*kind, &formats::read_text(path)?, Some(locale), separator);
            doc.locales
                .into_values()
                .flat_map(|c| c.entries)
                .filter_map(|e| match e.message {
                    formats::Message::Text(text) => Some((e.key, text)),
                    formats::Message::Plural(_) => None,
                })
                .collect()
        }
        _ => std::collections::BTreeMap::new(),
    };
    let mut attributes: Vec<String> = extract::DEFAULT_ATTRIBUTES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    attributes.extend(i18n.extract.attributes.iter().cloned());
    let ignore = i18n
        .extract
        .ignore_text
        .iter()
        .map(|p| regex::Regex::new(p).with_context(|| format!("bad ignore-text pattern `{p}`")))
        .collect::<Result<Vec<_>>>()?;
    let options = extract::Options {
        attributes,
        ignore,
        style: i18n
            .extract
            .key_style
            .or(i18n.key_style)
            .unwrap_or(config::KeyStyle::Camel),
        separator,
        function: args
            .function
            .as_deref()
            .or(i18n.extract.function.as_deref()),
    };
    let plan = extract::plan(&files, &existing, &options)?;
    let mut out = std::io::stdout().lock();
    let style = Style::stdout();
    if !args.json {
        crate::footer::say(format!(
            "Found {}",
            crate::style::plural(plan.findings.len(), "hardcoded string")
        ));
    }
    if args.json {
        serde_json::to_writer_pretty(
            &mut out,
            &serde_json::json!({ "findings": plan.findings, "new_keys": plan.additions.len(), "written": args.write }),
        )?;
        writeln!(out)?;
    } else {
        let mut last = "";
        for finding in &plan.findings {
            if finding.path != last {
                writeln!(out, "{}", style.underline(&style.bold(&finding.path)))?;
                last = &finding.path;
            }
            let position = format!("{}:{}", finding.line, finding.column);
            let what = finding
                .attribute
                .as_ref()
                .map_or_default(|a| format!("{a}="));
            writeln!(
                out,
                "  {:>8}  {what}\"{}\"  {} {}{}",
                style.dim(&position),
                finding.text,
                style.dim("->"),
                finding.key,
                if finding.reused {
                    style.dim(" (existing key)")
                } else {
                    String::new()
                }
            )?;
        }
    }
    for note in &plan.skipped {
        writeln!(out, "{} skipped {note}", style.yellow("!"))?;
    }
    if args.write && !plan.findings.is_empty() {
        let Some((path, kind, locale)) = catalog else {
            anyhow::bail!(
                "no source locale file found; pass --catalog or set [i18n.extract] catalog"
            );
        };
        write::apply(&path, kind, &locale, separator, &plan.additions, None)?;
        let files = extract::rewrite(&plan)?;
        if !args.json {
            writeln!(
                out,
                "{} rewrote {} and added {} to {}",
                style.green("✓"),
                crate::style::plural(files, "file"),
                crate::style::plural(plan.additions.len(), "key"),
                discover::normalize(path.strip_prefix(&ctx.root).unwrap_or(&path))
            )?;
        }
    } else if !args.json {
        if plan.findings.is_empty() {
            writeln!(out, "{} no hardcoded strings", style.green("✓"))?;
        } else {
            writeln!(
                out,
                "{} {} in {}, run with --write to extract",
                style.yellow("!"),
                crate::style::plural(plan.findings.len(), "hardcoded string"),
                crate::style::plural(plan.files.len(), "file")
            )?;
        }
    }
    Ok(if args.check && !args.write && !plan.findings.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "plans, previews and writes every split file in one command flow"
)]
fn run_split(args: &SplitArgs) -> Result<ExitCode> {
    let ctx = context(args.config.as_deref())?;
    let separator = ctx.config.i18n.separator().to_owned();
    let file = std::env::current_dir()?
        .join(&args.file)
        .canonicalize()
        .with_context(|| format!("no such file {}", args.file.display()))?;
    let (value, indent) = split::read_json(&file)?;
    let mut targets: Vec<PathBuf> = vec![file.clone()];
    if args.all_locales {
        let project = discover::discover(&ctx.root, &ctx.config)?;
        let origin = project.bundles.iter().find_map(|b| {
            b.files
                .iter()
                .find(|f| f.path.canonicalize().is_ok_and(|p| p == file))
                .map(|f| (b, f.namespace.clone()))
        });
        if let Some((bundle, namespace)) = origin {
            for other in bundle.files.iter().filter(|f| f.namespace == namespace) {
                let path = other
                    .path
                    .canonicalize()
                    .unwrap_or_else(|_| other.path.clone());
                if path != file {
                    targets.push(path);
                }
            }
        }
    }
    let keep_prefix = args.keep_prefix || args.by == split::By::Route;
    let mapping: std::collections::HashMap<String, String> = if args.by == split::By::Route {
        let files = discover::code_files(&ctx.root, &ctx.config)?;
        let usages = usage::scan(
            &files,
            &ctx.config.i18n.usage.functions,
            &separator,
            None,
            None,
            Some(&ctx.root),
        );
        let mut routes: std::collections::HashMap<String, std::collections::BTreeSet<String>> =
            std::collections::HashMap::new();
        let mut flat = Vec::new();
        split::flatten(&value, "", &separator, &mut flat);
        for u in &usages {
            let route = split::route_of(&u.rel).unwrap_or_else(|| "common".to_owned());
            for (key, _) in &flat {
                let hit = if u.dynamic {
                    !u.key.is_empty() && key.starts_with(&u.key)
                } else {
                    key == &u.key || key.starts_with(&format!("{}{separator}", u.key))
                };
                if hit {
                    _ = routes.entry(key.clone()).or_default().insert(route.clone());
                }
            }
        }
        flat.iter()
            .map(|(key, _)| {
                let group = match routes.get(key) {
                    Some(set) if set.len() == 1 => set
                        .iter()
                        .next()
                        .cloned()
                        .unwrap_or_else(|| "common".to_owned()),
                    _ => "common".to_owned(),
                };
                (key.clone(), group)
            })
            .collect()
    } else {
        std::collections::HashMap::new()
    };
    let mut out = std::io::stdout().lock();
    let style = Style::stdout();
    for target in &targets {
        let (value, _) = if *target == file {
            (value.clone(), indent.clone())
        } else {
            split::read_json(target)?
        };
        let dir = match (&args.out, target == &file) {
            (Some(out), true) => out.clone(),
            (Some(out), false) => out
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(target.file_stem().unwrap_or_default()),
            (None, _) => target.with_extension(""),
        };
        let groups = |key: &str| -> Option<String> {
            match args.by {
                split::By::Prefix => split::prefix_group(key, &separator, args.depth),
                split::By::Route => Some(
                    mapping
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| "common".to_owned()),
                ),
            }
        };
        let plan = split::plan(&value, &separator, &groups, keep_prefix, &dir);
        writeln!(
            out,
            "{}",
            style.bold(&discover::normalize(
                target.strip_prefix(&ctx.root).unwrap_or(target)
            ))
        )?;
        for path in plan.outputs.keys() {
            let name = path
                .file_stem()
                .map_or_default(|s| s.to_string_lossy().into_owned());
            let count = plan
                .counts
                .iter()
                .find(|(n, _)| n.rsplit('/').next() == Some(name.as_str()))
                .map_or(0, |(_, c)| *c);
            writeln!(
                out,
                "  {}  {}",
                discover::normalize(path.strip_prefix(&ctx.root).unwrap_or(path)),
                style.dim(&crate::style::plural(count, "key"))
            )?;
        }
        if !args.dry_run {
            split::write_plan(&plan, &indent)?;
            if args.remove {
                std::fs::remove_file(target)?;
            }
        }
    }
    if args.dry_run {
        writeln!(out, "{} dry run, nothing written", style.yellow("!"))?;
    }
    crate::footer::say("Split the catalogs");
    Ok(ExitCode::SUCCESS)
}

fn run_merge(args: &MergeArgs) -> Result<ExitCode> {
    let ctx = context(args.config.as_deref())?;
    let separator = ctx.config.i18n.separator().to_owned();
    let dir = std::env::current_dir()?
        .join(&args.dir)
        .canonicalize()
        .with_context(|| format!("no such directory {}", args.dir.display()))?;
    let (merged, indent) = split::merge(&dir, &separator, !args.keep_prefix)?;
    let text = write::json_string(&merged, &indent)?;
    let out_path = args.out.clone().map_or_else(
        || {
            let mut file = dir.as_os_str().to_owned();
            file.push(".json");
            PathBuf::from(file)
        },
        |p| std::env::current_dir().map_or_else(|_| p.clone(), |c| c.join(&p)),
    );
    let mut out = std::io::stdout().lock();
    if args.dry_run {
        out.write_all(text.as_bytes())?;
        crate::footer::say_beside_data("Merged the catalog");
    } else {
        crate::footer::say("Merged the catalog");
        crate::write::replace(&out_path, text)?;
        writeln!(
            out,
            "{} merged into {}",
            Style::stdout().green("✓"),
            discover::normalize(out_path.strip_prefix(&ctx.root).unwrap_or(&out_path))
        )?;
    }
    Ok(ExitCode::SUCCESS)
}

fn interactive() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::env::var_os("CI").is_none()
}

#[expect(
    clippy::too_many_lines,
    reason = "the interactive flow reads best as one sequence"
)]
fn run_translate(args: &TranslateArgs) -> Result<ExitCode> {
    if args.print_prompt {
        crate::footer::say_beside_data("Wrote the translation prompt");
    } else if !args.json {
        crate::footer::say("Checked the translations");
    }
    let mut ctx = context(args.config.as_deref())?;
    pick_locales(&mut ctx, &args.locales)?;
    let i18n = ctx.config.i18n.clone();
    let mut out = std::io::stdout().lock();
    let style = Style::stdout();
    let found_agents = translate::agents(&i18n);
    if args.list_agents {
        for agent in &found_agents {
            writeln!(
                out,
                "{}  {}",
                agent.name,
                style.dim(&agent.program.display().to_string())
            )?;
        }
        if found_agents.is_empty() {
            writeln!(out, "no agents found on PATH")?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let report = check::run(&ctx.root, &ctx.config, false)?;
    let scope = translate::Scope {
        untranslated: args.include_untranslated,
        fuzzy: !args.skip_fuzzy,
    };
    let mut items = translate::collect(&report.bundles, &i18n, &ctx.root, scope);
    if !args.keys.is_empty() {
        let keys = crate::config::globset(
            &args
                .keys
                .iter()
                .map(|k| format!("/{k}"))
                .collect::<Vec<_>>(),
        )?;
        items.retain(|i| {
            keys.is_match(format!("/{}", i.key)) || keys.is_match(format!("/{}", i.id))
        });
    }
    translate::separate_shared_ids(&mut items);
    if items.is_empty() {
        writeln!(out, "{} nothing to translate", style.green("✓"))?;
        return Ok(ExitCode::SUCCESS);
    }
    let ask =
        interactive() && !args.yes && !args.print_prompt && args.apply.is_none() && !args.json;
    let mut agent_name = args.agent.clone().or_else(|| i18n.translate.agent.clone());
    if ask {
        let theme = dialoguer::theme::SimpleTheme;
        let mut locales: Vec<String> = items.iter().map(|i| i.locale.clone()).collect();
        locales.dedup();
        locales.sort();
        locales.dedup();
        if args.locales.is_empty() && locales.len() > 1 {
            let labels: Vec<String> = locales
                .iter()
                .map(|l| {
                    format!(
                        "{l} ({} to translate)",
                        items.iter().filter(|i| i.locale == *l).count()
                    )
                })
                .collect();
            let picked = dialoguer::MultiSelect::with_theme(&theme)
                .with_prompt("Locales (space to toggle, enter to confirm)")
                .items(&labels)
                .defaults(&vec![true; labels.len()])
                .interact()?;
            let keep: Vec<&String> = picked.iter().filter_map(|i| locales.get(*i)).collect();
            items.retain(|i| keep.contains(&&i.locale));
        }
        if args.keys.is_empty() && !items.is_empty() {
            let choice = dialoguer::Select::with_theme(&theme)
                .with_prompt(format!("{} keys to translate", items.len()))
                .items(["Translate all of them", "Choose keys"])
                .default(0)
                .interact()?;
            if choice == 1 {
                let labels: Vec<String> = items
                    .iter()
                    .map(|i| {
                        format!(
                            "{}  {}  {}",
                            i.locale,
                            i.id,
                            i.source.display().chars().take(50).collect::<String>()
                        )
                    })
                    .collect();
                let picked = dialoguer::MultiSelect::with_theme(&theme)
                    .with_prompt("Keys")
                    .items(&labels)
                    .interact()?;
                let picked: std::collections::BTreeSet<usize> = picked.into_iter().collect();
                items = items
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| picked.contains(i))
                    .map(|(_, item)| item)
                    .collect();
            }
        }
        if agent_name.is_none() {
            if found_agents.is_empty() {
                anyhow::bail!(
                    "no coding agent found on PATH; install claude, codex, gemini or cursor-agent, add one under [i18n.translate.agents], or use --print-prompt"
                );
            }
            let labels: Vec<String> = found_agents.iter().map(|a| a.name.clone()).collect();
            let picked = dialoguer::Select::with_theme(&theme)
                .with_prompt("Agent")
                .items(&labels)
                .default(0)
                .interact()?;
            agent_name = labels.get(picked).cloned();
        }
        if items.is_empty() {
            writeln!(out, "nothing selected")?;
            return Ok(ExitCode::SUCCESS);
        }
        let go = dialoguer::Confirm::with_theme(&theme)
            .with_prompt(format!(
                "Translate {} with {}?",
                crate::style::plural(items.len(), "key"),
                agent_name.as_deref().unwrap_or("?")
            ))
            .default(true)
            .interact()?;
        if !go {
            return Ok(ExitCode::SUCCESS);
        }
    }
    let glossary = translate::glossary(&i18n, &ctx.root)?;
    let source_label = report.bundles.first().map_or_else(
        || "the source locale".to_owned(),
        |b| LoadedBundle::display_locale(&b.source),
    );
    let size = args.batch_size.or(i18n.translate.batch_size).unwrap_or(150);
    if args.print_prompt {
        for batch in translate::batches(&items, size) {
            out.write_all(
                translate::prompt(
                    batch,
                    &glossary,
                    i18n.translate.instructions.as_deref(),
                    &source_label,
                )
                .as_bytes(),
            )?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let mut total = if let Some(file) = &args.apply {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let response = translate::parse_response(&text)?;
        translate::apply(&items, &response, i18n.separator(), args.dry_run, &ctx.root)?
    } else {
        let Some(name) = agent_name else {
            anyhow::bail!(
                "pass --agent (found: {}) or --print-prompt, or set [i18n.translate] agent",
                if found_agents.is_empty() {
                    "none".to_owned()
                } else {
                    found_agents
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            );
        };
        let agent = found_agents
            .iter()
            .find(|a| a.name == name)
            .cloned()
            .or_else(|| {
                translate::find_on_path(&name).map(|program| translate::Agent {
                    name: name.clone(),
                    program,
                    args: Vec::new(),
                    stdin: true,
                })
            })
            .ok_or_else(|| anyhow::anyhow!("agent `{name}` is not installed or configured"))?;
        let mut total = translate::Applied::default();
        let batches = translate::batches(&items, size);
        let count = batches.len();
        for (index, batch) in batches.into_iter().enumerate() {
            if !args.json {
                writeln!(
                    out,
                    "{} asking {} for {} ({}/{})",
                    style.dim("→"),
                    agent.name,
                    crate::style::plural(batch.len(), "key"),
                    index + 1,
                    count
                )?;
                out.flush()?;
            }
            let reply = translate::run_agent(
                &agent,
                &translate::prompt(
                    batch,
                    &glossary,
                    i18n.translate.instructions.as_deref(),
                    &source_label,
                ),
                &ctx.root,
            )?;
            let response = translate::parse_response(&reply)?;
            let applied =
                translate::apply(batch, &response, i18n.separator(), args.dry_run, &ctx.root)?;
            total.written += applied.written;
            total.files.extend(applied.files);
            total.rejected.extend(applied.rejected);
            total.skipped.extend(applied.skipped);
        }
        total
    };
    total.files.sort();
    total.files.dedup();
    if args.json {
        serde_json::to_writer_pretty(&mut out, &total)?;
        writeln!(out)?;
    } else {
        for r in &total.rejected {
            writeln!(
                out,
                "  {} {} {}  {}",
                style.red("rejected"),
                r.locale,
                r.key,
                style.dim(&r.reason)
            )?;
        }
        for r in &total.skipped {
            writeln!(
                out,
                "  {} {} {}  {}",
                style.yellow("skipped "),
                r.locale,
                r.key,
                style.dim(&r.reason)
            )?;
        }
        let verb = if args.dry_run { "validated" } else { "wrote" };
        writeln!(
            out,
            "{} {verb} {} in {}",
            if total.rejected.is_empty() {
                style.green("✓")
            } else {
                style.red("✗")
            },
            crate::style::plural(total.written, "translation"),
            crate::style::plural(total.files.len(), "file")
        )?;
        if !args.dry_run && total.written > 0 {
            let after = check::run(&ctx.root, &ctx.config, false)?;
            output::summary(&mut out, &after.outcome, style)?;
        }
    }
    Ok(if total.rejected.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}
