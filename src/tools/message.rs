use std::sync::OnceLock;

const LONGEST: usize = 400;

pub(crate) fn message(text: &str) -> String {
    if verbose() {
        text.trim().to_owned()
    } else {
        summary(text)
    }
}

fn verbose() -> bool {
    static VERBOSE: OnceLock<bool> = OnceLock::new();
    *VERBOSE.get_or_init(|| std::env::args_os().any(|arg| arg == "--verbose"))
}

fn summary(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let error = lines
        .iter()
        .position(|line| starts_with(line, "error:") || starts_with(line, "error["))
        .unwrap_or(0);
    let mut told = lines
        .iter()
        .skip(error)
        .filter(|line| !is_noise(line))
        .copied();
    let Some(first) = told.next().or_else(|| lines.first().copied()) else {
        return String::new();
    };
    let mut message = first.trim().to_owned();
    while message.ends_with(':') || message.ends_with(" imports") {
        let Some(next) = told.next() else {
            break;
        };
        message.push(' ');
        message.push_str(next.trim());
    }
    if let Some(place) = told.next().and_then(location) {
        message.push(' ');
        message.push_str(&place);
    }
    if let Some((end, _)) = message.char_indices().nth(LONGEST) {
        message.truncate(end);
        message.push_str("...");
    }
    message
}

fn starts_with(line: &str, prefix: &str) -> bool {
    line.trim_start()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn is_noise(line: &str) -> bool {
    ["warning:", "go: downloading ", "go: finding ", "Picked up "]
        .iter()
        .any(|prefix| starts_with(line, prefix))
        || (line.starts_with(char::is_whitespace) && starts_with(line, "at "))
}

fn location(line: &str) -> Option<String> {
    let text = line.trim();
    if let Some(place) = text.strip_prefix("--> ") {
        return Some(format!("at {place}"));
    }
    (text.starts_with("on ") && text.contains(" line "))
        .then(|| text.trim_end_matches(':').to_owned())
}

#[cfg(test)]
mod tests {
    use super::summary;

    #[test]
    fn a_rustfmt_error_keeps_its_place_and_drops_the_shuffled_warning() {
        let text = |set: &str| {
            format!(
                "Warning: can't set `ignore = IgnoreList {{ path_set: {{{set}}} }}`, unstable features are only available in nightly channel.\nerror: this file contains an unclosed delimiter\n --> src/lib.rs:1:13\n  |\n1 | fn main( {{}}\n"
            )
        };
        let told = "error: this file contains an unclosed delimiter at src/lib.rs:1:13";
        assert_eq!(summary(&text("\"a\", \"b\"")), told);
        assert_eq!(summary(&text("\"b\", \"a\"")), told);
    }

    #[test]
    fn a_line_that_only_introduces_the_reason_takes_the_next_one() {
        assert_eq!(
            summary(
                "go: downloading example.com/b v1.0.0\ngo: finding module for package example.com/c\ngo: example.com/a imports\n\texample.com/c: cannot find module\n"
            ),
            "go: example.com/a imports example.com/c: cannot find module"
        );
        assert_eq!(
            summary(
                "Could not format because the source could not be parsed:\n\nline 2, column 1 of d.dart: Expected an identifier.\n  |\n"
            ),
            "Could not format because the source could not be parsed: line 2, column 1 of d.dart: Expected an identifier."
        );
    }

    #[test]
    fn cargo_progress_before_the_error_is_dropped() {
        assert_eq!(
            summary(
                "    Blocking waiting for file lock on package cache\n    Updating crates.io index\nerror: failed to parse manifest at `Cargo.toml`\n"
            ),
            "error: failed to parse manifest at `Cargo.toml`"
        );
    }

    #[test]
    fn a_terraform_error_keeps_its_line() {
        assert_eq!(
            summary(
                "Error: Unclosed configuration block\n\n  on m.tf line 1, in resource \"a\":\n   1: resource \"a\" {\n"
            ),
            "Error: Unclosed configuration block on m.tf line 1, in resource \"a\""
        );
    }

    #[test]
    fn stack_frames_are_dropped_and_long_lines_are_cut() {
        assert_eq!(
            summary("java.lang.IllegalStateException: no\n\tat a.B.c(B.java:1)\n"),
            "java.lang.IllegalStateException: no"
        );
        assert_eq!(summary(&"é".repeat(500)).chars().count(), 403);
        assert_eq!(
            summary(
                "hadolint: empty input\nCallStack (from HasCallStack):\n  error, called at Text.hs:1:1\n"
            ),
            "hadolint: empty input"
        );
        assert_eq!(summary("warning: only this\n"), "warning: only this");
        assert_eq!(summary(""), "");
    }
}
