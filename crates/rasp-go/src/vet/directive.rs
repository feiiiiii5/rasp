use crate::source::Pos;

use super::{Report, before_error_marker};

const DEBUG: &str = "//go:debug";

fn quoted(space: char) -> String {
    match space {
        '\u{B}' => "'\\v'".to_owned(),
        '\u{C}' => "'\\f'".to_owned(),
        '\r' => "'\\r'".to_owned(),
        _ => format!("'\\u{:04x}'", u32::from(space)),
    }
}

struct Checker {
    allows_debug: bool,
    in_header: bool,
}

impl Checker {
    fn comment(&self, pos: Pos, line: &str, report: &mut Report<'_, '_>) {
        if !line.starts_with("//go:") {
            return;
        }
        let line = before_error_marker(line);
        let (verb, rest) = line.split_at(line.find(char::is_whitespace).unwrap_or(line.len()));
        if let Some(space) = rest.chars().next()
            && !matches!(space, ' ' | '\t' | '\n')
        {
            let message = format!("invalid space {} in {verb} directive", quoted(space));
            report.add("directive", pos, message);
        }
        if verb != DEBUG {
            return;
        }
        if !self.allows_debug {
            let message = "//go:debug directive only valid in package main or test";
            report.add("directive", pos, message);
        } else if !self.in_header {
            let message = "//go:debug directive only valid before package declaration";
            report.add("directive", pos, message);
        }
    }
}

pub(super) fn check(report: &mut Report<'_, '_>) {
    let source = report.source;
    let mut checker = Checker {
        allows_debug: source.package() == "main" || source.is_test(),
        in_header: true,
    };
    for group in &source.comments.groups {
        if group.pos() >= source.file.package {
            checker.in_header = false;
        }
        for comment in group.list {
            checker.comment(comment.slash.get(), comment.text, report);
        }
    }
}
