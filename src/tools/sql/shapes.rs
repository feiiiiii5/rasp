use std::sync::{Arc, PoisonError, RwLock};

use anyhow::Result;
use hashbrown::HashMap;
use twox_hash::XxHash3_128;

use super::lexer::{Kind, Lexer, Syntax, Token};
use super::rules::SeenCases;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Literal {
    Text,
    Whole,
    Decimal,
    InRow,
}

const NULL: &str = "NULL";
const LOWER_NULL: &str = "null";

fn literal(token: &Token<'_>, is_text: IsText<'_>) -> Option<Literal> {
    let bytes = token.text.as_bytes();
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match token.kind {
        Kind::Quoted => (bytes.len() > 1
            && bytes.first() == Some(&b'\'')
            && bytes.last() == Some(&b'\'')
            && !bytes.iter().any(u8::is_ascii_control)
            && is_text(token.text))
        .then_some(Literal::Text),
        Kind::Word if digits(token.text) => Some(Literal::Whole),
        Kind::Word => {
            let (whole, part) = token.text.split_once('.')?;
            (digits(whole) && digits(part)).then_some(Literal::Decimal)
        }
        _ => None,
    }
}

type IsText<'a> = &'a dyn Fn(&str) -> bool;

pub(super) fn starts_an_insert(token: &Token<'_>) -> bool {
    starts_with(token, &["insert", "replace"])
}

fn starts_with(token: &Token<'_>, words: &[&str]) -> bool {
    words
        .iter()
        .any(|word| token.text.eq_ignore_ascii_case(word))
}

fn literals_compared<'a>(
    text: &'a str,
    syntax: Syntax,
    is_text: IsText<'_>,
) -> Vec<(Literal, Token<'a>)> {
    let mut tokens = Lexer::new(text, syntax).skip_while(|token| token.kind == Kind::Comment);
    let mut found = Vec::new();
    if !tokens
        .next()
        .is_some_and(|token| starts_with(&token, &["select", "update", "delete"]))
    {
        return found;
    }
    let (mut depth, mut before) = (0_usize, "");
    for token in tokens {
        let after = std::mem::replace(&mut before, token.text);
        if token.kind == Kind::Symbol {
            match token.text {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
        } else if depth == 0
            && ["=", "<", ">", "<=", ">=", "<>", "!="].contains(&after)
            && let Some(kind) = literal(&token, is_text)
        {
            found.push((kind, token));
        }
    }
    found
}

fn literals_of_rows<'a>(
    text: &'a str,
    syntax: Syntax,
    is_text: IsText<'_>,
) -> Option<Vec<(Literal, Token<'a>)>> {
    let mut tokens = Lexer::new(text, syntax).skip_while(|token| token.kind == Kind::Comment);
    if !starts_an_insert(&tokens.next()?) {
        return None;
    }
    let mut found = Vec::new();
    let mut null = None;
    let (mut depth, mut in_rows, mut before) = (0_usize, false, "");
    for token in tokens {
        let kind = literal(&token, is_text);
        if token.kind == Kind::Symbol {
            match token.text {
                "(" => depth += 1,
                ")" => depth = depth.checked_sub(1)?,
                "," | ";" | "-" | "+" => {}
                _ if in_rows => return None,
                _ => {}
            }
            if in_rows && depth > 1 {
                return None;
            }
        } else if !in_rows {
            in_rows =
                depth == 0 && token.kind == Kind::Word && token.text.eq_ignore_ascii_case("values");
        } else if token.kind != Kind::Comment {
            let is_null = token.kind == Kind::Word && [NULL, LOWER_NULL].contains(&token.text);
            if is_null && *null.get_or_insert(token.text) != token.text {
                return None;
            }
            let kind = match before {
                "(" | "," if is_null || kind.is_some() => Literal::InRow,
                "-" | "+" => kind?,
                _ => return None,
            };
            found.push((kind, token));
        }
        before = token.text;
    }
    in_rows.then_some(found)
}

fn read<'a>(
    text: &'a str,
    syntax: Syntax,
    is_text: IsText<'_>,
) -> (Vec<(Literal, Token<'a>)>, bool) {
    literals_of_rows(text, syntax, is_text).map_or_else(
        || (literals_compared(text, syntax, is_text), false),
        |found| (found, true),
    )
}

struct Value<'a> {
    kind: Literal,
    text: &'a str,
    letters: u32,
}

struct Statement<'a> {
    text: &'a str,
    values: Vec<Value<'a>>,
    of_rows: bool,
    key: u128,
}

impl<'a> Statement<'a> {
    fn new(text: &'a str, syntax: Syntax, is_text: IsText<'_>) -> Self {
        let mut hasher = XxHash3_128::new();
        let mut values = Vec::new();
        let mut at = 0;
        let (literals, of_rows) = read(text, syntax, is_text);
        for (kind, token) in literals {
            hasher.write(text.as_bytes().get(at..token.start).unwrap_or_default());
            hasher.write(&[0, kind as u8]);
            at = token.start + token.text.len();
            values.push(Value {
                kind,
                text: token.text,
                letters: count(token.text),
            });
        }
        hasher.write(text.as_bytes().get(at..).unwrap_or_default());
        let null = values
            .iter()
            .find(|value| [NULL, LOWER_NULL].contains(&value.text));
        hasher.write(null.map_or("", |null| null.text).as_bytes());
        Self {
            text,
            values,
            of_rows,
            key: hasher.finish_128(),
        }
    }

    fn fill(&self, template: &Template) -> String {
        let mut text = String::with_capacity(self.text.len());
        for (index, part) in template.parts.iter().enumerate() {
            text.push_str(part);
            text.push_str(self.values.get(index).map_or("", |value| value.text));
        }
        text
    }
}

fn count(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

fn size(text: &str) -> u32 {
    u32::try_from(text.len()).unwrap_or(u32::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Text {
        letters: u32,
        bytes: u32,
        solid: bool,
    },
    Value(usize),
    End,
}

#[derive(Debug, PartialEq, Eq)]
struct Template {
    parts: Vec<Box<str>>,
    items: Vec<Item>,
}

impl Template {
    fn new(
        text: &str,
        statement: &Statement<'_>,
        syntax: Syntax,
        is_text: IsText<'_>,
    ) -> Option<Self> {
        let mut made = Self {
            parts: Vec::with_capacity(statement.values.len() + 1),
            items: Vec::new(),
        };
        let mut expected = statement.values.iter();
        let mut at = 0;
        let (literals, of_rows) = read(text, syntax, is_text);
        if of_rows != statement.of_rows {
            return None;
        }
        for (kind, token) in literals {
            let value = expected.next()?;
            if (value.kind, value.text) != (kind, token.text) {
                return None;
            }
            made.push(text.get(at..token.start)?);
            made.items.push(Item::Value(made.parts.len() - 1));
            at = token.start + token.text.len();
        }
        made.push(text.get(at..)?);
        made.items.push(Item::End);
        expected.next().is_none().then_some(made)
    }

    fn bytes(&self) -> usize {
        let text: usize = self.parts.iter().map(|part| part.len()).sum();
        text + self.items.len() * size_of::<Item>()
    }

    fn push(&mut self, part: &str) {
        for (index, line) in part.split('\n').enumerate() {
            if index > 0 {
                self.items.push(Item::End);
            }
            let mut rest = line;
            while let Some(first) = rest.chars().next() {
                let solid = !first.is_whitespace();
                let end = if first.is_ascii() || !solid {
                    rest.find(|letter: char| {
                        letter.is_whitespace() == solid || (solid && !letter.is_ascii())
                    })
                    .unwrap_or(rest.len())
                } else {
                    first.len_utf8()
                };
                let (piece, others) = rest.split_at(end);
                self.items.push(Item::Text {
                    letters: count(piece),
                    bytes: size(piece),
                    solid,
                });
                rest = others;
            }
        }
        self.parts.push(part.into());
    }

    fn decisions(&self, statement: &Statement<'_>, limit: u32, found: &mut Vec<u32>) {
        found.clear();
        let mut start = 0;
        for (end, item) in self.items.iter().enumerate() {
            if *item == Item::End {
                let line = self.items.get(start..end).unwrap_or_default();
                decide(line, statement, limit, found);
                start = end + 1;
            }
        }
    }
}

fn decide(line: &[Item], statement: &Statement<'_>, limit: u32, found: &mut Vec<u32>) {
    let line = match line.split_last() {
        Some((Item::Text { solid: false, .. }, line)) => line,
        _ => line,
    };
    let measure = |item: &Item| match item {
        Item::Text {
            letters,
            bytes,
            solid,
        } => (*letters, *bytes, if *solid { *letters } else { 0 }),
        Item::Value(index) => statement
            .values
            .get(*index)
            .map_or((0, 0, 1), |value| (value.letters, size(value.text), 1)),
        Item::End => (0, 0, 0),
    };
    let width: u32 = line.iter().map(|item| measure(item).0).sum();
    if limit == 0 || width <= limit {
        found.push(u32::MAX);
        return;
    }
    let (mut letters, mut bytes) = (0, 0);
    let mut starts = [0; 2];
    for item in line {
        let (more_letters, more_bytes, solid) = measure(item);
        for (starts, at) in starts.iter_mut().zip([letters, bytes]) {
            *starts += solid.min(limit.saturating_sub(at));
        }
        letters += more_letters;
        bytes += more_bytes;
    }
    found.extend(starts);
}

#[derive(Clone)]
enum Next {
    Step(usize),
    Done(Arc<Template>, SeenCases),
}

struct Step {
    template: Template,
    next: HashMap<Box<[u32]>, Next>,
}

#[derive(Default)]
struct Shape {
    steps: Vec<Step>,
    useless: bool,
}

const SHARDS: usize = 64;
const MOST_STEPS: usize = 256;
const MOST_BYTES: usize = 1 << 20;

#[derive(Default)]
struct Shard {
    shapes: HashMap<u128, Shape>,
    bytes: usize,
}

pub(super) type Formatted = Option<(String, SeenCases)>;

pub(super) struct Shapes {
    shards: Vec<RwLock<Shard>>,
    limit: u32,
}

impl Shapes {
    pub(super) fn new(limit: u32) -> Self {
        Self {
            shards: (0..SHARDS).map(|_| RwLock::default()).collect(),
            limit,
        }
    }

    pub(super) const fn limit(&self) -> u32 {
        self.limit
    }

    fn shard(&self, key: u128) -> Option<&RwLock<Shard>> {
        self.shards
            .get(usize::try_from(key % SHARDS as u128).unwrap_or(0))
    }

    fn known(&self, statement: &Statement<'_>) -> (Formatted, bool) {
        self.shard(statement.key).map_or((None, true), |shard| {
            shard
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .shapes
                .get(&statement.key)
                .map_or((None, false), |shape| shape.known(statement, self.limit))
        })
    }

    pub(super) fn format(
        &self,
        text: &str,
        syntax: Syntax,
        is_text: IsText<'_>,
        run: impl FnOnce(&str) -> Result<Formatted>,
    ) -> Result<Formatted> {
        let statement = Statement::new(text, syntax, is_text);
        let (found, useless) = self.known(&statement);
        if found.is_some() {
            return Ok(found);
        }
        let Some((output, mut seen)) = run(text)? else {
            return Ok(None);
        };
        let passes = std::mem::take(&mut seen.passes);
        if !useless && let Some(shard) = self.shard(statement.key) {
            let made = passes
                .iter()
                .chain([&output])
                .map(|text| Template::new(text, &statement, syntax, is_text))
                .collect::<Option<Vec<_>>>();
            let mut shard = shard.write().unwrap_or_else(PoisonError::into_inner);
            if shard.bytes >= MOST_BYTES {
                *shard = Shard::default();
            }
            shard.bytes += made.iter().flatten().map(Template::bytes).sum::<usize>();
            let shape = shard.shapes.entry(statement.key).or_default();
            let learnt = made.is_some_and(|made| shape.learn(made, &seen, &statement, self.limit));
            if !learnt {
                shape.steps.clear();
                shape.useless = true;
            }
            drop(shard);
        }
        Ok(Some((output, seen)))
    }
}

impl Shape {
    fn known(&self, statement: &Statement<'_>, limit: u32) -> (Formatted, bool) {
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(step) = self.steps.get(at) {
            step.template.decisions(statement, limit, &mut found);
            match step.next.get(found.as_slice()) {
                Some(Next::Step(next)) => at = *next,
                Some(Next::Done(template, seen)) => {
                    return (Some((statement.fill(template), seen.clone())), false);
                }
                None => break,
            }
        }
        (None, self.useless)
    }

    fn learn(
        &mut self,
        mut passes: Vec<Template>,
        seen: &SeenCases,
        statement: &Statement<'_>,
        limit: u32,
    ) -> bool {
        let Some(output) = passes.pop() else {
            return false;
        };
        passes.dedup();
        let mut found = Vec::new();
        let mut from: Option<(usize, Box<[u32]>)> = None;
        for template in passes {
            template.decisions(statement, limit, &mut found);
            let known = match &from {
                None if self.steps.is_empty() => None,
                None => Some(0),
                Some((step, decisions)) => match self
                    .steps
                    .get(*step)
                    .and_then(|step| step.next.get(decisions))
                {
                    Some(Next::Step(next)) => Some(*next),
                    Some(Next::Done(..)) => return false,
                    None => None,
                },
            };
            let is_same = |step: &Step| step.template == template;
            let at = match known.or_else(|| self.steps.iter().position(is_same)) {
                Some(at) if self.steps.get(at).is_some_and(is_same) => at,
                Some(_) => return false,
                None => {
                    if self.steps.len() >= MOST_STEPS {
                        return false;
                    }
                    self.steps.push(Step {
                        template,
                        next: HashMap::new(),
                    });
                    self.steps.len() - 1
                }
            };
            if let Some((step, decisions)) = from.take()
                && let Some(step) = self.steps.get_mut(step)
            {
                drop(step.next.insert(decisions, Next::Step(at)));
            }
            from = Some((at, found.as_slice().into()));
        }
        let Some((step, decisions)) = from else {
            return false;
        };
        let Some(step) = self.steps.get_mut(step) else {
            return false;
        };
        match step.next.get(&decisions) {
            Some(Next::Done(template, _)) => **template == output,
            Some(Next::Step(_)) => false,
            None => {
                let done = Next::Done(Arc::new(output), seen.clone());
                drop(step.next.insert(decisions, done));
                true
            }
        }
    }
}
