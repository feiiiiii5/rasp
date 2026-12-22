use std::fmt;

use super::doc::chars::{is_digit, is_letter};

const MAX_SIZE: usize = 1000;
const MAX_PLUS_BUILD_OPERATORS: usize = 100;
const UNEXPECTED_END: &str = "unexpected end of expression";
const MISSING_PAREN: &str = "missing close paren";
const TOO_COMPLEX: &str = "expression too complex for // +build lines";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Expr {
    Tag(String),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

impl Expr {
    fn tag(name: &str) -> Self {
        Self::Tag(name.to_owned())
    }

    fn not(operand: Self) -> Self {
        Self::Not(Box::new(operand))
    }

    pub(crate) fn tags(&self) -> Vec<&str> {
        let mut tags = Vec::new();
        let mut pending = vec![self];
        while let Some(expr) = pending.pop() {
            match expr {
                Self::Tag(name) => tags.push(&**name),
                Self::Not(operand) => pending.push(operand),
                Self::And(left, right) | Self::Or(left, right) => {
                    pending.extend([&**right, &**left])
                }
            }
        }
        tags
    }

    pub(crate) fn matches(&self, has_tag: &impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Tag(name) => has_tag(name),
            Self::Not(operand) => !operand.matches(has_tag),
            Self::And(left, right) => left.matches(has_tag) && right.matches(has_tag),
            Self::Or(left, right) => left.matches(has_tag) || right.matches(has_tag),
        }
    }

    pub(crate) fn and(left: Self, right: Self) -> Self {
        Self::And(Box::new(left), Box::new(right))
    }

    fn or(left: Self, right: Self) -> Self {
        Self::Or(Box::new(left), Box::new(right))
    }

    fn detach_operands(&mut self, pending: &mut Vec<Self>) {
        let mut detach = |operand: &mut Box<Self>| {
            if !matches!(**operand, Self::Tag(_)) {
                pending.push(std::mem::replace(operand, Self::Tag(String::new())));
            }
        };
        match self {
            Self::Tag(_) => {}
            Self::Not(operand) => detach(operand),
            Self::And(left, right) | Self::Or(left, right) => {
                detach(left);
                detach(right);
            }
        }
    }
}

impl Drop for Expr {
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.detach_operands(&mut pending);
        while let Some(mut expr) = pending.pop() {
            expr.detach_operands(&mut pending);
        }
    }
}

enum Piece<'a> {
    Text(&'static str),
    Operand(&'a Expr),
}

fn push_operand<'a>(pieces: &mut Vec<Piece<'a>>, operand: &'a Expr, parenthesized: bool) {
    if parenthesized {
        pieces.push(Piece::Text(")"));
    }
    pieces.push(Piece::Operand(operand));
    if parenthesized {
        pieces.push(Piece::Text("("));
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut pieces = vec![Piece::Operand(self)];
        while let Some(piece) = pieces.pop() {
            match piece {
                Piece::Text(text) => formatter.write_str(text)?,
                Piece::Operand(Self::Tag(name)) => formatter.write_str(name)?,
                Piece::Operand(Self::Not(operand)) => {
                    let compound = matches!(**operand, Self::And(..) | Self::Or(..));
                    push_operand(&mut pieces, operand, compound);
                    pieces.push(Piece::Text("!"));
                }
                Piece::Operand(Self::And(left, right)) => {
                    push_operand(&mut pieces, right, matches!(**right, Self::Or(..)));
                    pieces.push(Piece::Text(" && "));
                    push_operand(&mut pieces, left, matches!(**left, Self::Or(..)));
                }
                Piece::Operand(Self::Or(left, right)) => {
                    push_operand(&mut pieces, right, matches!(**right, Self::And(..)));
                    pieces.push(Piece::Text(" || "));
                    push_operand(&mut pieces, left, matches!(**left, Self::And(..)));
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn is_go_build(line: &str) -> bool {
    split_go_build(line).is_some()
}

pub(crate) fn is_plus_build(line: &str) -> bool {
    split_plus_build(line).is_some()
}

pub(crate) fn parse(line: &str) -> Result<Expr, String> {
    if let Some(text) = split_go_build(line) {
        return Parser::new(text).parse();
    }
    split_plus_build(line).map_or_else(
        || Err("not a build constraint".to_owned()),
        parse_plus_build,
    )
}

fn single_line(line: &str) -> Option<&str> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    (!line.contains('\n')).then_some(line)
}

fn split_go_build(line: &str) -> Option<&str> {
    let line = single_line(line)?;
    line.strip_prefix("//go:build")?;
    separated_expression(line.trim().strip_prefix("//go:build")?)
}

fn split_plus_build(line: &str) -> Option<&str> {
    let line = single_line(line)?.strip_prefix("//")?.trim();
    separated_expression(line.strip_prefix("+build")?)
}

fn separated_expression(rest: &str) -> Option<&str> {
    let trimmed = rest.trim();
    (rest.is_empty() || trimmed.len() != rest.len()).then_some(trimmed)
}

fn is_tag_char(c: char) -> bool {
    is_letter(c) || is_digit(c) || c == '_' || c == '.'
}

struct Parser<'a> {
    text: &'a str,
    next: usize,
    token: &'a str,
    is_tag: bool,
    size: usize,
}

impl<'a> Parser<'a> {
    const fn new(text: &'a str) -> Self {
        Self {
            text,
            next: 0,
            token: "",
            is_tag: false,
            size: 0,
        }
    }

    fn parse(mut self) -> Result<Expr, String> {
        let expr = self.or()?;
        if self.token.is_empty() {
            Ok(expr)
        } else {
            Err(self.unexpected_token())
        }
    }

    fn unexpected_token(&self) -> String {
        format!("unexpected token {}", self.token)
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut expr = self.and()?;
        while self.token == "||" {
            expr = Expr::or(expr, self.and()?);
        }
        Ok(expr)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut expr = self.not()?;
        while self.token == "&&" {
            expr = Expr::and(expr, self.not()?);
        }
        Ok(expr)
    }

    fn not(&mut self) -> Result<Expr, String> {
        self.size += 1;
        if self.size > MAX_SIZE {
            return Err("build expression too large".to_owned());
        }
        self.lex()?;
        if self.token != "!" {
            return self.atom();
        }
        self.lex()?;
        if self.token == "!" {
            return Err("double negation not allowed".to_owned());
        }
        self.atom().map(Expr::not)
    }

    fn atom(&mut self) -> Result<Expr, String> {
        if self.token == "(" {
            return self.parenthesized().map_err(|message| {
                if message == UNEXPECTED_END {
                    MISSING_PAREN.to_owned()
                } else {
                    message
                }
            });
        }
        if !self.is_tag {
            let at_end = self.token.is_empty();
            return Err(if at_end {
                UNEXPECTED_END.to_owned()
            } else {
                self.unexpected_token()
            });
        }
        let expr = Expr::tag(self.token);
        self.lex()?;
        Ok(expr)
    }

    fn parenthesized(&mut self) -> Result<Expr, String> {
        let expr = self.or()?;
        if self.token != ")" {
            return Err(MISSING_PAREN.to_owned());
        }
        self.lex()?;
        Ok(expr)
    }

    fn lex(&mut self) -> Result<(), String> {
        let rest = self.text[self.next..].trim_start_matches([' ', '\t']);
        let length = match rest.chars().next() {
            None => 0,
            Some('(' | ')' | '!') => 1,
            Some('&') if rest.starts_with("&&") => 2,
            Some('|') if rest.starts_with("||") => 2,
            Some(c) if !is_tag_char(c) => return Err(format!("invalid syntax at {c}")),
            Some(_) => rest.find(|c| !is_tag_char(c)).unwrap_or(rest.len()),
        };
        self.token = &rest[..length];
        self.is_tag = self.token.starts_with(is_tag_char);
        self.next = self.text.len() - rest.len() + length;
        Ok(())
    }
}

fn parse_plus_build(text: &str) -> Result<Expr, String> {
    let mut operators = 0;
    let mut alternatives: Option<Expr> = None;
    for clause in text.split_whitespace() {
        let mut requirements: Option<Expr> = None;
        for literal in clause.split(',').map(parse_plus_build_literal) {
            requirements = Some(match requirements {
                None => literal,
                Some(left) => {
                    count_operator(&mut operators)?;
                    Expr::and(left, literal)
                }
            });
        }
        alternatives = match (alternatives, requirements) {
            (Some(left), Some(right)) => {
                count_operator(&mut operators)?;
                Some(Expr::or(left, right))
            }
            (left, right) => left.or(right),
        };
    }
    Ok(alternatives.unwrap_or_else(|| Expr::tag("ignore")))
}

fn count_operator(operators: &mut usize) -> Result<(), String> {
    *operators += 1;
    if *operators > MAX_PLUS_BUILD_OPERATORS {
        Err(TOO_COMPLEX.to_owned())
    } else {
        Ok(())
    }
}

fn parse_plus_build_literal(literal: &str) -> Expr {
    if literal.starts_with("!!") || literal == "!" {
        return Expr::tag("ignore");
    }
    literal.strip_prefix('!').map_or_else(
        || valid_tag_or_ignore(literal),
        |negated| Expr::not(valid_tag_or_ignore(negated)),
    )
}

fn valid_tag_or_ignore(word: &str) -> Expr {
    let valid = !word.is_empty() && word.chars().all(is_tag_char);
    Expr::tag(if valid { word } else { "ignore" })
}

#[derive(Clone, Copy)]
enum Normal<'a> {
    Literal { name: &'a str, negated: bool },
    And([Signed<'a>; 2]),
    Or([Signed<'a>; 2]),
}

#[derive(Clone, Copy)]
struct Signed<'a> {
    expr: &'a Expr,
    negated: bool,
}

impl<'a> Signed<'a> {
    fn normalize(self) -> Normal<'a> {
        let Self {
            mut expr,
            mut negated,
        } = self;
        loop {
            let (left, right) = match expr {
                Expr::Tag(name) => return Normal::Literal { name, negated },
                Expr::Not(operand) => {
                    expr = operand;
                    negated = !negated;
                    continue;
                }
                Expr::And(left, right) | Expr::Or(left, right) => (left, right),
            };
            let operands = [
                Self {
                    expr: left,
                    negated,
                },
                Self {
                    expr: right,
                    negated,
                },
            ];
            return if matches!(expr, Expr::And(..)) == negated {
                Normal::Or(operands)
            } else {
                Normal::And(operands)
            };
        }
    }

    fn split(self, operands: fn(Normal<'a>) -> Option<[Self; 2]>) -> Vec<Self> {
        let mut parts = Vec::new();
        let mut pending = vec![self];
        while let Some(part) = pending.pop() {
            if let Some([left, right]) = operands(part.normalize()) {
                pending.push(right);
                pending.push(left);
            } else {
                parts.push(part);
            }
        }
        parts
    }

    fn split_and(self) -> Vec<Self> {
        self.split(|normal| {
            if let Normal::And(operands) = normal {
                Some(operands)
            } else {
                None
            }
        })
    }

    fn split_or(self) -> Vec<Self> {
        self.split(|normal| {
            if let Normal::Or(operands) = normal {
                Some(operands)
            } else {
                None
            }
        })
    }

    fn literal(self) -> Result<String, String> {
        match self.normalize() {
            Normal::Literal {
                name,
                negated: true,
            } => Ok(format!("!{name}")),
            Normal::Literal {
                name,
                negated: false,
            } => Ok(name.to_owned()),
            Normal::And(_) | Normal::Or(_) => Err(TOO_COMPLEX.to_owned()),
        }
    }
}

pub(crate) fn plus_build_lines(expr: &Expr) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for requirement in (Signed {
        expr,
        negated: false,
    })
    .split_and()
    {
        let mut alternatives = Vec::new();
        for alternative in requirement.split_or() {
            let literals: Result<Vec<_>, _> = alternative
                .split_and()
                .into_iter()
                .map(Signed::literal)
                .collect();
            alternatives.push(literals?.join(","));
        }
        lines.push(alternatives);
    }
    if lines.iter().all(|alternatives| alternatives.len() == 1) {
        lines = vec![vec![lines.concat().join(",")]];
    }
    Ok(lines
        .iter()
        .map(|alternatives| format!("// +build {}", alternatives.join(" ")))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::{Expr, is_go_build, is_plus_build, parse, plus_build_lines};

    fn rendered(line: &str) -> Result<String, String> {
        parse(line).map(|expr| expr.to_string())
    }

    #[test]
    fn recognizes_constraint_lines() {
        assert!(is_go_build("//go:build linux\n"));
        assert!(is_go_build("//go:build"));
        assert!(!is_go_build("//go:buildx"));
        assert!(!is_go_build("// go:build linux"));
        assert!(is_plus_build("//+build linux"));
        assert!(!is_plus_build("// +building"));
    }

    #[test]
    fn renders_expressions() {
        assert_eq!(
            rendered("//go:build a&&b||!(c||d)").unwrap(),
            "(a && b) || !(c || d)"
        );
        assert_eq!(rendered("// +build a,!b c").unwrap(), "(a && !b) || c");
        assert_eq!(rendered("// +build").unwrap(), "ignore");
    }

    #[test]
    fn reports_syntax_errors() {
        assert_eq!(
            rendered("//go:build (a").unwrap_err(),
            "missing close paren"
        );
        assert_eq!(
            rendered("//go:build !!a").unwrap_err(),
            "double negation not allowed"
        );
        assert_eq!(
            rendered("//go:build a &").unwrap_err(),
            "invalid syntax at &"
        );
        assert_eq!(
            rendered("//go:build a b").unwrap_err(),
            "unexpected token b"
        );
        assert_eq!(rendered("hello").unwrap_err(), "not a build constraint");
    }

    #[test]
    fn converts_to_plus_build_lines() {
        let lines = |line| plus_build_lines(&parse(line).unwrap());
        assert_eq!(lines("//go:build a && !b").unwrap(), ["// +build a,!b"]);
        assert_eq!(
            lines("//go:build (a || b) && c").unwrap(),
            ["// +build a b", "// +build c"]
        );
        assert_eq!(lines("//go:build !(a && b)").unwrap(), ["// +build !a !b"]);
        assert!(lines("//go:build a || (b && (c || d))").is_err());
    }

    #[test]
    fn deep_expressions_do_not_overflow_the_stack() {
        let mut expr = Expr::tag("a");
        for _ in 0..200_000 {
            expr = Expr::and(expr, Expr::tag("b"));
        }
        assert_eq!(expr.to_string().len(), 1 + 200_000 * 5);
        assert_eq!(plus_build_lines(&expr).unwrap().len(), 1);
        let nested = format!("//go:build {}a{}", "(".repeat(999), ")".repeat(999));
        let parsed = std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(move || rendered(&nested))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(parsed.unwrap(), "a");
    }
}
