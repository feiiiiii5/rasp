use std::sync::LazyLock;

use regex::{Captures, Regex};

const LOCATION: &str = r"(?:[A-Za-z]:\\[^\s:\x1b\]]*|[A-Za-z0-9_.~][^\s:\x1b\]]*\\[^\s:\x1b\]]*)";

static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            format!(
                r"(?m)^((?:\x1b\[[0-9;]*m)*(?:[ \t]*(?:\x1b\[[0-9;]*m)*(?:-->|╭─\[|,-\[)(?:\x1b\[[0-9;]*m)*[ \t]*|Would reformat: |(?:---|\+\+\+) |error: Failed to [a-z]+ )?(?:\x1b\[[0-9;]*m)*)({LOCATION})"
            ),
            r"\",
        ),
        (
            r#"("(?:filename|path|file|filePath|uri)"[ \t]*:[ \t]*")((?:[^"\\]|\\.)*)"#.to_owned(),
            r"\\",
        ),
        (
            r#"(\b(?:name|classname|file)=")([^"<>\s]*\\[^"<>\s]*)"#.to_owned(),
            r"\",
        ),
        (
            r#"(\b(?:file|sourcepath)=)([^,;\s"]*\\[^,;\s"]*)"#.to_owned(),
            r"\",
        ),
        (format!(r"(?m)(^::[a-z]+ [^\n]*?::)({LOCATION})"), r"\"),
    ]
    .into_iter()
    .filter_map(|(pattern, separator)| Regex::new(&pattern).ok().map(|regex| (regex, separator)))
    .collect()
});

pub(crate) fn forward(text: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(text).into_owned();
    if !cfg!(windows) {
        return text.into_bytes();
    }
    RULES
        .iter()
        .fold(text, |text, (regex, separator)| {
            regex
                .replace_all(&text, |caps: &Captures<'_>| {
                    let lead = caps.get(1).map_or("", |found| found.as_str());
                    let path = caps.get(2).map_or("", |found| found.as_str());
                    format!("{lead}{}", path.replace(separator, "/"))
                })
                .into_owned()
        })
        .into_bytes()
}
