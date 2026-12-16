use std::io::IsTerminal;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Style {
    pub(crate) color: bool,
}

impl Style {
    pub(crate) fn detect(stream_is_terminal: bool) -> Self {
        let forced = std::env::var_os("FORCE_COLOR").is_some_and(|v| v != "0")
            || std::env::var_os("CLICOLOR_FORCE").is_some_and(|v| v != "0");
        let disabled = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        Self {
            color: !disabled && (forced || stream_is_terminal),
        }
    }

    pub(crate) fn stdout() -> Self {
        Self::detect(std::io::stdout().is_terminal())
    }

    pub(crate) fn paint(self, code: &str, text: &str) -> String {
        if self.color {
            format!("\u{1b}[{code}m{text}\u{1b}[0m")
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn red(self, text: &str) -> String {
        self.paint("31", text)
    }
    pub(crate) fn green(self, text: &str) -> String {
        self.paint("32", text)
    }
    pub(crate) fn yellow(self, text: &str) -> String {
        self.paint("33", text)
    }
    pub(crate) fn cyan(self, text: &str) -> String {
        self.paint("36", text)
    }
    pub(crate) fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }
    pub(crate) fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }
    pub(crate) fn underline(self, text: &str) -> String {
        self.paint("4", text)
    }
}

#[expect(
    clippy::integer_division,
    reason = "truncating to whole display units is intended"
)]
pub(crate) fn duration(d: std::time::Duration) -> String {
    let micros = d.as_micros();
    if micros < 1_000 {
        format!("{micros}µs")
    } else if micros < 1_000_000 {
        format!("{}ms", micros / 1_000)
    } else {
        let millis = d.as_millis();
        format!("{}.{:02}s", millis / 1_000, (millis % 1_000) / 10)
    }
}

#[expect(clippy::integer_division, reason = "rough capacity estimate")]
pub(crate) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(crate) fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("{n} {word}")
    } else {
        format!("{} {word}s", thousands(n))
    }
}

pub(crate) fn timing(style: Style, label: &str, elapsed: std::time::Duration) -> String {
    style.dim(&format!("{label} in")) + " " + &style.bold(&style.cyan(&duration(elapsed)))
}

pub(crate) fn in_ci() -> bool {
    std::env::var_os("CI").is_some_and(|v| v != "false" && v != "0")
        || std::env::var_os("GITHUB_ACTIONS").is_some()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{duration, thousands};

    #[test]
    fn formats_numbers_and_durations() {
        assert_eq!(thousands(1_234_567), "1,234,567", "thousands");
        assert_eq!(thousands(12), "12", "small");
        assert_eq!(duration(Duration::from_micros(420)), "420µs", "micros");
        assert_eq!(duration(Duration::from_millis(38)), "38ms", "millis");
        assert_eq!(duration(Duration::from_millis(2310)), "2.31s", "seconds");
    }
}
