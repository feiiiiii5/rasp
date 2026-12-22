use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use regex::Regex;

const MAX_STEPS: usize = 64;

pub(crate) struct LeftOut {
    pub(crate) line: usize,
    pub(crate) message: String,
}

pub(crate) struct Adapted {
    pub(crate) config: PathBuf,
    pub(crate) left_out: Vec<LeftOut>,
    _dir: tempfile::TempDir,
}

pub(crate) fn adapt(
    config: &Path,
    folder: &Path,
    mut load: impl FnMut(&Path) -> Result<Option<String>>,
) -> Result<Option<Adapted>> {
    let Some(mut error) = load(config)? else {
        return Ok(None);
    };
    let dir = tempfile::tempdir()?;
    let adapted = dir.path().join("checkstyle.xml");
    let mut text = std::fs::read_to_string(config)?;
    let mut left_out = Vec::new();
    for _ in 0..MAX_STEPS {
        let Some((next, note)) = step(&text, &error, folder) else {
            return Ok(None);
        };
        text = next;
        left_out.extend(note);
        std::fs::write(&adapted, &text)?;
        match load(&adapted)? {
            Some(next) => error = next,
            None => {
                return Ok(Some(Adapted {
                    config: adapted,
                    left_out,
                    _dir: dir,
                }));
            }
        }
    }
    Ok(None)
}

#[derive(Debug, Clone)]
struct Element {
    module: bool,
    name: String,
    value: String,
    default: String,
    parent: Option<usize>,
    start: usize,
    close: usize,
    end: usize,
}

impl Element {
    fn names(&self, file: &str) -> bool {
        [&self.value, &self.default].into_iter().any(|value| {
            value.rsplit_once('}').map_or(value == file, |(_, tail)| {
                !tail.is_empty() && file.ends_with(tail)
            })
        })
    }
}

fn elements(text: &str) -> Option<Vec<Element>> {
    let mut reader = Reader::from_str(text);
    let mut found: Vec<Element> = Vec::new();
    let mut open: Vec<Option<usize>> = Vec::new();
    loop {
        let start = usize::try_from(reader.buffer_position()).ok()?;
        let event = reader.read_event().ok()?;
        let end = usize::try_from(reader.buffer_position()).ok()?;
        match event {
            Event::Eof => return Some(found),
            Event::Start(tag) => {
                open.push(Some(found.len()));
                found.push(element(&tag, &open, start, end));
            }
            Event::Empty(tag) => {
                open.push(None);
                found.push(element(&tag, &open, start, end));
                _ = open.pop();
            }
            Event::End(_) => {
                let closed = open.pop()?.and_then(|index| found.get_mut(index))?;
                closed.close = start;
                closed.end = end;
            }
            _ => {}
        }
    }
}

fn element(tag: &BytesStart<'_>, open: &[Option<usize>], start: usize, end: usize) -> Element {
    let attribute = |name: &str| {
        tag.try_get_attribute(name)
            .ok()
            .flatten()
            .map_or_default(|found| found.value.trim().to_owned())
    };
    let parents = open.len().saturating_sub(1);
    Element {
        module: tag.name().as_ref() == "module",
        name: attribute("name"),
        value: attribute("value"),
        default: attribute("default"),
        parent: open.iter().take(parents).next_back().copied().flatten(),
        start,
        close: end,
        end,
    }
}

struct Errors {
    module: Regex,
    unknown_module: Regex,
    unknown_property: Regex,
    unknown_token: Regex,
    wrong_parent: Regex,
    unset: Regex,
    missing_file: Regex,
}

static ERRORS: LazyLock<Errors> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants exercised by the tests"
    )]
    let pattern = |pattern: &str| Regex::new(pattern).expect("valid checkstyle error pattern");
    Errors {
        module: pattern(r"cannot initialize module (\S+)"),
        unknown_module: pattern("Unable to instantiate '([^']+)' class"),
        unknown_property: pattern("Property '([^']+)' does not exist"),
        unknown_token: pattern(
            r#"Token "([^"]+)" was not found in Acceptable tokens list in check (\S+)"#,
        ),
        wrong_parent: pattern(r"(\S+) is not allowed as a parent of (\S+)"),
        unset: pattern(r"Property \$\{([^}]+)\} has not been set"),
        missing_file: pattern(r"(?m)Unable to find: (.+?)\s*$"),
    }
});

fn simple(name: &str) -> &str {
    let name = name.rsplit('.').next().unwrap_or(name);
    name.strip_suffix("Check").unwrap_or(name)
}

fn step(text: &str, error: &str, folder: &Path) -> Option<(String, Option<LeftOut>)> {
    let all = elements(text)?;
    let first = |regex: &Regex, group: usize| {
        regex
            .captures(error)
            .and_then(|caps| caps.get(group))
            .map(|found| found.as_str())
    };
    let named = |name: &str| {
        all.iter()
            .find(|item| item.module && item.name == name)
            .or_else(|| {
                all.iter()
                    .find(|item| item.module && simple(&item.name) == simple(name))
            })
    };
    let failing = ERRORS
        .module
        .captures_iter(error)
        .filter_map(|caps| caps.get(1))
        .last()
        .map(|found| found.as_str());
    if let Some(name) = first(&ERRORS.unknown_module, 1) {
        let reason = format!("Checkstyle 14.5.0 has no module `{name}`");
        return leave_out(text, named(name)?, &reason);
    }
    if let Some(name) = first(&ERRORS.unknown_property, 1) {
        let owner = simple(failing?);
        let property = all.iter().find(|item| {
            !item.module
                && item.name == name
                && parent(&all, item).is_some_and(|parent| simple(&parent.name) == owner)
        })?;
        let reason = format!("`{owner}` has no property `{name}` in Checkstyle 14.5.0");
        return leave_out(text, property, &reason);
    }
    if let Some(token) = first(&ERRORS.unknown_token, 1) {
        let owner = simple(first(&ERRORS.unknown_token, 2)?);
        let tokens = all.iter().find(|item| {
            !item.module
                && item.value.split(',').any(|name| name.trim() == token)
                && parent(&all, item).is_some_and(|parent| simple(&parent.name) == owner)
        })?;
        return without_token(text, parent(&all, tokens)?, tokens, token);
    }
    if let Some(name) = first(&ERRORS.wrong_parent, 2) {
        let module = named(name)?;
        let wrong = simple(first(&ERRORS.wrong_parent, 1)?);
        let right = if wrong == "TreeWalker" {
            "Checker"
        } else {
            "TreeWalker"
        };
        let Some(right) = named(right).filter(|right| right.end > right.close) else {
            let reason = format!("Checkstyle 14.5.0 does not allow it in `{wrong}`");
            return leave_out(text, module, &reason);
        };
        return Some((moved(text, module, right)?, None));
    }
    if let Some(name) = first(&ERRORS.unset, 1) {
        let placeholder = format!("${{{name}}}");
        let user = all.iter().find(|item| item.value.contains(&placeholder))?;
        let owner = parent(&all, user)?;
        if owner.parent.is_none() || simple(&owner.name) == "TreeWalker" {
            return Some((blanked(text, user.start, user.end)?, None));
        }
        return leave_out(text, owner, &format!("`{placeholder}` is not set"));
    }
    if let Some(name) = first(&ERRORS.missing_file, 1) {
        let user = all.iter().find(|item| item.names(name))?;
        let beside = folder.join(name);
        if Path::new(name).is_relative() && beside.is_file() {
            let tag = text.get(user.start..user.end)?;
            let path = beside.to_string_lossy();
            let tag = tag.replacen(name, &quick_xml::escape::escape(path.as_ref()), 1);
            let (head, tail) = (text.get(..user.start)?, text.get(user.end..)?);
            return Some((format!("{head}{tag}{tail}"), None));
        }
        return leave_out(
            text,
            parent(&all, user)?,
            &format!("`{name}` was not found"),
        );
    }
    let failing = named(failing?)?;
    if failing.parent.is_none() || simple(&failing.name) == "TreeWalker" {
        return None;
    }
    let reason = error
        .lines()
        .rfind(|line| line.starts_with("Caused by: "))
        .and_then(|line| line.split_once("Exception: "))
        .map_or("Checkstyle 14.5.0 cannot set it up", |(_, reason)| {
            reason.trim()
        });
    leave_out(text, failing, reason)
}

fn parent<'a>(all: &'a [Element], item: &Element) -> Option<&'a Element> {
    all.get(item.parent?)
}

fn blanked(text: &str, start: usize, end: usize) -> Option<String> {
    let lines = text.get(start..end)?.matches('\n').count();
    Some(format!(
        "{}{}{}",
        text.get(..start)?,
        "\n".repeat(lines),
        text.get(end..)?
    ))
}

fn leave_out(text: &str, item: &Element, reason: &str) -> Option<(String, Option<LeftOut>)> {
    let what = if item.module {
        format!("the rule `{}`", simple(&item.name))
    } else {
        format!("the property `{}`", item.name)
    };
    let note = LeftOut {
        line: line_of(text, item.start)?,
        message: format!("rasp left out {what}: {reason}"),
    };
    Some((blanked(text, item.start, item.end)?, Some(note)))
}

fn without_token(
    text: &str,
    owner: &Element,
    tokens: &Element,
    token: &str,
) -> Option<(String, Option<LeftOut>)> {
    let owner_name = simple(&owner.name);
    let kept: Vec<&str> = tokens
        .value
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != token)
        .collect();
    if kept.is_empty() {
        let reason = format!("it only names `{token}`, which Checkstyle 14.5.0 does not accept");
        return leave_out(text, owner, &reason);
    }
    let blank = blanked(text, tokens.start, tokens.end)?;
    let tag = format!(
        "<property name=\"{}\" value=\"{}\"/>",
        tokens.name,
        kept.join(",")
    );
    let (head, tail) = blank.split_at_checked(tokens.start)?;
    let note = LeftOut {
        line: line_of(text, tokens.start)?,
        message: format!(
            "rasp left out the token `{token}`: `{owner_name}` does not accept it in Checkstyle 14.5.0"
        ),
    };
    Some((format!("{head}{tag}{tail}"), Some(note)))
}

fn line_of(text: &str, at: usize) -> Option<usize> {
    Some(text.get(..at)?.matches('\n').count() + 1)
}

fn moved(text: &str, module: &Element, right: &Element) -> Option<String> {
    let own = text.get(module.start..module.end)?.replace('\n', " ");
    if right.close >= module.end {
        let (head, tail) = (text.get(..right.close)?, text.get(right.close..)?);
        return blanked(&format!("{head}{own}{tail}"), module.start, module.end);
    }
    let rest = blanked(text, module.start, module.end)?;
    let (head, tail) = (rest.get(..right.close)?, rest.get(right.close..)?);
    Some(format!("{head}{own}{tail}"))
}
