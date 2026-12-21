mod bytes;
mod embed;
mod language;
mod print;
mod settings;
mod stats;
mod syntax;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;
use std::sync::Mutex;

use anyhow::{Context, Result};
use clap::{ArgAction, Args, ValueEnum};
use ignore::overrides::OverrideBuilder;
use ignore::{DirEntry, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};

use crate::config;
use crate::style::Style;

pub(crate) use language::Lang;
use print::{FALLBACK_ROW_LEN, NumFormat, Printer};
pub(crate) use settings::LocConfig;
use settings::SortBy;
use stats::{Language, Languages, Output, Report, grand_total};
pub(crate) use syntax::{Options, parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Json,
    Yaml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Streaming {
    Simple,
    Json,
}

#[derive(Debug, Args, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct LocArgs {
    #[arg(
        value_name = "input",
        conflicts_with = "languages",
        help = "The path(s) to the file or directory to be counted. (default current directory)"
    )]
    paths: Vec<String>,
    #[arg(
        short = 'c',
        long,
        conflicts_with = "output",
        help = "Sets a strict column width of the output, only available for terminal output."
    )]
    columns: Option<usize>,
    #[arg(short = 'e', long, action = ArgAction::Append, help = "Ignore all files & directories matching the pattern.")]
    exclude: Vec<String>,
    #[arg(
        short = 'f',
        long,
        help = "Will print out statistics on individual files."
    )]
    files: bool,
    #[arg(
        short = 'i',
        long = "input",
        value_name = "file_input",
        help = "Gives statistics from a previous run. Can be given a file path, or \"stdin\" to read from stdin."
    )]
    file_input: Option<String>,
    #[arg(long, help = "Count hidden files.")]
    hidden: bool,
    #[arg(
        short = 'l',
        long,
        help = "Prints out supported languages and their extensions."
    )]
    languages: bool,
    #[arg(
        long,
        help = "Don't respect ignore files (.gitignore, .ignore, etc.). This implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs."
    )]
    no_ignore: bool,
    #[arg(
        long,
        help = "Don't respect ignore files (.gitignore, .ignore, etc.) in parent directories."
    )]
    no_ignore_parent: bool,
    #[arg(
        long,
        help = "Don't respect .ignore, .raspignore and .tokeignore files, including those in parent directories."
    )]
    no_ignore_dot: bool,
    #[arg(
        long,
        help = "Don't respect VCS ignore files (.gitignore, .hgignore, etc.) including those in parent directories."
    )]
    no_ignore_vcs: bool,
    #[arg(
        short = 'o',
        long,
        value_enum,
        help = "Outputs the counts in a specific format."
    )]
    output: Option<Format>,
    #[arg(
        long,
        value_enum,
        ignore_case = true,
        help = "Prints the (language, path, lines, blanks, code, comments) records as simple lines or as JSON for batch processing"
    )]
    streaming: Option<Streaming>,
    #[arg(
        short = 's',
        long,
        value_enum,
        ignore_case = true,
        conflicts_with = "rsort",
        help = "Sort languages based on column"
    )]
    sort: Option<SortBy>,
    #[arg(
        short = 'r',
        long,
        value_enum,
        ignore_case = true,
        conflicts_with = "sort",
        help = "Reverse sort languages based on column"
    )]
    rsort: Option<SortBy>,
    #[arg(short = 't', long, action = ArgAction::Append, help = "Filters output by language type, separated by a comma. i.e. -t=Rust,Markdown")]
    types: Vec<String>,
    #[arg(
        short = 'C',
        long,
        help = "Do not print statistics about embedded languages."
    )]
    compact: bool,
    #[arg(
        short = 'n',
        long = "num-format",
        value_enum,
        conflicts_with = "output",
        help = "Format of printed numbers, i.e., plain (1234, default), commas (1,234), dots (1.234), or underscores (1_234). Cannot be used with --output."
    )]
    num_format: Option<NumFormat>,
    #[arg(short = 'v', long, action = ArgAction::Count, help = "Set log output level: 1 shows unknown file extensions")]
    verbose: u8,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each walker switch mirrors one independent tokei flag"
)]
struct Plan {
    hidden: bool,
    no_ignore: bool,
    no_ignore_parent: bool,
    no_ignore_dot: bool,
    no_ignore_vcs: bool,
    types: Option<Vec<Lang>>,
    excludes: Vec<String>,
    options: Options,
    streaming: Option<Streaming>,
    verbose: bool,
}

#[derive(Debug, Default)]
struct Found {
    reports: BTreeMap<Lang, Vec<Report>>,
    inaccurate: BTreeMap<Lang, bool>,
    warnings: Vec<String>,
}

impl Found {
    fn absorb(&mut self, mut other: Self) {
        for (lang, reports) in &mut other.reports {
            self.reports.entry(*lang).or_default().append(reports);
        }
        for (lang, flag) in other.inaccurate {
            *self.inaccurate.entry(lang).or_default() |= flag;
        }
        self.warnings.append(&mut other.warnings);
    }
}

struct Visitor<'a> {
    plan: &'a Plan,
    found: Found,
    sink: &'a Mutex<Found>,
}

impl Visitor<'_> {
    fn visit_entry(&mut self, entry: &DirEntry) {
        if !entry.file_type().is_some_and(is_file) {
            return;
        }
        let path = entry.path();
        let Some(lang) = Lang::from_path(path) else {
            if self.plan.verbose
                && let Some(ext) = path.extension()
            {
                self.found.warnings.push(format!(
                    "Unknown extension: {}",
                    ext.to_string_lossy().to_lowercase()
                ));
            }
            return;
        };
        if self.plan.types.as_ref().is_some_and(|t| !t.contains(&lang)) {
            return;
        }
        let _ = self.found.inaccurate.entry(lang).or_default();
        match std::fs::read(path) {
            Ok(bytes) => {
                let text = syntax::decode(bytes);
                let report = Report {
                    stats: parse(lang, &text, self.plan.options),
                    name: crate::slash::path_buf(path),
                };
                if let Some(mode) = self.plan.streaming {
                    stream(mode, lang, &report);
                }
                self.found.reports.entry(lang).or_default().push(report);
            }
            Err(error) => {
                _ = self.found.inaccurate.insert(lang, true);
                self.found
                    .warnings
                    .push(format!("Error reading {}:\n{error}", path.display()));
            }
        }
    }
}

impl ParallelVisitor for Visitor<'_> {
    fn visit(&mut self, entry: std::result::Result<DirEntry, ignore::Error>) -> WalkState {
        match entry {
            Ok(entry) => self.visit_entry(&entry),
            Err(error) => crate::skipped::walk_error(&error),
        }
        WalkState::Continue
    }
}

impl Drop for Visitor<'_> {
    fn drop(&mut self) {
        if let Ok(mut sink) = self.sink.lock() {
            sink.absorb(std::mem::take(&mut self.found));
        }
    }
}

struct Spawner<'a> {
    plan: &'a Plan,
    sink: &'a Mutex<Found>,
}

impl<'s> ParallelVisitorBuilder<'s> for Spawner<'s> {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(Visitor {
            plan: self.plan,
            found: Found::default(),
            sink: self.sink,
        })
    }
}

#[expect(
    clippy::filetype_is_file,
    reason = "tokei only counts regular files, never symlinks or devices"
)]
fn is_file(file_type: std::fs::FileType) -> bool {
    file_type.is_file()
}

fn stream(mode: Streaming, lang: Lang, report: &Report) {
    let line = match mode {
        Streaming::Json => {
            let mut record = serde_json::json!({ "language": lang.name(), "stats": report });
            record.sort_all_objects();
            record.to_string()
        }
        Streaming::Simple => format!(
            "{:>10} {:<80} {:>12} {:>12} {:>12} {:>12}",
            lang.name(),
            report.name.to_string_lossy(),
            report.stats.lines(),
            report.stats.code,
            report.stats.comments,
            report.stats.blanks
        ),
    };
    let mut out = std::io::stdout().lock();
    drop(writeln!(out, "{line}"));
}

fn walk(paths: &[String], plan: &Plan) -> Result<Found> {
    let mut iter = paths.iter();
    let mut builder = WalkBuilder::new(iter.next().map_or(".", String::as_str));
    for path in iter {
        _ = builder.add(path);
    }
    if !plan.excludes.is_empty() {
        let mut overrides = OverrideBuilder::new(".");
        for pattern in &plan.excludes {
            _ = overrides
                .add(&format!("!{pattern}"))
                .with_context(|| format!("invalid exclude pattern `{pattern}`"))?;
        }
        _ = builder.overrides(overrides.build()?);
    }
    let ignore = !plan.no_ignore;
    let ignore_dot = ignore && !plan.no_ignore_dot;
    let ignore_vcs = ignore && !plan.no_ignore_vcs;
    if ignore_dot {
        _ = builder
            .add_custom_ignore_filename(".tokeignore")
            .add_custom_ignore_filename(".raspignore");
    }
    _ = builder
        .git_exclude(ignore_vcs)
        .git_global(ignore_vcs)
        .git_ignore(ignore_vcs)
        .hidden(!plan.hidden)
        .ignore(ignore_dot)
        .parents(ignore && !plan.no_ignore_parent);
    let sink = Mutex::new(Found::default());
    builder
        .build_parallel()
        .visit(&mut Spawner { plan, sink: &sink });
    sink.into_inner()
        .map_err(|_| anyhow::anyhow!("a counting thread panicked"))
}

fn collect(found: Found) -> Languages {
    let mut languages = Languages::new();
    for (lang, inaccurate) in found.inaccurate {
        languages.entry(lang).or_default().inaccurate |= inaccurate;
    }
    for (lang, mut reports) in found.reports {
        reports.sort_by(|a, b| a.name.cmp(&b.name));
        let language = languages.entry(lang).or_default();
        for report in reports {
            language.add_report(report);
        }
    }
    languages
}

fn read_input(input: &str) -> Option<Languages> {
    let contents = std::fs::read_to_string(input).ok().or_else(|| {
        if input == "stdin" {
            let mut buffer = String::new();
            _ = std::io::stdin().read_to_string(&mut buffer).ok()?;
            Some(buffer)
        } else {
            Some(input.to_owned())
        }
    })?;
    if contents.is_empty() {
        return None;
    }
    serde_json::from_str::<Output>(&contents)
        .ok()
        .or_else(|| serde_yaml_ng::from_str::<Output>(&contents).ok())
        .map(|output| output.languages)
}

fn render(format: Format, languages: &Languages) -> Result<String> {
    let output = Output {
        languages: languages.clone(),
        total: grand_total(languages),
    };
    Ok(match format {
        Format::Json => serde_json::to_string(&output)?,
        Format::Yaml => serde_yaml_ng::to_string(&output)?,
    })
}

fn sort_reports(language: &mut Language, by: SortBy) {
    let reports = &mut language.reports;
    match by {
        SortBy::Blanks => reports.sort_by_key(|r| Reverse(r.stats.blanks)),
        SortBy::Comments => reports.sort_by_key(|r| Reverse(r.stats.comments)),
        SortBy::Code => reports.sort_by_key(|r| Reverse(r.stats.code)),
        SortBy::Files => reports.sort_by(|a, b| a.name.cmp(&b.name)),
        SortBy::Lines => reports.sort_by_key(|r| Reverse(r.stats.lines())),
    }
}

const fn sort_key(language: &Language, by: SortBy) -> usize {
    match by {
        SortBy::Blanks => language.blanks,
        SortBy::Comments => language.comments,
        SortBy::Code => language.code,
        SortBy::Files => language.reports.len(),
        SortBy::Lines => language.lines(),
    }
}

fn fail(message: &str) -> ExitCode {
    let mut err = std::io::stderr().lock();
    drop(writeln!(err, "{message}"));
    ExitCode::from(1)
}

fn plan(args: &LocArgs, settings: &LocConfig) -> Plan {
    let types = if args.types.is_empty() {
        settings.types.clone()
    } else {
        Some(
            args.types
                .iter()
                .flat_map(|t| t.split(','))
                .filter_map(Lang::parse)
                .collect(),
        )
    };
    Plan {
        hidden: args.hidden || settings.hidden == Some(true),
        no_ignore: args.no_ignore || settings.no_ignore == Some(true),
        no_ignore_parent: args.no_ignore_parent || settings.no_ignore_parent == Some(true),
        no_ignore_dot: args.no_ignore_dot || settings.no_ignore_dot == Some(true),
        no_ignore_vcs: args.no_ignore_vcs || settings.no_ignore_vcs == Some(true),
        types,
        excludes: args
            .exclude
            .iter()
            .chain(&settings.exclude)
            .cloned()
            .collect(),
        options: Options {
            doc_strings_as_comments: settings.treat_doc_strings_as_comments == Some(true),
        },
        streaming: args.streaming,
        verbose: args.verbose > 0,
    }
}

fn terminal_width() -> Option<usize> {
    terminal_size::terminal_size().map(|(w, _)| usize::from(w.0))
}

pub(crate) fn run(args: &LocArgs) -> Result<ExitCode> {
    let mut out = std::io::BufWriter::new(std::io::stdout());
    if args.languages {
        print::languages_table(&mut out, terminal_width(), Style::stdout())?;
        out.flush()?;
        return Ok(ExitCode::SUCCESS);
    }
    let cwd = std::env::current_dir()?;
    let rasp = config::load(&cwd, None)?.config.loc;
    let settings = settings::resolve(&cwd, rasp);
    let plan = plan(args, &settings);
    let paths: Vec<String> = if args.paths.is_empty() {
        vec![".".to_owned()]
    } else {
        args.paths.clone()
    };
    let prior = match &args.file_input {
        Some(input) => match read_input(input) {
            Some(prior) => Some(prior),
            None => {
                return Ok(fail(&format!(
                    "Error:\n Failed to parse input file: {input}"
                )));
            }
        },
        None => None,
    };
    if let Some(missing) = paths.iter().find(|p| std::fs::metadata(p).is_err()) {
        return Ok(fail(&format!("Error: '{missing}' not found.")));
    }
    let columns = args
        .columns
        .or(settings.columns)
        .or_else(|| if args.files { terminal_width() } else { None })
        .unwrap_or(FALLBACK_ROW_LEN)
        .max(FALLBACK_ROW_LEN);
    if plan.streaming == Some(Streaming::Simple) {
        writeln!(
            out,
            "#{:^10} {:^80} {:^12} {:^12} {:^12} {:^12}",
            "language", "path", "lines", "code", "comments", "blanks"
        )?;
        writeln!(
            out,
            "{:>10} {:<80} {:>12} {:>12} {:>12} {:>12}",
            "#".repeat(10),
            "#".repeat(80),
            "#".repeat(12),
            "#".repeat(12),
            "#".repeat(12),
            "#".repeat(12)
        )?;
        out.flush()?;
    }
    let found = walk(&paths, &plan)?;
    if !found.warnings.is_empty() {
        let mut err = std::io::stderr().lock();
        for warning in &found.warnings {
            writeln!(err, "{warning}")?;
        }
    }
    let mut languages = collect(found);
    if let Some(prior) = prior {
        for (lang, language) in prior {
            match languages.entry(lang) {
                Entry::Occupied(mut existing) => existing.get_mut().merge(language),
                Entry::Vacant(slot) => _ = slot.insert(language),
            }
        }
    }
    for language in languages.values_mut() {
        language.total();
    }
    let counted: usize = languages
        .values()
        .map(|language| language.reports.len())
        .sum();
    if plan.streaming.is_some() {
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(format) = args.output {
        write!(out, "{}", render(format, &languages)?)?;
        out.flush()?;
        return Ok(ExitCode::SUCCESS);
    }
    let style = Style::detect(std::io::stdout().is_terminal());
    let mut printer = Printer::new(
        columns,
        args.files,
        out,
        args.num_format.unwrap_or_default(),
        style,
    );
    if languages.values().any(|l| l.inaccurate) {
        printer.inaccuracy_warning()?;
    }
    printer.header()?;
    let sort = args.sort.or(args.rsort).or(settings.sort);
    if let Some(by) = sort {
        for language in languages.values_mut() {
            sort_reports(language, by);
        }
        let mut ordered: Vec<(Lang, &Language)> = languages.iter().map(|(k, v)| (*k, v)).collect();
        ordered.sort_by_key(|(_, language)| Reverse(sort_key(language, by)));
        if args.rsort.is_some() {
            ordered.reverse();
        }
        printer.results(&ordered, args.compact, true)?;
    } else {
        let ordered: Vec<(Lang, &Language)> = languages.iter().map(|(k, v)| (*k, v)).collect();
        printer.results(&ordered, args.compact, false)?;
    }
    printer.total(&languages)?;
    crate::footer::say_beside_data(format!("Counted {}", crate::style::plural(counted, "file")));
    Ok(ExitCode::SUCCESS)
}
