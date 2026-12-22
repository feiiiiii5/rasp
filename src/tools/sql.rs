use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use sqruff_lib::core::config::{FluffConfig, Value};
use sqruff_lib::core::linter::core::Linter;

use super::lint_cache::Linted;
use super::{FileFailure, Found};
use crate::diagnostic::Severity;

pub(crate) fn is_sql(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("sql"))
}

fn quiet() {
    if log::max_level() > log::LevelFilter::Warn {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

fn config(root: &Path) -> Result<FluffConfig> {
    FluffConfig::from_path(root, None, false, None).map_err(|error| anyhow!("{}", error.value))
}

fn linter(root: &Path, parse_errors: bool) -> Result<(Linter, FluffConfig)> {
    quiet();
    let config = config(root)?;
    let linter = Linter::new(config.clone(), None, None, parse_errors).map_err(|e| anyhow!(e))?;
    Ok((linter, config))
}

fn fix_text(linter: &Linter, config: &FluffConfig, path: &Path, text: &str) -> Result<String> {
    let file = linter
        .lint_string(text, Some(path.to_string_lossy().into_owned()), true)
        .map_err(|error| anyhow!("{}", error.value))?;
    let unparsable_ok = config
        .get("fix_even_unparsable", "core")
        .as_bool()
        .unwrap_or(false);
    if !file.has_fixes() || (file.has_parse_or_templating_errors() && !unparsable_ok) {
        return Ok(text.to_owned());
    }
    Ok(file.fix_string())
}

fn only_moves_text(code: &str) -> bool {
    code.starts_with("LT") || matches!(code, "CP01" | "CP04" | "JJ01")
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    quiet();
    let mut config = config(&std::env::current_dir()?)?
        .make_child_from_path(path)
        .map_err(|error| anyhow!("{}", error.value))?;
    let new = |config: &FluffConfig| {
        Linter::new(config.clone(), None, None, true).map_err(|error| anyhow!(error))
    };
    let allowed = new(&config)?
        .rules()
        .map_err(|error| anyhow!("{}", error.value))?
        .iter()
        .map(|rule| rule.code())
        .filter(|code| only_moves_text(code))
        .map(|code| Value::String(code.into()))
        .collect();
    config.set_core_override("rule_allowlist", Value::Array(allowed));
    fix_text(&new(&config)?, &config, path, text)
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Result<usize> {
    let (linter, config) = linter(root, true)?;
    let mut fixed = 0;
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let updated = fix_text(&linter, &config, file, &text)?;
        if updated != text {
            crate::engine::overwrite(file, &text, &updated)?;
            fixed += 1;
        }
    }
    Ok(fixed)
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    let (linter, _) = linter(root, false)?;
    let mut linted = Linted::default();
    for file in files {
        let path = crate::engine::relative(root, file);
        match lint_file(&linter, file, &path) {
            Ok(found) => linted.found.extend(found),
            Err(error) => linted.failed.push(FileFailure {
                tool: "sqruff",
                path,
                reason: format!("{error:#}"),
            }),
        }
    }
    Ok(linted)
}

fn lint_file(linter: &Linter, file: &Path, rel: &str) -> Result<Vec<Found>> {
    let text = std::fs::read_to_string(file)?;
    let linted = linter
        .lint_string(&text, Some(file.to_string_lossy().into_owned()), false)
        .map_err(|error| anyhow!("{}", error.value))?;
    Ok(linted
        .violations()
        .iter()
        .map(|violation| Found {
            rule: format!("sqruff/{}", violation.rule_code()),
            severity: if violation.warning {
                Severity::Warn
            } else {
                Severity::Error
            },
            path: rel.to_owned(),
            line: violation.line_no,
            column: violation.line_pos,
            end_line: violation.line_no,
            end_column: violation.line_pos,
            message: violation.description.clone(),
            fixes: Vec::new(),
        })
        .collect())
}
