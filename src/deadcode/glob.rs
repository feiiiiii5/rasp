#![expect(
    clippy::excessive_nesting,
    reason = "AST, glob and graph walks mirror nested node shapes"
)]

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use fancy_regex::Regex;
use regex::escape;

#[derive(Debug, Clone)]
pub(crate) struct Glob {
    base: String,
    regex: Regex,
}

impl Glob {
    pub(crate) fn is_match(&self, path: &str) -> bool {
        path.starts_with(&self.base) && self.regex.is_match(path).unwrap_or(false)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Patterns {
    include: Vec<Glob>,
    exclude: Vec<Glob>,
}

impl Patterns {
    pub(crate) fn new<S: AsRef<str>>(patterns: &[S]) -> Self {
        let mut set = Self::default();
        for pattern in patterns {
            set.add(pattern.as_ref());
        }
        set
    }

    pub(crate) fn add(&mut self, pattern: &str) {
        let (negated, body) = pattern
            .strip_prefix('!')
            .map_or((false, pattern), |rest| (true, rest));
        let body = body.strip_prefix("./").unwrap_or(body);
        let Some(regex) = compile(body) else {
            return;
        };
        if negated {
            self.exclude.push(regex);
        } else {
            self.include.push(regex);
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.include.is_empty()
    }

    pub(crate) fn matches(&self, path: &str) -> bool {
        self.include.iter().any(|r| r.is_match(path))
            && !self.exclude.iter().any(|r| r.is_match(path))
    }
}

pub(crate) fn compile(pattern: &str) -> Option<Glob> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut index = 0;
    let body = translate(&chars, &mut index, &[]);
    let base = if pattern.contains('\\') {
        ""
    } else {
        base_dir(pattern)
    };
    Some(Glob {
        base: base.to_owned(),
        regex: Regex::new(&format!("^{body}$")).ok()?,
    })
}

fn at(chars: &[char], index: usize) -> Option<char> {
    chars.get(index).copied()
}

#[expect(clippy::too_many_lines, reason = "one match over every glob token")]
fn translate(chars: &[char], index: &mut usize, stops: &[char]) -> String {
    let mut out = String::new();
    while let Some(c) = at(chars, *index) {
        if stops.contains(&c) {
            break;
        }
        let next = at(chars, *index + 1);
        match c {
            '\\' => {
                if let Some(escaped) = next {
                    out.push_str(&escape(&escaped.to_string()));
                    *index += 2;
                } else {
                    *index += 1;
                }
            }
            '*' if next == Some('*') => {
                let starts_segment = *index == 0 || at(chars, *index - 1) == Some('/');
                let after = at(chars, *index + 2);
                if starts_segment && after == Some('/') {
                    out.push_str("(?:.*/)?");
                    *index += 3;
                } else if starts_segment && after.is_none() {
                    if out.ends_with('/') {
                        _ = out.pop();
                        out.push_str("(?:/.*)?");
                    } else {
                        out.push_str(".*");
                    }
                    *index += 2;
                } else {
                    out.push_str("[^/]*");
                    *index += 2;
                }
            }
            '*' | '?' | '+' | '@' | '!' if next == Some('(') => {
                *index += 2;
                let mut alternatives = Vec::new();
                loop {
                    alternatives.push(translate(chars, index, &['|', ')']));
                    match at(chars, *index) {
                        Some('|') => *index += 1,
                        Some(')') => {
                            *index += 1;
                            break;
                        }
                        _ => break,
                    }
                }
                let group = alternatives.join("|");
                match c {
                    '*' => _ = write!(out, "(?:{group})*"),
                    '?' => _ = write!(out, "(?:{group})?"),
                    '+' => _ = write!(out, "(?:{group})+"),
                    '@' => _ = write!(out, "(?:{group})"),
                    _ => {
                        let end = extglob_end(chars, *index, &alternatives);
                        _ = write!(out, "(?!(?:{group}){end})[^/]*");
                    }
                }
            }
            '*' => {
                out.push_str("[^/]*");
                *index += 1;
            }
            '?' => {
                out.push_str("[^/]");
                *index += 1;
            }
            '{' => {
                let save = *index;
                *index += 1;
                let mut alternatives = Vec::new();
                let mut closed = false;
                loop {
                    alternatives.push(translate(chars, index, &[',', '}']));
                    match at(chars, *index) {
                        Some(',') => *index += 1,
                        Some('}') => {
                            *index += 1;
                            closed = true;
                            break;
                        }
                        _ => break,
                    }
                }
                if closed {
                    _ = write!(out, "(?:{})", alternatives.join("|"));
                } else {
                    *index = save + 1;
                    out.push_str("\\{");
                }
            }
            '[' => {
                let mut end = *index + 1;
                if matches!(at(chars, end), Some('!' | '^')) {
                    end += 1;
                }
                if at(chars, end) == Some(']') {
                    end += 1;
                }
                while at(chars, end).is_some_and(|ch| ch != ']') {
                    end += 1;
                }
                if at(chars, end) == Some(']') {
                    out.push('[');
                    let mut inner = *index + 1;
                    if matches!(at(chars, inner), Some('!' | '^')) {
                        out.push('^');
                        inner += 1;
                    }
                    while inner < end {
                        if let Some(ch) = at(chars, inner) {
                            if matches!(ch, '[' | '\\' | '&' | '~') {
                                out.push('\\');
                            }
                            out.push(ch);
                        }
                        inner += 1;
                    }
                    out.push(']');
                    *index = end + 1;
                } else {
                    out.push_str("\\[");
                    *index += 1;
                }
            }
            _ => {
                out.push_str(&escape(&c.to_string()));
                *index += 1;
            }
        }
    }
    out
}

pub(crate) fn absolute(base: &Path, target: &str) -> String {
    let mut out = PathBuf::new();
    for part in base.join(target).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => _ = out.pop(),
            other => out.push(other),
        }
    }
    out.to_string_lossy().into_owned()
}

fn extglob_end(chars: &[char], index: usize, alternatives: &[String]) -> String {
    let rest = chars.get(index..).unwrap_or_default();
    let extension = rest.first() == Some(&'.')
        && rest.len() > 1
        && !rest.iter().skip(1).any(|c| matches!(c, '\\' | '/' | '.'));
    if extension && alternatives.iter().any(|a| a.contains('*')) {
        format!("{}$", translate(rest, &mut 0, &[]))
    } else if rest.iter().all(|c| *c == ')') {
        "$".to_owned()
    } else {
        String::new()
    }
}

pub(crate) fn base_dir(pattern: &str) -> &str {
    let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
    let mut end = 0;
    for (offset, segment) in pattern.split('/').scan(0, |pos, seg| {
        let start = *pos;
        *pos += seg.len() + 1;
        Some((start, seg))
    }) {
        if segment.contains(['*', '?', '{', '[', '(', '!', '+', '@']) {
            break;
        }
        end = offset + segment.len();
    }
    pattern.get(..end).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(pattern: &str, path: &str) -> bool {
        compile(pattern).is_some_and(|r| r.is_match(path))
    }

    #[test]
    fn picomatch_shapes() {
        assert!(is("**/*.ts", "a.ts"), "root");
        assert!(is("**/*.ts", "a/b/c.ts"), "deep");
        assert!(!is("*.ts", "a/b.ts"), "star stays in segment");
        assert!(is("{,src/}index.ts", "index.ts"), "empty brace");
        assert!(is("{,src/}index.ts", "src/index.ts"), "brace");
        assert!(is("**/*.?(c|m)[jt]s?(x)", "x/y.test.mjs"), "extglob");
        assert!(is("**/*.?(c|m)[jt]s?(x)", "y.tsx"), "extglob optional");
        assert!(
            is("app/{,[(]*[)]/}robots.ts", "app/(site)/robots.ts"),
            "class parens"
        );
        assert!(
            is("**/*.@(mdx|stories.@(mdx|js|tsx))", "a/b.stories.tsx"),
            "nested extglob"
        );
        assert!(is("src/**", "src/a/b.ts"), "trailing globstar");
        assert!(is("{{a,b/},c}x", "b/x"), "nested braces");
        assert!(!is("app/**/page.ts", "apps/page.ts"), "segment boundary");
    }

    #[test]
    fn negated_extglobs_leave_their_names_out() {
        assert!(is("!(a.css)", "b.css"), "another name");
        assert!(!is("!(a.css)", "a.css"), "the name");
        assert!(is("!(*.min).css", "a.css"), "another extension");
        assert!(!is("!(*.min).css", "a.min.css"), "the extension");
        assert!(is("!(docs)/*.css", "src/a.css"), "another folder");
        assert!(!is("!(docs)/*.css", "docs/a.css"), "the folder");
        assert!(is("*.!(css|less)", "a.scss"), "another ending");
        assert!(!is("*.!(css|less)", "a.less"), "an ending");
    }

    #[test]
    fn base_dirs() {
        assert_eq!(base_dir("src/**/*.ts"), "src", "glob tail");
        assert_eq!(base_dir("a/b/c.ts"), "a/b/c.ts", "plain path");
        assert_eq!(base_dir("**/x"), "", "no base");
    }
}
