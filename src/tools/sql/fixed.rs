use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Result, anyhow};
use sqruff_lib::core::config::{FluffConfig, Value};
use sqruff_lib::core::linter::core::Linter;
use sqruff_lib::core::linter::linted_file::LintedFile;
use sqruff_lib_core::dialects::init::DialectKind;

use super::config::{self, Settings};
use super::guard::{self, Allowed, Case, Difference};
use super::rules::{self, only_moves_text};
use super::trail::{RuleNames, Trail, known_rules};
use super::withheld::never_changes_case;

pub(super) const UNPARSABLE: &str = "Unparsable section";
const BYTE_ORDER_MARK: char = '\u{feff}';

pub(super) enum Rewritten {
    Text(String),
    Unparsed(String),
    Refused(Difference),
}

pub(super) struct Setup {
    linter: Linter,
    config: FluffConfig,
    case: Case,
    known_rules: Option<RuleNames>,
}

fn allowed_case(codes: &[&str], dialect: DialectKind) -> Case {
    let has = |code: &str| codes.contains(&code) && !never_changes_case(code, dialect);
    if has("CP02") {
        Case::Any
    } else if has("CP03") || has("CP05") {
        Case::Calls
    } else {
        Case::Keywords
    }
}

fn with_rules(config: &FluffConfig) -> Result<Linter> {
    let linter = Linter::new(config.clone(), None, None, true).map_err(|e| anyhow!(e))?;
    linter
        .set_ruleset(&rules::RULES)
        .map_err(|error| anyhow!("{}", error.value))?;
    Ok(linter)
}

fn codes(linter: &Linter) -> Result<Vec<&'static str>> {
    Ok(linter
        .rules()
        .map_err(|error| anyhow!("{}", error.value))?
        .iter()
        .map(|rule| rule.code())
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    Format,
    Fix,
    Lint,
}

struct Known {
    settings: Settings,
    used_for: Use,
    setup: Arc<Setup>,
}

static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());
const MOST_KNOWN: usize = 64;

impl Setup {
    pub(super) fn of(settings: Settings, text: &str, used_for: Use) -> Result<Arc<Self>> {
        if config::has_inline(text) {
            return Self::new(config::with_inline(settings, text)?, used_for).map(Arc::new);
        }
        if let Some(setup) = Self::known(&settings, used_for) {
            return Ok(setup);
        }
        let config = FluffConfig::new(settings.clone(), None, None);
        let setup = Arc::new(Self::new(config, used_for)?);
        let found = Known {
            settings,
            used_for,
            setup: Arc::clone(&setup),
        };
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MOST_KNOWN {
            known.clear();
        }
        known.push(found);
        drop(known);
        Ok(setup)
    }

    fn known(settings: &Settings, used_for: Use) -> Option<Arc<Self>> {
        KNOWN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|known| known.used_for == used_for && known.settings == *settings)
            .map(|known| Arc::clone(&known.setup))
    }

    fn new(mut config: FluffConfig, used_for: Use) -> Result<Self> {
        let mut linter = with_rules(&config)?;
        let mut codes = codes(&linter)?;
        if used_for == Use::Format {
            codes.retain(|code| only_moves_text(code));
            let allowed = codes
                .iter()
                .map(|code| Value::String((*code).into()))
                .collect();
            config.set_core_override("rule_allowlist", Value::Array(allowed));
            linter = with_rules(&config)?;
        }
        Ok(Self {
            case: allowed_case(&codes, config.dialect_kind()),
            known_rules: known_rules(
                &config,
                linter
                    .get_rulepack()
                    .map_err(|error| anyhow!("{}", error.value))?
                    .reference_map(),
            ),
            linter,
            config,
        })
    }

    fn placeholders(&self) -> bool {
        self.config.get("templater", "core").as_string() == Some("placeholder")
    }

    pub(super) fn unparsed(&self, file: &LintedFile) -> String {
        let dialect = self.config.dialect_kind();
        let problem = file
            .violations()
            .iter()
            .find(|violation| violation.rule.is_none());
        match problem {
            None => format!("could not be parsed as {} SQL", dialect.as_ref()),
            Some(problem) if problem.description == UNPARSABLE => format!(
                "could not be parsed as {} SQL at line {}",
                dialect.as_ref(),
                problem.line_no.max(1)
            ),
            Some(problem) => format!(
                "could not be parsed: {}",
                problem.description.trim_end_matches('.')
            ),
        }
    }

    pub(super) fn lint(&self, path: &Path, source: &str) -> Result<LintedFile> {
        let text = source.strip_prefix(BYTE_ORDER_MARK).unwrap_or(source);
        Ok(self.run(path, text, None)?.0)
    }

    fn run(
        &self,
        path: &Path,
        text: &str,
        trail: Option<Trail>,
    ) -> Result<(LintedFile, Option<Trail>)> {
        let fix = trail.is_some();
        rules::start_recording(trail);
        let linted = self
            .linter
            .render_string(text, path.to_string_lossy().into_owned(), &self.config)
            .and_then(|rendered| self.linter.lint_rendered(rendered, fix))
            .map_err(|error| anyhow!("{}", error.value));
        let trail = rules::take_recorded();
        Ok((linted?, trail))
    }

    pub(super) fn fix(&self, path: &Path, source: &str) -> Result<Rewritten> {
        self.fix_with(path, source, |fixed| fixed)
    }

    fn fix_with(
        &self,
        path: &Path,
        source: &str,
        change: impl FnOnce(String) -> String,
    ) -> Result<Rewritten> {
        let text = source.strip_prefix(BYTE_ORDER_MARK).unwrap_or(source);
        let trail = Trail::new(
            text,
            self.case,
            self.placeholders(),
            self.known_rules.clone(),
        );
        let (file, trail) = self.run(path, text, Some(trail))?;
        if file.has_parse_or_templating_errors() {
            return Ok(Rewritten::Unparsed(self.unparsed(&file)));
        }
        let ending = line_ending(text);
        let mut fixed = String::with_capacity(source.len());
        let mut at = 0;
        for patch in file.source_patches() {
            fixed.push_str(text.get(at..patch.source_slice.start).unwrap_or(""));
            if ending == "\n" {
                fixed.push_str(&patch.fixed_raw);
            } else {
                let unix = patch.fixed_raw.replace("\r\n", "\n");
                fixed.push_str(&unix.replace('\n', ending));
            }
            at = patch.source_slice.end;
        }
        fixed.push_str(text.get(at..).unwrap_or(""));
        let fixed = change(fixed);
        if fixed == text {
            return Ok(Rewritten::Text(source.to_owned()));
        }
        let dialect = self.config.get_dialect();
        let explained = trail.map_or(Ok(()), |trail| trail.finish(&fixed, dialect));
        Ok(match explained {
            Ok(()) => {
                let mark = source.get(..source.len() - text.len()).unwrap_or("");
                Rewritten::Text([mark, &fixed].concat())
            }
            Err(difference) => Rewritten::Refused(difference),
        })
    }
}

fn line_ending(text: &str) -> &'static str {
    let lines = memchr::memchr_iter(b'\n', text.as_bytes()).count();
    let pairs = memchr::memmem::find_iter(text.as_bytes(), b"\r\n").count();
    if pairs * 2 > lines { "\r\n" } else { "\n" }
}

pub(super) fn same_code(setup: &Setup, before: &str, after: &str) -> Result<(), Difference> {
    guard::compare(
        before,
        after,
        &Allowed {
            dialect: setup.config.get_dialect(),
            case: Case::Keywords,
            placeholders: setup.placeholders(),
            keywords: None,
        },
    )
}

#[cfg(test)]
mod tests;
