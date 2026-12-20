use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use sha2::{Digest as _, Sha256};

use crate::diagnostic::Diagnostic;

fn normalize(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digest(rule: &str, path: &str, text: &str, symbol: &str, occurrence: usize) -> String {
    let mut hasher = Sha256::new();
    for part in [rule, path, text, symbol] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hasher.update(occurrence.to_string().as_bytes());
    let mut hex = crate::output::hex(&hasher.finalize());
    hex.truncate(16);
    hex
}

pub(crate) fn fingerprints(root: &Path, diagnostics: &[Diagnostic]) -> Vec<String> {
    let mut sources: HashMap<&str, Vec<String>> = HashMap::new();
    let mut seen: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    diagnostics
        .iter()
        .map(|diagnostic| {
            let lines = sources.entry(diagnostic.path.as_str()).or_insert_with(|| {
                crate::engine::read_text(root.join(&diagnostic.path))
                    .map_or_else(|_| Vec::new(), |text| text.lines().map(normalize).collect())
            });
            let text = diagnostic
                .line
                .checked_sub(1)
                .and_then(|index| lines.get(index))
                .cloned()
                .unwrap_or_default();
            let key = (diagnostic.rule.clone(), diagnostic.path.clone(), text);
            let occurrence = seen.entry(key.clone()).or_insert(0);
            let fingerprint = digest(&key.0, &key.1, &key.2, "", *occurrence);
            *occurrence += 1;
            fingerprint
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Severity;

    fn at(line: usize) -> Diagnostic {
        Diagnostic {
            rule: "eslint/no-debugger".to_owned(),
            severity: Severity::Error,
            path: "a.js".to_owned(),
            line,
            column: 1,
            end_line: line,
            end_column: 2,
            message: String::new(),
            source: None,
            fixable: false,
        }
    }

    #[test]
    fn fingerprints_survive_moved_lines_and_count_repeats() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.js"),
            "debugger;\nlet a = 1;\n  debugger;\n",
        )
        .unwrap();
        let before = fingerprints(dir.path(), &[at(1), at(3)]);
        assert_eq!(before[0].len(), 16);
        assert_ne!(
            before[0], before[1],
            "the second identical line gets the next occurrence index"
        );
        std::fs::write(
            dir.path().join("a.js"),
            "let b = 2;\n\ndebugger;\nlet a = 1;\ndebugger;\n",
        )
        .unwrap();
        let after = fingerprints(dir.path(), &[at(3), at(5)]);
        assert_eq!(before, after);
    }
}
