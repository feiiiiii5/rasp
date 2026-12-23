use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use sqruff_lib::core::linter::discovery::{PathDiscoveryOptions, paths_from_path_with_options};
use sqruff_lib::ignore::IgnoreFile;

use self::config::settings;
use self::fixed::{Rewritten, Setup, UNPARSABLE, Use, same_code};
use self::limits::Limits;
use super::lint_cache::Linted;
use super::{Corrected, FileFailure, Fixed, Found};
use crate::diagnostic::Severity;
use crate::fmt::Left;

mod config;
mod fixed;
mod guard;
mod lexer;
mod limits;
mod literals;
mod names;
mod rules;
mod trail;
mod withheld;

pub(crate) fn is_sql(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("sql"))
}

fn quiet() {
    if log::max_level() > log::LevelFilter::Warn {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    quiet();
    let settings = settings(path)?;
    Limits::new(&settings)?.require(text)?;
    match Setup::of(settings, text, Use::Format)?.fix(path, text)? {
        Rewritten::Text(fixed) => Ok(fixed),
        Rewritten::Unparsed(reason) => Err(Left(reason).into()),
        Rewritten::Refused(difference) => Err(refused(&difference)),
    }
}

pub(crate) fn keeps_code(path: &Path, before: &str, after: &str) -> Result<bool> {
    let setup = Setup::of(settings(path)?, before, Use::Format)?;
    Ok(same_code(&setup, before, after).is_ok())
}

fn refused(difference: &guard::Difference) -> anyhow::Error {
    anyhow!("formatting would damage {difference}, so the file was left as it is")
}

#[derive(Debug)]
pub(crate) struct RefusedFix {
    path: String,
    difference: String,
}

impl std::fmt::Display for RefusedFix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: the fixes of sqruff would damage {}, so none of them was applied",
            self.path, self.difference
        )
    }
}

impl std::error::Error for RefusedFix {}

pub(crate) fn in_scope(
    root: &Path,
    files: Vec<PathBuf>,
    stdin: Option<&str>,
) -> Result<Vec<PathBuf>> {
    crate::fmt::on_large_stack(|| within_limits(root, files, stdin))?
}

fn within_limits(root: &Path, files: Vec<PathBuf>, stdin: Option<&str>) -> Result<Vec<PathBuf>> {
    let ignore = IgnoreFile::new_from_root(root)
        .map_err(|error| anyhow!("cannot read .sqruffignore: {error}"))?;
    let mut limits: HashMap<Option<PathBuf>, Option<Limits>> = HashMap::new();
    let mut readable = HashSet::new();
    let mut kept = Vec::with_capacity(files.len());
    for file in files {
        if !is_sql(&file.to_string_lossy()) {
            kept.push(file);
            continue;
        }
        check_ignore_files(root, &file, &mut readable)?;
        if ignored(root, &ignore, &file) {
            continue;
        }
        let parent = file.parent().map(Path::to_path_buf);
        let limits = *limits.entry(parent).or_insert_with(|| {
            settings(&file)
                .and_then(|settings| Limits::new(&settings))
                .ok()
        });
        let reason = limits.filter(|limits| !limits.fail).and_then(|limits| {
            stdin.map_or_else(
                || limits.exceeded_by(&file),
                |text| limits.exceeded_by_text(text),
            )
        });
        match reason {
            Some(reason) => crate::skipped::report(&file, &reason),
            None => kept.push(file),
        }
    }
    Ok(kept)
}

fn check_ignore_files(root: &Path, file: &Path, readable: &mut HashSet<PathBuf>) -> Result<()> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let parent = file.parent().unwrap_or(file);
    let parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    for directory in parent.ancestors() {
        if !readable.insert(directory.to_path_buf()) {
            break;
        }
        let path = directory.join(".sqlfluffignore");
        if path.is_file()
            && let (_, Some(error)) = ignore::gitignore::Gitignore::new(&path)
        {
            return Err(error)
                .with_context(|| format!("cannot read {}", crate::skipped::shown(&path)));
        }
        if root.starts_with(directory) {
            break;
        }
    }
    Ok(())
}

fn ignored(root: &Path, ignore: &IgnoreFile, file: &Path) -> bool {
    let options = PathDiscoveryOptions {
        working_path: Some(root.to_string_lossy().into_owned()),
        target_file_exts: &[".sql".to_owned()],
        ignorer: Some(&|path| ignore.is_ignored(path)),
        check_non_existent_file: true,
        ..PathDiscoveryOptions::default()
    };
    paths_from_path_with_options(file.to_path_buf(), options).is_empty()
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Fixed {
    crate::fmt::on_large_stack(|| fix_files(root, files)).unwrap_or_else(|error| Err(error).into())
}

fn fix_files(root: &Path, files: &[PathBuf]) -> Fixed {
    quiet();
    let mut fixed = Fixed::default();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        match fix_file(file, &text) {
            Ok(Rewritten::Text(after)) => fixed.save([Corrected {
                path: file.clone(),
                before: text.into_bytes(),
                after: after.into_bytes(),
            }]),
            Ok(Rewritten::Unparsed(reason)) => {
                crate::skipped::report(file, &format!("it {reason}"));
            }
            Ok(Rewritten::Refused(difference)) => fixed.fail(RefusedFix {
                path: crate::skipped::shown(file),
                difference: difference.to_string(),
            }),
            Err(error) => {
                let path = crate::engine::relative(root, file);
                fixed.fail(error.context(format!("cannot fix {path}")));
            }
        }
    }
    fixed
}

fn fix_file(file: &Path, text: &str) -> Result<Rewritten> {
    let settings = settings(file)?;
    if Limits::new(&settings)?.require(text).is_err() {
        return Ok(Rewritten::Text(text.to_owned()));
    }
    Setup::of(settings, text, Use::Fix)?.fix(file, text)
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    crate::fmt::on_large_stack(|| lint_files(root, files))
}

const LARGE_FILE: &str = "sqruff/large_file_skip_fail";

fn lint_files(root: &Path, files: &[PathBuf]) -> Linted {
    quiet();
    let mut linted = Linted::default();
    for file in files {
        let path = crate::engine::relative(root, file);
        if let Err(error) = lint_file(file, &path, &mut linted) {
            linted.failed.push(FileFailure {
                tool: "sqruff",
                path,
                reason: format!("{error:#}"),
            });
        }
    }
    linted
}

fn lint_file(file: &Path, rel: &str, linted: &mut Linted) -> Result<()> {
    let text = std::fs::read_to_string(file)?;
    let settings = settings(file)?;
    let found = |rule: String, severity: Severity, (line, column): (usize, usize), message| Found {
        rule,
        severity,
        path: rel.to_owned(),
        line,
        column,
        end_line: line,
        end_column: column,
        message,
        fixes: Vec::new(),
    };
    if let Err(error) = Limits::new(&settings)?.require(&text) {
        let rule = LARGE_FILE.to_owned();
        linted
            .found
            .push(found(rule, Severity::Error, (1, 1), error.to_string()));
        return Ok(());
    }
    let setup = Setup::of(settings, &text, Use::Lint)?;
    let result = setup.lint(file, &text)?;
    if result.has_parse_or_templating_errors() {
        linted.failed.push(FileFailure {
            tool: "sqruff",
            path: rel.to_owned(),
            reason: format!("it {}", setup.unparsed(&result)),
        });
    }
    linted.found.extend(
        result
            .violations()
            .iter()
            .filter(|violation| violation.rule.is_some() || violation.description != UNPARSABLE)
            .map(|violation| {
                let severity = if violation.warning {
                    Severity::Warn
                } else {
                    Severity::Error
                };
                found(
                    format!("sqruff/{}", violation.rule_code()),
                    severity,
                    (violation.line_no, violation.line_pos),
                    violation.description.clone(),
                )
            }),
    );
    Ok(())
}
