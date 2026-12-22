use crate::constraint::{self, Expr};
use crate::source::Pos;
use crate::unicode::{is_digit, is_letter};

use super::{Report, before_error_marker};

const NAME: &str = "buildtag";

fn is_go_version(tag: &str) -> bool {
    tag == "go1"
        || tag.split_once("go1.").is_some_and(|(_, minor)| {
            !minor.is_empty()
                && minor.bytes().all(|byte| byte.is_ascii_digit())
                && minor.parse::<i64>().is_ok()
        })
}

fn is_malformed_version(tag: &str) -> bool {
    if tag.starts_with("go1") {
        return !is_go_version(tag);
    }
    ["go.", "g1.", "go"].iter().any(|prefix| {
        tag.strip_prefix(prefix)
            .is_some_and(|suffix| is_go_version(&format!("go1.{suffix}")))
    })
}

struct Checker<'r, 'a, 's> {
    report: &'r mut Report<'a, 's>,
    plus_build_ok: bool,
    go_build_ok: bool,
    cross_check: bool,
    in_star: bool,
    go_build: Option<(Pos, Option<Expr>)>,
    plus_build_pos: Option<Pos>,
    plus_build: Option<Expr>,
}

impl Checker<'_, '_, '_> {
    fn error(&mut self, pos: Pos, message: impl Into<String>) {
        self.report.add(NAME, pos, message.into());
        self.cross_check = false;
    }

    fn comment(&mut self, pos: Pos, text: &str) {
        if text.starts_with("//") {
            if text.contains("+build") {
                self.plus_build_line(pos, text);
            }
            if text.contains("//go:build") {
                self.go_build_line(pos, text);
            }
        } else if let Some((first, _)) = text.split_once('\n') {
            self.in_star = true;
            let mut offset = first.len() + 1;
            for line in text[offset..].split_inclusive('\n') {
                if line.starts_with("//") {
                    self.comment(pos.plus(offset), line);
                }
                offset += line.len();
            }
            self.in_star = false;
        }
    }

    fn go_build_line(&mut self, pos: Pos, line: &str) {
        if !constraint::is_go_build(line) {
            if !line.starts_with("//go:build")
                && constraint::is_go_build(&format!("//{}", line[2..].trim()))
            {
                let message = "malformed //go:build line (space between // and go:build)";
                self.report.add(NAME, pos, message);
            }
            return;
        }
        if !self.go_build_ok || self.in_star {
            self.error(pos, "misplaced //go:build comment");
            return;
        }
        let is_first = self.go_build.is_none();
        if is_first {
            self.go_build = Some((pos, None));
        } else {
            self.error(pos, "unexpected extra //go:build line");
        }
        match constraint::parse(before_error_marker(line)) {
            Ok(expr) => {
                self.tags(pos, &expr);
                if let Some((_, parsed @ None)) = &mut self.go_build {
                    *parsed = Some(expr);
                }
            }
            Err(message) => self.error(pos, message),
        }
    }

    fn plus_build_line(&mut self, pos: Pos, line: &str) {
        let line = line.trim();
        if !constraint::is_plus_build(line) {
            if self.plus_build_ok && !line.starts_with("// want") {
                self.report
                    .add(NAME, pos, "possible malformed +build comment");
            }
            return;
        }
        if !self.plus_build_ok {
            self.error(pos, "misplaced +build comment");
        }
        let _ = self.plus_build_pos.get_or_insert(pos);
        let line = before_error_marker(line);
        for argument in line[2..].split_whitespace().skip(1) {
            for element in argument.split(',') {
                if element.starts_with("!!") {
                    self.error(
                        pos,
                        format!("invalid double negative in build constraint: {argument}"),
                    );
                    continue;
                }
                let element = element.strip_prefix('!').unwrap_or(element);
                if !element
                    .chars()
                    .all(|c| is_letter(c) || is_digit(c) || c == '_' || c == '.')
                {
                    self.error(
                        pos,
                        format!("invalid non-alphanumeric build constraint: {argument}"),
                    );
                }
            }
        }
        if !self.cross_check {
            return;
        }
        match constraint::parse(line) {
            Ok(expr) => {
                self.tags(pos, &expr);
                self.plus_build = Some(join(self.plus_build.take(), expr));
            }
            Err(message) => self.error(pos, message),
        }
    }

    fn tags(&mut self, pos: Pos, expr: &Expr) {
        for tag in expr.tags() {
            if is_malformed_version(tag) {
                let message = format!("invalid go version \"{tag}\" in build constraint");
                self.report.add(NAME, pos, message);
            }
        }
    }

    fn finish(self) {
        let (true, Some(plus_pos), Some((go_pos, Some(go_build)))) =
            (self.cross_check, self.plus_build_pos, &self.go_build)
        else {
            return;
        };
        let lines = match constraint::plus_build_lines(go_build) {
            Ok(lines) => lines,
            Err(message) => {
                self.report.add(NAME, *go_pos, message);
                return;
            }
        };
        let mut want = None;
        for line in &lines {
            let Ok(expr) = constraint::parse(line) else {
                return;
            };
            want = Some(join(want, expr));
        }
        if want.map(|expr| expr.to_string()) != self.plus_build.map(|expr| expr.to_string()) {
            let message = "+build lines do not match //go:build condition";
            self.report.add(NAME, plus_pos, message);
        }
    }
}

fn join(left: Option<Expr>, right: Expr) -> Expr {
    match left {
        Some(left) => Expr::and(left, right),
        None => right,
    }
}

pub(super) fn check(report: &mut Report<'_, '_>) {
    let source = report.source;
    let mut checker = Checker {
        report,
        plus_build_ok: true,
        go_build_ok: true,
        cross_check: true,
        in_star: false,
        go_build: None,
        plus_build_pos: None,
        plus_build: None,
    };
    for group in &source.comments.groups {
        if group.end().after(1) >= source.file.package {
            checker.plus_build_ok = false;
        }
        if group.pos() >= source.file.package {
            checker.go_build_ok = false;
        }
        for comment in group.list {
            if !comment.is_line() {
                checker.plus_build_ok = false;
            }
            checker.comment(comment.slash.get(), comment.text);
        }
    }
    checker.finish();
}
