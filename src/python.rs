use std::collections::{BTreeMap, HashMap};
use std::ffi::{OsStr, OsString};
use std::hash::{Hash, Hasher};
use std::io::{Read as _, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches};
use ruff::args::Args;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

pub(crate) use crate::ruff_excludes::Unreadable;
use rayon::prelude::*;
use ruff_markdown::{MarkdownResult, format_code_blocks};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;
use ruff_workspace::resolver::{ResolvedFile, Resolver, match_exclusion, project_files_in_path};
use ruff_workspace::{FormatterSettings, Settings};

use crate::cache::{Computed, ResultCache};
use crate::config::Config;
use crate::fmt::depth;
use crate::ruff_capture::CHILD;

static SOURCE_PREFIX: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#""file": "[^"]*?ruff_linter-[0-9.]+(/|\\\\)"#).ok()
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Check,
    Format,
}

impl Mode {
    const fn subcommand(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Format => "format",
        }
    }

    const fn rasp_command(self) -> &'static str {
        match self {
            Self::Check => "rasp lint",
            Self::Format => "rasp fmt",
        }
    }
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one ruff command line"
)]
pub(crate) struct Invocation {
    args: Args,
    mode: Mode,
    pub(crate) user_args: Vec<OsString>,
    notebook_stdout: bool,
    writes: bool,
    selection: Vec<OsString>,
    overrides: Vec<String>,
    pub(crate) files: Vec<PathBuf>,
    pub(crate) stdin: bool,
    pub(crate) range: Option<String>,
    pub(crate) standalone: bool,
}

static MAPPED_EXTENSIONS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub(crate) fn is_python(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(ext, "py" | "pyi" | "ipynb")
                || MAPPED_EXTENSIONS
                    .get()
                    .is_some_and(|mapped| mapped.iter().any(|known| known == ext))
        })
}

pub(crate) fn is_named(path: &Path, mode: Mode) -> bool {
    path.extension().is_some_and(|ext| ext == "pyw")
        || (matches!(mode, Mode::Check)
            && path.file_name().is_some_and(|name| {
                name == "pyproject.toml" || name == "ruff.toml" || name == ".ruff.toml"
            }))
}

fn mapped_extensions(sub: &clap::ArgMatches) -> Vec<String> {
    sub.get_raw("extension")
        .into_iter()
        .flatten()
        .flat_map(|value| {
            value
                .to_string_lossy()
                .split(',')
                .filter_map(|pair| pair.split_once(':'))
                .map(|(ext, _)| ext.trim().trim_start_matches('.').to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn overrides(
    config: &Config,
    root: &Path,
    targets: &[PathBuf],
    user_args: &[OsString],
) -> Result<(Vec<String>, Vec<Unreadable>)> {
    let mut notes = Vec::new();
    let mut python = crate::fmt::Options::from_rasp(&config.fmt.options, &mut notes);
    python.layer(&crate::fmt::Options::from_rasp(
        &config.fmt.python,
        &mut notes,
    ));
    let top = [
        ("line-length", python.print_width.map(i64::from)),
        ("indent-width", python.tab_width.map(i64::from)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key.to_owned(), toml::Value::Integer(value?))));
    let format: toml::Table = [
        (
            "indent-style",
            python
                .use_tabs
                .map(|tabs| if tabs { "tab" } else { "space" }),
        ),
        (
            "quote-style",
            python
                .single_quote
                .map(|single| if single { "single" } else { "double" }),
        ),
        (
            "line-ending",
            python.end_of_line.and_then(|ending| match ending {
                crate::fmt::EndOfLine::Lf => Some("lf"),
                crate::fmt::EndOfLine::Crlf => Some("cr-lf"),
                crate::fmt::EndOfLine::Auto => Some("auto"),
                crate::fmt::EndOfLine::Cr => None,
            }),
        ),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key.to_owned(), toml::Value::String(value?.to_owned()))))
    .collect();
    let mut table: toml::Table = top.collect();
    if !format.is_empty() {
        table.extend([("format".to_owned(), toml::Value::Table(format))]);
    }
    let mut values: Vec<String> = Vec::new();
    if !table.is_empty() {
        values.push(table.to_string());
    }
    if !config.lint.python.is_empty() {
        values.push(ruff_sections(&config.lint.python).to_string());
    }
    let excluded = crate::ruff_excludes::excluded(root, config, targets, !fixed_config(user_args))?;
    if !excluded.globs.is_empty() {
        let globs = toml::Value::Array(
            excluded
                .globs
                .into_iter()
                .map(toml::Value::String)
                .collect(),
        );
        values.push(toml::Table::from_iter([("extend-exclude".to_owned(), globs)]).to_string());
    }
    if std::env::var_os("RUFF_CACHE_DIR").is_none()
        && !config.lint.python.contains_key("cache-dir")
        && let Some(dir) =
            crate::cache::ruff_cache(root).and_then(|dir| dir.to_str().map(str::to_owned))
    {
        values.push(
            toml::Table::from_iter([("cache-dir".to_owned(), toml::Value::String(dir))])
                .to_string(),
        );
    }
    Ok((values, excluded.unreadable))
}

fn fixed_config(user_args: &[OsString]) -> bool {
    let after = user_args.iter().skip(1).map(Some).chain([None]);
    user_args.iter().zip(after).any(|(arg, next)| {
        let arg = arg.to_string_lossy();
        arg == "--isolated"
            || arg
                .strip_prefix("--config=")
                .is_some_and(|config| Path::new(config).is_file())
            || (arg == "--config" && next.is_some_and(|config| Path::new(config).is_file()))
    })
}

const RUFF_TOP_LEVEL: &[&str] = &[
    "analyze",
    "builtins",
    "cache-dir",
    "exclude",
    "extend",
    "extend-exclude",
    "extend-include",
    "extension",
    "fix",
    "fix-only",
    "force-exclude",
    "format",
    "include",
    "indent-width",
    "line-length",
    "lint",
    "namespace-packages",
    "output-format",
    "output-prefer-rule-codes",
    "per-file-target-version",
    "preview",
    "required-version",
    "respect-gitignore",
    "show-fixes",
    "src",
    "target-version",
    "unsafe-fixes",
];

fn ruff_sections(python: &toml::Table) -> toml::Table {
    let (mut table, mut lint): (toml::Table, toml::Table) = python
        .clone()
        .into_iter()
        .partition(|(key, _)| RUFF_TOP_LEVEL.contains(&key.as_str()));
    if lint.is_empty() {
        return table;
    }
    if let Some(toml::Value::Table(explicit)) = table.remove("lint") {
        lint.extend(explicit);
    }
    table.extend([("lint".to_owned(), toml::Value::Table(lint))]);
    table
}

fn matches(
    mode: Mode,
    user_args: &[OsString],
    overrides: &[String],
) -> Result<clap::ArgMatches, clap::Error> {
    let mut command_line: Vec<OsString> = vec!["rasp".into(), mode.subcommand().into()];
    for value in overrides {
        command_line.push("--config".into());
        command_line.push(value.into());
    }
    command_line.extend(user_args.iter().cloned());
    command(mode).try_get_matches_from(command_line)
}

static CHECK_COMMAND: std::sync::LazyLock<clap::Command> =
    std::sync::LazyLock::new(|| command(Mode::Check));

pub(crate) fn flag_takes_value(flag: &str) -> Option<bool> {
    let check = CHECK_COMMAND.find_subcommand("check")?;
    let short = flag
        .strip_prefix('-')
        .filter(|rest| !rest.starts_with('-'))
        .and_then(|rest| {
            let mut chars = rest.chars();
            chars.next().filter(|_| chars.next().is_none())
        });
    let long = flag.strip_prefix("--");
    check
        .get_arguments()
        .chain(CHECK_COMMAND.get_arguments())
        .find(|arg| match (long, short) {
            (Some(long), _) => {
                arg.get_long() == Some(long)
                    || arg
                        .get_all_aliases()
                        .is_some_and(|aliases| aliases.contains(&long))
            }
            (None, Some(short)) => arg.get_short() == Some(short),
            (None, None) => false,
        })
        .map(|arg| arg.get_action().takes_values())
}

fn command(mode: Mode) -> clap::Command {
    let base = Args::command().bin_name("rasp");
    let base = match mode {
        Mode::Format => base
            .mut_arg("quiet", |arg| {
                arg.help("Print errors only, on stderr: files that cannot be formatted")
            })
            .mut_arg("silent", |arg| {
                arg.help("Print nothing; the exit code still reports the result")
            })
            .mut_arg("config", |arg| {
                arg.help(
                    "A Prettier or Biome config file to use for every web file, or a ruff \
                     config file or setting such as \"indent-width = 2\" for Python",
                )
            })
            .mut_subcommand("format", |format| {
                with_selection(format, "format")
                    .about(
                        "Format files in place: Python with ruff, other languages with \
                         rasp's engines and official tools",
                    )
                    .arg(
                        clap::Arg::new("rasp_list_different")
                            .short('l')
                            .long("list-different")
                            .action(clap::ArgAction::SetTrue)
                            .help(
                                "Write nothing and print only the paths of files that would change",
                            ),
                    )
                    .arg(
                        clap::Arg::new("rasp_stdin_filepath")
                            .long("stdin-filepath")
                            .value_name("PATH")
                            .help("Read a file from stdin and format it as if it lived at PATH"),
                    )
                    .arg(
                        clap::Arg::new("rasp_ignore_path")
                            .long("ignore-path")
                            .value_name("FILE")
                            .action(clap::ArgAction::Append)
                            .help("Read ignore patterns from this file instead of .prettierignore"),
                    )
                    .arg(
                        clap::Arg::new("rasp_no_config")
                            .long("no-config")
                            .action(clap::ArgAction::SetTrue)
                            .help("Ignore every config file and use the defaults"),
                    )
                    .arg(
                        clap::Arg::new("rasp_log_level")
                            .long("log-level")
                            .value_name("LEVEL")
                            .help("One of silent, error, warn, log or debug"),
                    )
            }),
        Mode::Check => base.mut_subcommand("check", |check| {
            with_selection(check, "lint")
                .mut_arg("output_file", |arg| {
                    arg.env(None::<&'static str>).help(
                        "Write one report with every linter's findings to this file, in the \
                         --output-format or --format you chose, and print only the summary",
                    )
                })
                .about(
                    "Lint files: Python with ruff, JavaScript and TypeScript with oxlint, \
                     other languages with their official tools",
                )
                .arg(
                    clap::Arg::new("rasp_explain")
                        .long("explain")
                        .value_name("RULE")
                        .help("Explain one rule, such as F401, and exit"),
                )
                .arg(
                    clap::Arg::new("rasp_online")
                        .long("online")
                        .action(clap::ArgAction::SetTrue)
                        .help("Also check that web links in Markdown resolve, and let go vet and clippy download modules, crates and Go toolchains"),
                )
        }),
    };
    with_rasp_usage(base, mode)
}

fn with_selection(command: clap::Command, verb: &str) -> clap::Command {
    command
        .arg(
            clap::Arg::new("rasp_staged")
                .long("staged")
                .action(clap::ArgAction::SetTrue)
                .help(format!("Only {verb} files staged in git")),
        )
        .arg(
            clap::Arg::new("rasp_changed")
                .long("changed")
                .value_name("REF")
                .num_args(0..=1)
                .help(format!(
                    "Only {verb} files changed since REF (default HEAD), plus untracked files"
                )),
        )
        .arg(
            clap::Arg::new("rasp_affected")
                .long("affected")
                .value_name("REF")
                .num_args(0..=1)
                .help(format!(
                    "Only {verb} the workspace packages changed since REF (default HEAD) and \
                     the packages that depend on them"
                )),
        )
}

fn with_rasp_usage(command: clap::Command, mode: Mode) -> clap::Command {
    let mut built = command.clone();
    built.build();
    let Some(usage) = built
        .find_subcommand_mut(mode.subcommand())
        .map(|sub| sub.render_usage().ansi().to_string())
    else {
        return command;
    };
    let ruff_command = format!("rasp {}", mode.subcommand());
    let Some((before, after)) = usage.split_once(&ruff_command) else {
        return command;
    };
    let style = before.rsplit_once(' ').map_or(before, |(_, style)| style);
    let rasp_usage = format!("{style}{}{after}", mode.rasp_command());
    command.mut_subcommand(mode.subcommand(), |sub| {
        sub.override_usage(clap::builder::StyledStr::from(rasp_usage))
    })
}

pub(crate) struct Formattable {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) too_deep: Vec<PathBuf>,
}

fn is_fragment(code: &str) -> bool {
    if !code.contains(',') {
        return false;
    }
    let code = &*ruff_python_trivia::textwrap::dedent(code);
    ruff_python_parser::parse_module(code).is_ok_and(|parsed| {
        parsed.syntax().body.iter().any(|statement| {
            let value = match statement {
                Stmt::Expr(expression) => Some(&expression.value),
                Stmt::Assign(assign) => Some(&assign.value),
                Stmt::AnnAssign(assign) => assign.value.as_ref(),
                _ => None,
            };
            value.is_some_and(|value| {
                matches!(&**value, Expr::Tuple(tuple) if !tuple.parenthesized)
                    && code
                        .get(Range::<usize>::from(value.range()))
                        .is_some_and(|tuple| tuple.ends_with(','))
            })
        })
    })
}

struct HiddenFences {
    backtick: char,
    tilde: char,
}

impl HiddenFences {
    fn unused_in(text: &str) -> Option<Self> {
        let mut unused = ('\u{E000}'..='\u{F8FF}').filter(|private| !text.contains(*private));
        Some(Self {
            backtick: unused.next()?,
            tilde: unused.next()?,
        })
    }

    fn hide(&self, text: &str, lines: &[Range<usize>]) -> String {
        let mut hidden = String::with_capacity(text.len());
        let mut line = 0;
        let mut after_carriage_return = false;
        for piece in text.split_inclusive(['\r', '\n']) {
            if lines.iter().any(|range| range.contains(&line)) {
                hidden.extend(piece.chars().map(|character| match character {
                    '`' => self.backtick,
                    '~' => self.tilde,
                    other => other,
                }));
            } else {
                hidden.push_str(piece);
            }
            if !(after_carriage_return && piece == "\n") {
                line += 1;
            }
            after_carriage_return = piece.ends_with('\r');
        }
        hidden
    }

    fn restore(&self, text: &str) -> String {
        text.chars()
            .map(|character| match character {
                hidden if hidden == self.backtick => '`',
                hidden if hidden == self.tilde => '~',
                other => other,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Blocks(HashMap<PathBuf, FormatterSettings>);

impl Blocks {
    fn settings(&self, path: &Path) -> Option<&FormatterSettings> {
        if self.0.is_empty() {
            return None;
        }
        self.0.get(&path.canonicalize().ok()?)
    }

    pub(crate) fn format(
        &self,
        path: &Path,
        text: &str,
        verbatim_lines: impl FnOnce(&str, fn(&str) -> bool) -> Vec<Range<usize>>,
    ) -> Option<String> {
        let settings = self.settings(path)?;
        let format = |text: &str| match format_code_blocks(text, Some(path), settings) {
            MarkdownResult::Formatted(formatted) => Some(formatted),
            MarkdownResult::Unchanged => None,
        };
        let formatted = format(text)?;
        let verbatim = verbatim_lines(text, is_fragment);
        if verbatim.is_empty() {
            return Some(formatted);
        }
        let hidden = HiddenFences::unused_in(text)?;
        format(&hidden.hide(text, &verbatim)).map(|formatted| hidden.restore(&formatted))
    }

    pub(crate) fn key(&self, path: &Path) -> String {
        self.settings(path)
            .map_or_else(String::new, |settings| format!("{settings:?}"))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Discovered {
    pub(crate) blocks: Blocks,
    pub(crate) others: Option<Others>,
}

#[derive(Debug)]
pub(crate) struct Others {
    user_args: Vec<OsString>,
    paths: Vec<PathBuf>,
}

pub(crate) fn discovered(user_args: &[OsString], overrides: &[String]) -> Result<Discovered> {
    let found = candidates(user_args, overrides, |path, settings| {
        let markdown = path.extension().is_some_and(|ext| ext == "md");
        Some((
            path.to_path_buf(),
            markdown.then(|| settings.formatter.clone()),
        ))
    })?;
    let (markdown, others): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|(_, settings)| settings.is_some());
    let below_markdown_dir = others.iter().any(|(path, _)| {
        path.components()
            .any(|part| Path::new(part.as_os_str()).extension() == Some(OsStr::new("md")))
    });
    Ok(Discovered {
        blocks: Blocks(
            markdown
                .into_iter()
                .filter_map(|(path, settings)| Some((path.canonicalize().ok()?, settings?)))
                .collect(),
        ),
        others: (!below_markdown_dir).then(|| Others {
            user_args: user_args.to_vec(),
            paths: others.into_iter().map(|(path, _)| path).collect(),
        }),
    })
}

pub(crate) fn without_markdown(
    invocation: Invocation,
    overrides: &[String],
) -> Result<Invocation, clap::Error> {
    if invocation.stdin {
        return Ok(invocation);
    }
    parse(
        invocation.mode,
        &excluding_markdown(&invocation.user_args),
        overrides,
    )
}

fn excluding_markdown(user_args: &[OsString]) -> Vec<OsString> {
    let mut args = user_args.to_vec();
    args.extend(["--extend-exclude".into(), "*.md".into()]);
    args
}

fn discover<T>(
    format_args: &[OsString],
    overrides: &[String],
    pick: impl FnOnce(&[ResolvedFile], &Resolver<'_>) -> T,
) -> Result<T> {
    let matches = matches(Mode::Format, format_args, overrides)?;
    let global = ruff::args::GlobalConfigArgs::from_arg_matches(&matches)?;
    let sub = matches
        .subcommand_matches(Mode::Format.subcommand())
        .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::MissingSubcommand))?;
    let (cli, config) = ruff::args::FormatCommand::from_arg_matches(sub)?.partition(global)?;
    let root = ruff::resolve::resolve(&config, None)?;
    let roots = if cli.files.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        cli.files
    };
    let (paths, resolver) = project_files_in_path(&roots, &root, &config)?;
    let files: Vec<ResolvedFile> = paths.into_iter().flatten().collect();
    Ok(pick(&files, &resolver))
}

fn candidates<T>(
    user_args: &[OsString],
    overrides: &[String],
    keep: impl Fn(&Path, &Settings) -> Option<T>,
) -> Result<Vec<T>> {
    discover(user_args, overrides, |files, resolver| {
        files
            .iter()
            .filter_map(|file| {
                let settings = resolver.resolve(file.path());
                let excluded = (settings.file_resolver.force_exclude || !file.is_root())
                    && match_exclusion(file.path(), file.file_name(), &settings.formatter.exclude);
                if excluded {
                    return None;
                }
                keep(file.path(), settings)
            })
            .collect()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct TooDeep(bool);

fn too_deep(bytes: Option<Vec<u8>>) -> Computed<TooDeep> {
    let Some(bytes) = bytes else {
        return Computed::skip(TooDeep(false));
    };
    Computed::keep(TooDeep(std::str::from_utf8(&bytes).is_ok_and(|text| {
        depth::nesting(text, depth::Syntax::Python) > depth::MAX_NESTING
    })))
}

pub(crate) fn formattable(
    root: &Path,
    user_args: &[OsString],
    overrides: &[String],
    others: Option<Others>,
) -> Result<Formattable> {
    let mut candidates = match others {
        Some(others) if others.user_args == user_args => others.paths,
        _ => candidates(&excluding_markdown(user_args), overrides, |path, _| {
            Some(path.to_path_buf())
        })?,
    };
    candidates.retain(|path| path.extension().is_none_or(|ext| ext != "toml"));
    let results = ResultCache::open(
        root,
        "python-depth",
        crate::cache::namespace("python-depth", &[&depth::MAX_NESTING.to_string()]),
    );
    let deep = crate::fmt::on_large_stacks(|| {
        candidates
            .par_iter()
            .map(|path| {
                path.extension()
                    .is_some_and(|ext| ext == "py" || ext == "pyi")
                    && results
                        .get_or_compute(path, &crate::engine::relative(root, path), |bytes| {
                            Some(too_deep(bytes))
                        })
                        .is_some_and(|TooDeep(deep)| deep)
            })
            .collect::<Vec<bool>>()
    })?;
    let (too_deep, files) = candidates
        .into_iter()
        .zip(deep)
        .partition::<Vec<_>, _>(|(_, deep)| *deep);
    Ok(Formattable {
        files: files.into_iter().map(|(path, _)| path).collect(),
        too_deep: too_deep.into_iter().map(|(path, _)| path).collect(),
    })
}

pub(crate) fn parse(
    mode: Mode,
    user_args: &[OsString],
    overrides: &[String],
) -> Result<Invocation, clap::Error> {
    let matches = matches(mode, user_args, overrides)?;
    let args = Args::from_arg_matches(&matches)?;
    let sub = matches
        .subcommand_matches(mode.subcommand())
        .ok_or_else(|| clap::Error::new(clap::error::ErrorKind::MissingSubcommand))?;
    let files: Vec<PathBuf> = sub
        .get_many::<PathBuf>("files")
        .map_or_default(|values| values.cloned().collect());
    let stdin = sub.get_one::<PathBuf>("stdin_filename").is_some()
        || files.iter().any(|file| file.as_os_str() == "-");
    let explicit = |id: &str| {
        matches!(
            sub.value_source(id),
            Some(ValueSource::CommandLine | ValueSource::EnvVariable)
        )
    };
    if explicit("extension") {
        drop(MAPPED_EXTENSIONS.set(mapped_extensions(sub)));
    }
    let flag = |id: &str| explicit(id) && sub.get_flag(id);
    let fix = mode == Mode::Check && (flag("fix") || flag("fix_only"));
    let check = mode == Mode::Format && flag("check");
    let diff = flag("diff");
    let range = (mode == Mode::Format && explicit("range")).then(String::new);
    let standalone = mode == Mode::Check
        && (["show_files", "show_settings", "statistics", "watch"]
            .into_iter()
            .any(flag)
            || explicit("add_noqa"));
    let writes = !stdin
        && !diff
        && match mode {
            Mode::Check => !flag("no_fix"),
            Mode::Format => !check,
        };
    let selection = match mode {
        Mode::Format => user_args.to_vec(),
        Mode::Check => selection_args(sub, &files),
    };
    let notebook_stdout = sub
        .get_one::<PathBuf>("stdin_filename")
        .is_some_and(|name| name.extension().is_some_and(|ext| ext == "ipynb"))
        && !diff
        && match mode {
            Mode::Check => fix,
            Mode::Format => !check,
        };
    Ok(Invocation {
        args,
        mode,
        user_args: user_args.to_vec(),
        notebook_stdout,
        writes,
        selection,
        overrides: overrides.to_vec(),
        files,
        stdin,
        range,
        standalone,
    })
}

const SELECTION_VALUES: &[(&str, &str)] = &[
    ("exclude", "--exclude"),
    ("extend_exclude", "--extend-exclude"),
    ("extension", "--extension"),
];

const SELECTION_FLAGS: &[(&str, &str)] = &[
    ("respect_gitignore", "--respect-gitignore"),
    ("no_respect_gitignore", "--no-respect-gitignore"),
    ("force_exclude", "--force-exclude"),
    ("no_force_exclude", "--no-force-exclude"),
];

fn selection_args(sub: &clap::ArgMatches, files: &[PathBuf]) -> Vec<OsString> {
    let explicit = |id: &str| {
        matches!(
            sub.value_source(id),
            Some(ValueSource::CommandLine | ValueSource::EnvVariable)
        )
    };
    let mut args: Vec<OsString> = Vec::new();
    for (id, flag) in SELECTION_VALUES {
        if explicit(id)
            && let Some(values) = sub.get_raw(id)
        {
            for value in values {
                args.push((*flag).into());
                args.push(value.to_owned());
            }
        }
    }
    for (id, flag) in SELECTION_FLAGS {
        if explicit(id) && sub.get_flag(id) {
            args.push((*flag).into());
        }
    }
    args.extend(files.iter().map(|file| file.as_os_str().to_owned()));
    args
}

impl Invocation {
    pub(crate) fn with_args(&self, user_args: &[OsString]) -> Result<Self, clap::Error> {
        parse(self.mode, user_args, &self.overrides)
    }
}

pub(crate) fn run(invocation: Invocation) -> Result<u8> {
    if invocation.notebook_stdout && std::env::var_os(CHILD).is_none() {
        return relay(invocation.mode, &invocation.user_args);
    }
    if cfg!(windows) && invocation.mode == Mode::Format && !invocation.stdin {
        let captured = crate::ruff_capture::run_captured(&invocation, false)?;
        captured.print(false)?;
        return Ok(captured.code);
    }
    run_here(invocation)
}

pub(crate) fn run_here(invocation: Invocation) -> Result<u8> {
    crate::child::watch_signals();
    let before = notebooks(&invocation)?;
    let status = code(match invocation.mode {
        Mode::Format => crate::fmt::on_large_stacks(|| ruff::run(invocation.args))??,
        Mode::Check => ruff::run(invocation.args)?,
    });
    for Notebook {
        path,
        digest,
        integers,
    } in before
    {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if hash(&bytes) != digest
            && let Some(sorted) = sort_notebook(&bytes, &integers)
            && sorted != bytes
        {
            crate::write::replace(&path, sorted)?;
        }
    }
    Ok(status)
}

fn relay(mode: Mode, user_args: &[OsString]) -> Result<u8> {
    let command = match mode {
        Mode::Check => "lint",
        Mode::Format => "fmt",
    };
    let mut input = Vec::new();
    _ = std::io::stdin().lock().read_to_end(&mut input)?;
    let mut child = crate::child::rasp()?
        .arg(command)
        .args(user_args)
        .env(CHILD, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        drop(stdin.write_all(&input));
    }
    let output = child.wait_with_output()?;
    let stdout = sort_notebook(&output.stdout, &wide_integers(&input)).unwrap_or(output.stdout);
    std::io::stdout().lock().write_all(&stdout)?;
    Ok(output
        .status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(2))
}

fn hash(bytes: &[u8]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

struct Notebook {
    path: PathBuf,
    digest: u64,
    integers: Vec<WideInteger>,
}

fn notebooks(invocation: &Invocation) -> Result<Vec<Notebook>> {
    let plain_files = !invocation.files.is_empty()
        && invocation
            .files
            .iter()
            .all(|file| file.extension().is_none_or(|ext| ext != "ipynb") && file.is_file());
    if !invocation.writes || plain_files {
        return Ok(Vec::new());
    }
    let paths: Vec<PathBuf> =
        discover(&invocation.selection, &invocation.overrides, |files, _| {
            files
                .iter()
                .map(ResolvedFile::path)
                .filter(|path| path.extension().is_some_and(|ext| ext == "ipynb"))
                .map(Path::to_path_buf)
                .collect()
        })?;
    Ok(paths
        .into_iter()
        .filter_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            Some(Notebook {
                path,
                digest: hash(&bytes),
                integers: wide_integers(&bytes),
            })
        })
        .collect())
}

fn sorted(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            serde_json::Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, sorted(value)))
                    .collect(),
            )
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sorted).collect())
        }
        other => other,
    }
}

struct WideInteger {
    pointer: String,
    digits: String,
}

fn wide_integers(notebook: &[u8]) -> Vec<WideInteger> {
    let mut found = Vec::new();
    let long = notebook
        .split(|byte| !byte.is_ascii_digit())
        .any(|digits| digits.len() > 18);
    if long
        && serde_json::from_slice::<serde_json::Value>(notebook).is_ok()
        && let Ok(text) = std::str::from_utf8(notebook)
    {
        collect_wide_integers(text, String::new(), &mut found);
    }
    found
}

fn collect_wide_integers(raw: &str, pointer: String, found: &mut Vec<WideInteger>) {
    let raw = raw.trim();
    if raw.starts_with('{') {
        let fields: BTreeMap<String, &RawValue> = serde_json::from_str(raw).unwrap_or_default();
        for (key, value) in fields {
            let key = key.replace('~', "~0").replace('/', "~1");
            collect_wide_integers(value.get(), format!("{pointer}/{key}"), found);
        }
    } else if raw.starts_with('[') {
        let items: Vec<&RawValue> = serde_json::from_str(raw).unwrap_or_default();
        for (index, value) in items.into_iter().enumerate() {
            collect_wide_integers(value.get(), format!("{pointer}/{index}"), found);
        }
    } else if raw
        .bytes()
        .all(|byte| byte == b'-' || byte.is_ascii_digit())
        && raw.parse::<i64>().is_err()
        && raw.parse::<u64>().is_err()
    {
        found.push(WideInteger {
            pointer,
            digits: raw.to_owned(),
        });
    }
}

fn sort_notebook(bytes: &[u8], integers: &[WideInteger]) -> Option<Vec<u8>> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if !value.get("cells").is_some_and(serde_json::Value::is_array) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mark = ('\u{E000}'..='\u{F8FF}').find(|private| !text.contains(*private))?;
    for (index, integer) in integers.iter().enumerate() {
        if let Some(rounded) = value
            .pointer_mut(&integer.pointer)
            .filter(|now| now.is_f64())
        {
            *rounded = format!("{mark}{index}").into();
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    sorted(value).serialize(&mut serializer).ok()?;
    if !integers.is_empty() {
        let text = String::from_utf8(out).ok()?;
        let quoted = format!("\"{mark}");
        let mut parts = text.split(&quoted);
        let mut exact = parts.next()?.to_owned();
        for part in parts {
            let (index, rest) = part.split_once('"')?;
            exact.push_str(&integers.get(index.parse::<usize>().ok()?)?.digits);
            exact.push_str(rest);
        }
        out = exact.into_bytes();
    }
    if bytes.ends_with(b"\n") {
        out.push(b'\n');
    }
    Some(out)
}

const fn code(status: ruff::ExitStatus) -> u8 {
    match status {
        ruff::ExitStatus::Success => 0,
        ruff::ExitStatus::Failure => 1,
        ruff::ExitStatus::Error => 2,
    }
}

pub(crate) fn explain(rule: &str, rest: &[OsString]) -> Result<ExitCode> {
    let json = rest
        .windows(2)
        .any(|pair| matches!(pair, [flag, value] if flag == "--output-format" && value == "json"))
        || rest.iter().any(|arg| arg == "--output-format=json");
    if json && std::env::var_os(CHILD).is_none() {
        let output = crate::child::rasp()?
            .args(["lint", "--explain", rule])
            .args(rest)
            .env(CHILD, "1")
            .stderr(std::process::Stdio::inherit())
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let relative = SOURCE_PREFIX.as_ref().map_or_else(
            || text.to_string(),
            |pattern| {
                pattern
                    .replace_all(&text, |caps: &regex::Captures<'_>| {
                        let sep = caps.get(1).map_or("/", |m| m.as_str());
                        format!("\"file\": \"crates{sep}ruff_linter{sep}")
                    })
                    .into_owned()
            },
        );
        std::io::stdout().lock().write_all(relative.as_bytes())?;
        return Ok(ExitCode::from(
            output
                .status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(2),
        ));
    }
    let mut command_line: Vec<OsString> = vec!["rasp".into(), "rule".into(), rule.into()];
    command_line.extend(rest.iter().cloned());
    let parsed = Args::command()
        .bin_name("rasp")
        .try_get_matches_from(command_line)
        .and_then(|matches| Args::from_arg_matches(&matches))
        .unwrap_or_else(|error| error.exit());
    Ok(ExitCode::from(code(ruff::run(parsed)?)))
}

#[derive(Debug)]
pub(crate) struct RuffCode {
    pub(crate) code: String,
    pub(crate) stable: usize,
    pub(crate) all: usize,
}

pub(crate) fn ruff_code(code: &str) -> Option<RuffCode> {
    use ruff_linter::rule_selector::{PreviewOptions, RuleSelector};
    let selector: RuleSelector = code.parse().ok()?;
    let all = selector
        .all_rules()
        .filter(|rule| !rule.is_removed())
        .count();
    if all == 0 {
        return None;
    }
    let stable = selector.rules(&PreviewOptions::default()).count();
    let (prefix, suffix) = selector.prefix_and_code();
    Some(RuffCode {
        code: format!("{prefix}{suffix}"),
        stable,
        all,
    })
}
