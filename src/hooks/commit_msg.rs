use std::io::Write as _;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context as _, Result};
use regex::{Regex, RegexBuilder};

use super::config::{ConventionalRules, HookConfig};
use super::git;
use crate::config::Config;
use crate::diagnostic::Severity;
use crate::lang::Lang;
use crate::rules::{self, FileCtx};
use crate::style::Style;

pub(crate) const DEFAULT_TYPES: &[&str] = &[
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];
const DEFAULT_MAX_SUBJECT: usize = 100;
const SCISSORS: &str = "------------------------ >8 ------------------------";

static HEADER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^(?P<kind>[A-Za-z]+)(?:\((?P<scope>[^()\r\n]*)\))?(?P<bang>!)?: (?P<subject>.*)$")
        .ok()
});

const ATTRIBUTION: &[&str] = &[
    r"co-authored-by:.*\b(claude|anthropic|openai|chatgpt|gpt-\d|copilot|codex|gemini|cursor|devin|aider|windsurf|codeium|tabnine|amazon q|codewhisperer|jules|sweep|bot)\b",
    r"co-authored-by:.*noreply@(anthropic|openai)\.com",
    r"\bgenerated (with|by|using)\b.*\b(claude|chatgpt|gpt-\d|copilot|codex|gemini|cursor|aider|devin|an? ai|ai|llm|windsurf)\b",
    r"\b(written|created|authored|assisted|drafted) (with|by)\b.*\b(claude|chatgpt|copilot|codex|gemini|cursor|aider|devin|an? ai|llm)\b",
    r"\bclaude[ .]ai/code\b|\bclaude code\b",
    "\u{1F916}",
];

static ATTRIBUTION_SET: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    ATTRIBUTION
        .iter()
        .filter_map(|p| RegexBuilder::new(p).case_insensitive(true).build().ok())
        .collect()
});

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) line: usize,
    pub(crate) severity: Severity,
    pub(crate) message: String,
}

pub(crate) fn clean(raw: &str, comment: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        if line.starts_with(comment) && line.contains(SCISSORS) {
            break;
        }
        if !comment.is_empty() && line.starts_with(comment) {
            continue;
        }
        lines.push(line.trim_end());
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        _ = lines.pop();
    }
    while lines.first().is_some_and(|l| l.is_empty()) {
        _ = lines.remove(0);
    }
    lines.join("\n")
}

fn exempt(subject: &str) -> bool {
    [
        "Merge ",
        "Revert \"",
        "fixup! ",
        "squash! ",
        "amend! ",
        "Reapply \"",
    ]
    .iter()
    .any(|prefix| subject.starts_with(prefix))
}

pub(crate) fn conventional(message: &str, rules: &ConventionalRules) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut lines = message.lines();
    let subject = lines.next().unwrap_or_default();
    if exempt(subject) {
        return problems;
    }
    let error = |message: String| Problem {
        line: 1,
        severity: Severity::Error,
        message,
    };
    let max = rules.max_subject.unwrap_or(DEFAULT_MAX_SUBJECT);
    if subject.chars().count() > max {
        problems.push(error(format!(
            "subject is {} characters, keep it to {max}",
            subject.chars().count()
        )));
    }
    let Some(header) = HEADER.as_ref().and_then(|re| re.captures(subject)) else {
        problems.push(error(
            "subject must look like `type(scope): description`, for example `feat(cli): add hooks`"
                .to_owned(),
        ));
        return problems;
    };
    let kind = header.name("kind").map_or("", |m| m.as_str());
    let allowed: Vec<String> = if rules.types.is_empty() {
        DEFAULT_TYPES.iter().map(|t| (*t).to_owned()).collect()
    } else {
        rules.types.clone()
    };
    if !allowed.iter().any(|t| t == kind) {
        problems.push(error(format!(
            "type `{kind}` is not one of {}",
            allowed.join(", ")
        )));
    }
    match header.name("scope").map(|m| m.as_str().trim()) {
        Some("") => problems.push(error("scope is empty".to_owned())),
        Some(scope) if !rules.scopes.is_empty() => {
            for part in scope.split([',', '/']).map(str::trim) {
                if !rules.scopes.iter().any(|s| s == part) {
                    problems.push(error(format!(
                        "scope `{part}` is not one of {}",
                        rules.scopes.join(", ")
                    )));
                }
            }
        }
        None if rules.require_scope => {
            problems.push(error(
                "a scope is required, like `feat(cli): ...`".to_owned(),
            ));
        }
        _ => {}
    }
    let description = header.name("subject").map_or("", |m| m.as_str());
    if description.trim().is_empty() {
        problems.push(error("description after the colon is empty".to_owned()));
    }
    if lines.next().is_some_and(|second| !second.trim().is_empty()) {
        problems.push(Problem {
            line: 2,
            severity: Severity::Error,
            message: "leave a blank line between the subject and the body".to_owned(),
        });
    }
    problems
}

pub(crate) fn attribution(message: &str, allow: &[String], severity: Severity) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (index, line) in message.lines().enumerate() {
        let lower = line.to_lowercase();
        if allow.iter().any(|a| lower.contains(&a.to_lowercase())) {
            continue;
        }
        if ATTRIBUTION_SET.iter().any(|re| re.is_match(line)) {
            problems.push(Problem {
                line: index + 1,
                severity,
                message: format!("AI attribution found: `{}`", line.trim()),
            });
        }
    }
    problems
}

pub(crate) fn em_dash(message: &str, severity: Severity) -> Vec<Problem> {
    let ctx = FileCtx {
        path: "COMMIT_EDITMSG",
        text: message,
        lang: Lang::detect("COMMIT_EDITMSG"),
    };
    let mut findings = Vec::new();
    rules::no_em_dash(&ctx, &mut findings);
    findings
        .into_iter()
        .map(|finding| Problem {
            line: message
                .get(..finding.start)
                .map_or(1, |before| before.matches('\n').count() + 1),
            severity,
            message: finding.message,
        })
        .collect()
}

pub(crate) fn problems(config: &Config, hook: &HookConfig, message: &str) -> Vec<Problem> {
    let mut problems = Vec::new();
    if let Some(rules) = hook
        .conventional
        .as_ref()
        .and_then(super::config::Conventional::rules)
    {
        problems.extend(conventional(message, &rules));
    }
    let dash = hook.em_dash.unwrap_or_else(|| {
        rules::meta("no-em-dash").map_or(Severity::Off, |meta| rules::base_level(config, meta))
    });
    if dash != Severity::Off {
        problems.extend(em_dash(message, dash));
    }
    let ai = hook.ai_attribution.unwrap_or(Severity::Error);
    if ai != Severity::Off {
        problems.extend(attribution(message, &hook.ai_attribution_allow, ai));
    }
    problems.sort_by_key(|p| p.line);
    problems
}

pub(crate) fn check(
    top: &Path,
    config: &Config,
    hook: &HookConfig,
    file: &Path,
    style: Style,
) -> Result<usize> {
    let raw = std::fs::read_to_string(file)
        .with_context(|| format!("cannot read commit message {}", file.display()))?;
    let comment = match git::config(top, "core.commentChar").as_deref() {
        None | Some("auto") => "#".to_owned(),
        Some(other) => other.to_owned(),
    };
    let message = clean(&raw, &comment);
    if message.is_empty() {
        return Ok(0);
    }
    let found = problems(config, hook, &message);
    let mut err = std::io::stderr().lock();
    let mut errors = 0;
    for problem in &found {
        let label = if problem.severity == Severity::Error {
            errors += 1;
            style.red("error")
        } else {
            style.yellow("warn")
        };
        writeln!(
            err,
            "{label} commit message line {}: {}",
            problem.line, problem.message
        )?;
    }
    if errors > 0 {
        writeln!(
            err,
            "{}",
            style.dim(
                "commit aborted; fix the message, or set RASP_SKIP_HOOKS=commit-msg to bypass"
            )
        )?;
    }
    Ok(errors)
}

#[cfg(test)]
mod tests {
    use super::{ConventionalRules, attribution, clean, conventional, em_dash};
    use crate::diagnostic::Severity;

    #[test]
    fn conventional_headers() {
        let rules = ConventionalRules::default();
        assert!(
            conventional("feat(cli): add hooks", &rules).is_empty(),
            "ok"
        );
        assert!(
            conventional("fix!: drop node 18", &rules).is_empty(),
            "bang"
        );
        assert!(conventional("Merge branch 'x'", &rules).is_empty(), "merge");
        assert_eq!(conventional("added stuff", &rules).len(), 1, "no type");
        assert_eq!(conventional("wip: x", &rules).len(), 1, "bad type");
        assert_eq!(conventional("feat: a\nbody", &rules).len(), 1, "blank line");
        let scoped = ConventionalRules {
            scopes: vec!["cli".to_owned()],
            require_scope: true,
            max_subject: Some(20),
            ..ConventionalRules::default()
        };
        assert_eq!(
            conventional("feat: add", &scoped).len(),
            1,
            "scope required"
        );
        assert_eq!(
            conventional("feat(web): add", &scoped).len(),
            1,
            "scope list"
        );
        assert_eq!(
            conventional("feat(cli): a very long subject line", &scoped).len(),
            1,
            "too long"
        );
    }

    #[test]
    fn attribution_and_dashes() {
        let msg = "feat: x\n\nCo-Authored-By: Claude <noreply@anthropic.com>";
        assert_eq!(attribution(msg, &[], Severity::Error).len(), 1, "claude");
        let cursor = "feat: x\n\nCo-authored-by: Cursor <cursoragent@cursor.com>";
        assert_eq!(attribution(cursor, &[], Severity::Error).len(), 1, "cursor");
        assert!(
            attribution(
                cursor,
                &["cursoragent@cursor.com".to_owned()],
                Severity::Error
            )
            .is_empty(),
            "allowed"
        );
        assert!(
            attribution("fix: generated parser tables", &[], Severity::Error).is_empty(),
            "plain"
        );
        assert_eq!(
            em_dash("feat: a \u{2014} b", Severity::Error).len(),
            1,
            "dash"
        );
    }

    #[test]
    fn strips_comments_and_scissors() {
        let raw = "feat: x\n\n# comment\nbody\n# ------------------------ >8 ------------------------\ndiff";
        assert_eq!(clean(raw, "#"), "feat: x\n\nbody", "clean");
    }
}
