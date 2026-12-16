use std::io::{self, Write};

use super::language::Lang;
use super::stats::{CodeStats, Language, Languages, Report, grand_total};
use crate::style::Style;

pub(crate) const FALLBACK_ROW_LEN: usize = 81;
const NO_LANG_HEADER_ROW_LEN: usize = 69;
const NO_LANG_ROW_LEN: usize = 63;
const NO_LANG_ROW_LEN_NO_SPACES: usize = 56;
const IDENT_INACCURATE: &str = "(!)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub(crate) enum NumFormat {
    #[default]
    Plain,
    Commas,
    Dots,
    #[value(alias = "underscore")]
    Underscores,
}

impl NumFormat {
    pub(crate) fn format(self, n: usize) -> String {
        let digits = n.to_string();
        let separator = match self {
            Self::Plain => return digits,
            Self::Commas => ',',
            Self::Dots => '.',
            Self::Underscores => '_',
        };
        let mut out = String::with_capacity(digits.len() * 2);
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(separator);
            }
            out.push(c);
        }
        out
    }
}

fn find_char_boundary(s: &str, index: usize) -> usize {
    (index..index + 4)
        .find(|i| s.is_char_boundary(*i))
        .unwrap_or(s.len())
}

fn clip(name: &str, max_len: usize) -> String {
    if name.len() <= max_len {
        return name.to_owned();
    }
    let from = find_char_boundary(name, name.len() + 1 - max_len);
    format!("|{}", name.get(from..).unwrap_or_default())
}

fn report_line(report: &Report, width: usize) -> String {
    let max = width + 2;
    let name = clip(&report.name.to_string_lossy(), max);
    format!(
        " {name: <max$} {:>12} {:>12} {:>12} {:>12}",
        report.stats.lines(),
        report.stats.code,
        report.stats.comments,
        report.stats.blanks,
    )
}

pub(crate) struct Printer<W> {
    writer: W,
    columns: usize,
    path_length: usize,
    list_files: bool,
    num: NumFormat,
    style: Style,
}

impl<W: Write> Printer<W> {
    pub(crate) const fn new(
        columns: usize,
        list_files: bool,
        writer: W,
        num: NumFormat,
        style: Style,
    ) -> Self {
        Self {
            writer,
            columns,
            path_length: columns - NO_LANG_ROW_LEN_NO_SPACES,
            list_files,
            num,
            style,
        }
    }

    fn n(&self, value: usize) -> String {
        self.num.format(value)
    }

    fn row(&mut self) -> io::Result<()> {
        writeln!(self.writer, "{}", "━".repeat(self.columns))
    }

    fn subrow(&mut self) -> io::Result<()> {
        let line = self.style.dim(&"─".repeat(self.columns));
        writeln!(self.writer, "{line}")
    }

    pub(crate) fn header(&mut self) -> io::Result<()> {
        self.row()?;
        let width = self.columns - NO_LANG_HEADER_ROW_LEN;
        let s = self.style;
        let head = |text: &str, w: usize, left: bool| {
            let padded = if left {
                format!("{text:<w$}")
            } else {
                format!("{text:>w$}")
            };
            s.paint("1;34", &padded)
        };
        writeln!(
            self.writer,
            " {} {} {} {} {} {}",
            head("Language", width, true),
            head("Files", 14, false),
            head("Lines", 12, false),
            head("Code", 12, false),
            head("Comments", 12, false),
            head("Blanks", 12, false),
        )?;
        self.row()
    }

    pub(crate) fn inaccuracy_warning(&mut self) -> io::Result<()> {
        writeln!(
            self.writer,
            "Note: results can be inaccurate for languages marked with '{IDENT_INACCURATE}'"
        )
    }

    fn language_name(
        &mut self,
        inaccurate: bool,
        name: &str,
        prefix: Option<&str>,
    ) -> io::Result<()> {
        let mut len = self.columns - NO_LANG_ROW_LEN - prefix.map_or(0, str::len);
        if inaccurate {
            len -= IDENT_INACCURATE.len();
        }
        if let Some(prefix) = prefix {
            write!(self.writer, "{prefix}")?;
        }
        if len < name.len() {
            let precision = len - 1;
            write!(self.writer, " {name:.precision$}|")?;
        } else {
            let padded = self.style.paint("1;35", &format!("{name:<len$}"));
            write!(self.writer, " {padded}")?;
        }
        if inaccurate {
            write!(self.writer, "{IDENT_INACCURATE}")?;
        }
        Ok(())
    }

    fn numbers(&self, files: &str, stats: [usize; 4]) -> String {
        let [lines, code, comments, blanks] = stats;
        format!(
            "{files:>8} {:>12} {:>12} {:>12} {:>12}",
            self.n(lines),
            self.n(code),
            self.n(comments),
            self.n(blanks),
        )
    }

    fn language(&mut self, language: &Language, name: &str) -> io::Result<()> {
        self.language_name(language.inaccurate, name, None)?;
        let line = self.numbers(
            &self.n(language.reports.len()),
            [
                language.lines(),
                language.code,
                language.comments,
                language.blanks,
            ],
        );
        writeln!(self.writer, " {line}")
    }

    fn code_stats(&mut self, lang: Lang, stats: &[CodeStats]) -> io::Result<()> {
        self.language_name(false, lang.name(), Some(" |-"))?;
        let (mut code, mut comments, mut blanks) = (0, 0, 0);
        for summary in stats.iter().map(CodeStats::summarise) {
            code += summary.code;
            comments += summary.comments;
            blanks += summary.blanks;
        }
        if stats.is_empty() {
            return Ok(());
        }
        let line = self.numbers(
            &self.n(stats.len()),
            [code + comments + blanks, code, comments, blanks],
        );
        writeln!(self.writer, " {line}")
    }

    fn report_with_name(&mut self, name: &str, stats: &CodeStats) -> io::Result<()> {
        let max = self.path_length;
        writeln!(
            self.writer,
            " {name: <max$} {:>14} {:>12} {:>12} {:>12}",
            self.n(stats.lines()),
            self.n(stats.code),
            self.n(stats.comments),
            self.n(stats.blanks),
        )
    }

    fn language_total(&mut self, parent: &Language) -> io::Result<()> {
        for (lang, reports) in &parent.children {
            let stats: Vec<CodeStats> = reports.iter().map(|r| r.stats.summarise()).collect();
            self.code_stats(*lang, &stats)?;
        }
        let summary = parent.summarise();
        let stats = CodeStats {
            blanks: summary.blanks,
            code: summary.code,
            comments: summary.comments,
            ..CodeStats::default()
        };
        self.report_with_name("(Total)", &stats)
    }

    fn report(&mut self, lang: Lang, stats: &CodeStats, inaccurate: bool) -> io::Result<()> {
        self.language_name(inaccurate, lang.name(), Some(" |-"))?;
        let line = self.numbers(
            " ",
            [stats.lines(), stats.code, stats.comments, stats.blanks],
        );
        writeln!(self.writer, " {line}")
    }

    fn report_total(&mut self, report: &Report, inaccurate: bool) -> io::Result<()> {
        if report.stats.blobs.is_empty() {
            return Ok(());
        }
        for (lang, stats) in &report.stats.blobs {
            self.report(*lang, stats, inaccurate)?;
        }
        self.report_with_name(&report.name.to_string_lossy(), &report.stats)
    }

    fn files(
        &mut self,
        lang: Lang,
        language: &Language,
        compact: bool,
        sorted: bool,
    ) -> io::Result<()> {
        self.subrow()?;
        let mut reports: Vec<&Report> = language.reports.iter().collect();
        if !sorted {
            reports.sort_by(|a, b| a.name.cmp(&b.name));
        }
        if compact {
            for report in reports {
                writeln!(self.writer, "{}", report_line(report, self.path_length))?;
            }
            return Ok(());
        }
        let (plain, nested): (Vec<&Report>, Vec<&Report>) =
            reports.iter().partition(|r| r.stats.blobs.is_empty());
        for group in [&plain, &nested] {
            let mut first = true;
            for report in group {
                if report.stats.blobs.is_empty() {
                    writeln!(self.writer, "{}", report_line(report, self.path_length))?;
                    continue;
                }
                let shown = report.name.display().to_string();
                if first && plain.is_empty() {
                    writeln!(self.writer, " {shown}")?;
                    first = false;
                } else {
                    let dashes = "-".repeat(self.columns.saturating_sub(4 + shown.len()));
                    writeln!(self.writer, "-- {shown} {dashes}")?;
                }
                let renamed = Report {
                    stats: report.stats.clone(),
                    name: lang.name().into(),
                };
                writeln!(
                    self.writer,
                    " |-{}",
                    report_line(&renamed, self.path_length - 3)
                )?;
                self.report_total(report, language.inaccurate)?;
            }
        }
        Ok(())
    }

    pub(crate) fn results(
        &mut self,
        languages: &[(Lang, &Language)],
        compact: bool,
        sorted: bool,
    ) -> io::Result<()> {
        let (plain, nested): (Vec<_>, Vec<_>) = languages
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .partition(|(_, l)| compact || l.children.is_empty());
        let mut first = true;
        for group in [&plain, &nested] {
            for (lang, language) in group {
                let has_children = !(compact || language.children.is_empty());
                if first {
                    first = false;
                } else if has_children || self.list_files {
                    self.subrow()?;
                }
                self.language(language, lang.name())?;
                if has_children {
                    self.language_total(language)?;
                }
                if self.list_files {
                    self.files(*lang, language, compact, sorted)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn total(&mut self, languages: &Languages) -> io::Result<()> {
        let total = grand_total(languages);
        self.row()?;
        self.language_name(total.inaccurate, "Total", None)?;
        let files: usize = total.children.values().map(Vec::len).sum();
        let s = self.style;
        let blue = |w: usize, v: String| s.paint("34", &format!("{v:>w$}"));
        writeln!(
            self.writer,
            " {} {} {} {} {}",
            blue(8, self.n(files)),
            blue(12, self.n(total.lines())),
            blue(12, self.n(total.code)),
            blue(12, self.n(total.comments)),
            blue(12, self.n(total.blanks)),
        )?;
        self.row()
    }
}

fn display_width(text: &str) -> usize {
    text.chars().count()
}

fn pad(text: &str, width: usize) -> String {
    let fill = width.saturating_sub(display_width(text));
    format!("{text}{}", " ".repeat(fill))
}

fn shorten(text: &str, max: usize) -> String {
    if display_width(text) <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max.saturating_sub(3)).collect();
    format!("{kept}...")
}

#[expect(
    clippy::integer_division,
    reason = "tokei splits the terminal width into whole columns"
)]
pub(crate) fn languages_table(
    writer: &mut impl Write,
    term_width: Option<usize>,
    style: Style,
) -> io::Result<()> {
    let width = term_width.unwrap_or(75).saturating_sub(8);
    let (lang_w, suffix_w) = if width <= 80 {
        (width / 2, width / 2)
    } else {
        (40, width - 40)
    };
    let name_field = lang_w + 5;
    let ext_field = suffix_w.saturating_sub(2);
    let total = name_field + ext_field + 3;
    let line = |name: &str, ext: &str| {
        format!(
            "┃ {}{}┃",
            pad(name, name_field),
            pad(&shorten(ext, ext_field.saturating_sub(1)), ext_field)
        )
    };
    writeln!(writer, "{}", "━".repeat(total))?;
    let head = line("Language", "Extensions");
    let head = head
        .replacen("Language", &style.bold("Language"), 1)
        .replacen("Extensions", &style.bold("Extensions"), 1);
    writeln!(writer, "{head}")?;
    writeln!(writer, "┃{}┃", "━".repeat(total - 2))?;
    for lang in Lang::all() {
        let def = lang.def();
        let ext = if def.key == "Emojicode" {
            format!("{}\u{200b}", def.extensions.join(", "))
        } else if def.extensions.is_empty() {
            "<None>".to_owned()
        } else {
            def.extensions.join(", ")
        };
        writeln!(writer, "{}", line(def.name, &ext))?;
    }
    writeln!(writer, "{}", "━".repeat(total))?;
    writeln!(writer)
}

#[cfg(test)]
mod tests {
    use super::NumFormat;

    #[test]
    fn groups_digits() {
        assert_eq!(NumFormat::Commas.format(1_234_567), "1,234,567", "commas");
        assert_eq!(NumFormat::Dots.format(1234), "1.234", "dots");
        assert_eq!(NumFormat::Underscores.format(123), "123", "short");
        assert_eq!(NumFormat::Plain.format(1234), "1234", "plain");
    }
}
