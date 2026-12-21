use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use rayon::prelude::*;
use regex::Regex;
use serde::Serialize;

use super::config::I18nConfig;
use super::discover::{self, Bundle, Project, SOURCE_MARKER, TEMPLATE_MARKER};
use super::formats::{self, Catalog, Entry, Kind, Message};
use super::message::{self, Analysis};
use super::plural;
use super::usage;
use crate::diagnostic::{Diagnostic, Severity};
use crate::engine::Outcome;

pub(crate) const RULES: &[(&str, Severity, &str)] = &[
    (
        "missing-key",
        Severity::Error,
        "A key in the source locale is missing from a translation",
    ),
    (
        "missing-file",
        Severity::Error,
        "A namespace file of the source locale has no counterpart in a locale",
    ),
    (
        "extra-key",
        Severity::Warn,
        "A translation has a key the source locale does not define",
    ),
    (
        "empty-value",
        Severity::Error,
        "A translation or source message is empty",
    ),
    (
        "placeholder-mismatch",
        Severity::Error,
        "A translation's placeholders differ from the source message",
    ),
    (
        "plural-forms",
        Severity::Error,
        "A plural message lacks the CLDR plural categories its locale needs",
    ),
    (
        "select-mismatch",
        Severity::Error,
        "A select message's branches differ from the source message",
    ),
    (
        "markup-mismatch",
        Severity::Error,
        "A translation's HTML or rich-text tags differ from the source message",
    ),
    (
        "untranslated",
        Severity::Warn,
        "A translation is identical to the source text",
    ),
    (
        "fuzzy",
        Severity::Warn,
        "A translation is marked fuzzy or needs review",
    ),
    (
        "duplicate-key",
        Severity::Error,
        "A key is defined more than once",
    ),
    (
        "key-naming",
        Severity::Warn,
        "A key breaks the configured naming rules",
    ),
    (
        "invalid-message",
        Severity::Error,
        "A message is not valid ICU MessageFormat",
    ),
    (
        "parse-error",
        Severity::Error,
        "A locale file cannot be parsed",
    ),
    (
        "undefined-key",
        Severity::Error,
        "Code uses a key the source locale does not define",
    ),
    (
        "unused-key",
        Severity::Warn,
        "The source locale defines a key no code uses",
    ),
];

pub(crate) fn rule_summary(id: &str) -> Option<&'static str> {
    let id = id.strip_prefix("i18n/")?;
    RULES
        .iter()
        .find(|(name, _, _)| *name == id)
        .map(|(_, _, summary)| *summary)
}

#[derive(Debug, Clone)]
pub(crate) struct Located {
    pub(crate) entry: Entry,
    pub(crate) rel: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Namespace {
    pub(crate) entries: BTreeMap<String, Located>,
    pub(crate) files: Vec<(String, PathBuf)>,
    pub(crate) nplurals: Option<usize>,
    pub(crate) units: BTreeMap<String, usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct LoadedBundle {
    pub(crate) bundle: Bundle,
    pub(crate) source: String,
    pub(crate) locales: BTreeMap<String, BTreeMap<String, Namespace>>,
}

impl LoadedBundle {
    pub(crate) fn display_locale(locale: &str) -> String {
        match locale {
            SOURCE_MARKER => "default".to_owned(),
            other => other.to_owned(),
        }
    }

    pub(crate) fn targets(&self, config: &I18nConfig) -> Vec<String> {
        self.locales
            .keys()
            .filter(|l| **l != self.source && l.as_str() != TEMPLATE_MARKER)
            .filter(|l| config.locales.is_empty() || config.locales.iter().any(|c| c == *l))
            .cloned()
            .collect()
    }

    pub(crate) fn plural_locale<'a>(locale: &'a str, config: &'a I18nConfig) -> &'a str {
        if locale == SOURCE_MARKER || locale == TEMPLATE_MARKER {
            config.source.as_deref().unwrap_or("en")
        } else {
            locale
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct LocaleStats {
    pub(crate) bundle: String,
    pub(crate) locale: String,
    pub(crate) total: usize,
    pub(crate) translated: usize,
    pub(crate) missing: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) outcome: Outcome,
    pub(crate) stats: Vec<LocaleStats>,
    pub(crate) bundles: Vec<LoadedBundle>,
}

struct Pending {
    rule: &'static str,
    rel: String,
    line: usize,
    key: String,
    columns: Option<(usize, usize)>,
    message: String,
}

enum Resolution<'u> {
    Prefixes(Vec<&'u str>),
    Used(Vec<&'u str>, bool),
    Undefined(&'u usage::Usage),
}

type TargetResult<'t> = (&'t String, Vec<Pending>, (usize, usize, usize));

struct Sink<'a> {
    pending: Vec<Pending>,
    levels: &'a HashMap<&'static str, Severity>,
}

fn locate(line: &str, key: &str, separator: &str) -> Option<(usize, usize)> {
    if key.is_empty() {
        return None;
    }
    let leaf = key.rsplit(separator).next().unwrap_or(key);
    let leaf = leaf.rsplit(':').next().unwrap_or(leaf);
    for needle in [key, leaf] {
        if needle.is_empty() {
            continue;
        }
        for quote in ['"', '\'', '`'] {
            let quoted = format!("{quote}{needle}{quote}");
            if let Some(at) = line.find(&quoted) {
                return Some((at + 1, needle.chars().count()));
            }
        }
    }
    for needle in [key, leaf] {
        let mut from = 0;
        while let Some(found) = line.get(from..).and_then(|r| r.find(needle)) {
            let at = from + found;
            let before = line.get(..at).and_then(|p| p.chars().next_back());
            let after = line.get(at + needle.len()..).and_then(|r| r.chars().next());
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            if !word(before) && !word(after) {
                return Some((at, needle.chars().count()));
            }
            from = at + needle.len().max(1);
        }
    }
    None
}

impl<'a> Sink<'a> {
    const fn new(levels: &'a HashMap<&'static str, Severity>) -> Self {
        Self {
            pending: Vec::new(),
            levels,
        }
    }

    fn enabled(&self, rule: &str) -> bool {
        self.levels
            .get(rule)
            .is_some_and(|level| *level != Severity::Off)
    }

    fn emit(&mut self, rule: &'static str, rel: &str, line: usize, key: &str, message: String) {
        if self.enabled(rule) {
            self.pending.push(Pending {
                rule,
                rel: rel.to_owned(),
                line,
                key: key.to_owned(),
                columns: None,
                message,
            });
        }
    }

    fn emit_at(
        &mut self,
        rule: &'static str,
        rel: &str,
        line: usize,
        columns: (usize, usize),
        message: String,
    ) {
        if self.enabled(rule) {
            self.pending.push(Pending {
                rule,
                rel: rel.to_owned(),
                line,
                key: String::new(),
                columns: Some(columns),
                message,
            });
        }
    }

    fn finish(self, root_files: &HashMap<String, String>, separator: &str) -> Vec<Diagnostic> {
        let indexes: HashMap<&str, crate::diagnostic::LineIndex> = self
            .pending
            .iter()
            .map(|p| p.rel.as_str())
            .collect::<HashSet<_>>()
            .into_par_iter()
            .filter_map(|rel| {
                root_files
                    .get_key_value(rel)
                    .map(|(rel, text)| (rel.as_str(), crate::diagnostic::LineIndex::new(text)))
            })
            .collect();
        let levels = self.levels;
        self.pending
            .into_par_iter()
            .filter_map(|pending| {
                let severity = levels.get(pending.rule).copied()?;
                let line = pending.line.max(1);
                let text = root_files.get(&pending.rel);
                let source = text
                    .zip(indexes.get(pending.rel.as_str()))
                    .map(|(text, index)| index.line_text(text, line))
                    .filter(|s| !s.is_empty());
                let (column, end_column) = pending.columns.unwrap_or_else(|| {
                    source
                        .and_then(|source| {
                            let (byte, width) =
                                locate(source, &pending.key, separator).or_else(|| {
                                    let indent = source.len() - source.trim_start().len();
                                    (indent < source.len()).then_some((indent, 0))
                                })?;
                            let column = source.get(..byte).map_or(0, |p| p.chars().count()) + 1;
                            Some((column, column + width))
                        })
                        .unwrap_or((1, 1))
                });
                Some(Diagnostic {
                    rule: format!("i18n/{}", pending.rule),
                    severity,
                    path: pending.rel,
                    line,
                    column: column.max(1),
                    end_line: line,
                    end_column: end_column.max(column.max(1)),
                    message: pending.message,
                    source: source.map(str::to_owned),
                    fixable: false,
                })
            })
            .collect()
    }
}

pub(crate) fn levels(config: &I18nConfig) -> Result<HashMap<&'static str, Severity>> {
    let names: Vec<&str> = RULES.iter().map(|(name, ..)| *name).collect();
    if let Some(unknown) = config
        .rules
        .keys()
        .find(|key| !names.contains(&key.as_str()))
    {
        let hint = names
            .iter()
            .map(|name| (strsim::jaro_winkler(unknown, name), *name))
            .filter(|(score, _)| *score > 0.8)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or_default(|(_, name)| format!(" (did you mean `{name}`?)"));
        anyhow::bail!(
            "unknown rule `{unknown}` in [i18n.rules]{hint}; the i18n rules are {}",
            names.join(", ")
        );
    }
    Ok(RULES
        .iter()
        .map(|(name, level, _)| {
            let configured = config.rules.get(*name).copied().unwrap_or(*level);
            (*name, configured)
        })
        .collect())
}

pub(crate) fn load(
    project: &Project,
    config: &I18nConfig,
    errors: &mut Vec<(String, usize, String)>,
) -> Vec<LoadedBundle> {
    let separator = config.separator();
    let mut loaded = Vec::new();
    for bundle in &project.bundles {
        let mut locales: BTreeMap<String, BTreeMap<String, Namespace>> = BTreeMap::new();
        let mut doc_source = None;
        let parsed: Vec<_> = bundle
            .files
            .par_iter()
            .map(|file| {
                let hint = file
                    .locale
                    .as_deref()
                    .filter(|l| *l != SOURCE_MARKER && *l != TEMPLATE_MARKER);
                formats::read_text(&file.path).map(|text| {
                    formats::parse(
                        bundle.kind,
                        &text,
                        hint.or_else(|| file.locale.as_deref().filter(|_| bundle.kind == Kind::Po)),
                        separator,
                    )
                })
            })
            .collect();
        for (file, doc) in bundle.files.iter().zip(parsed) {
            let doc = match doc {
                Ok(doc) => doc,
                Err(error) => {
                    errors.push((file.rel.clone(), 1, format!("{error:#}")));
                    continue;
                }
            };
            if let Some((line, message)) = doc.error {
                errors.push((file.rel.clone(), line, message));
                continue;
            }
            if doc.source_locale.is_some() {
                doc_source.clone_from(&doc.source_locale);
            }
            let mut doc = doc;
            let units = paired_units(bundle, file, &mut doc);
            if let Some(units) = &units {
                record_duplicates(units.duplicates.clone(), file, errors);
            }
            for (doc_locale, mut catalog) in doc.locales {
                let locale = match (&file.locale, bundle.kind) {
                    (Some(l), _) if l == SOURCE_MARKER || l == TEMPLATE_MARKER => l.clone(),
                    (_, Kind::Arb) if !doc_locale.is_empty() => doc_locale,
                    (Some(l), _) if doc_locale.is_empty() || !bundle.kind.multi_locale() => {
                        if doc_locale.is_empty() || doc_locale == *l || bundle.kind == Kind::Po {
                            l.clone()
                        } else {
                            doc_locale
                        }
                    }
                    _ => doc_locale,
                };
                if locale.is_empty() {
                    continue;
                }
                if file.locale.as_deref() == Some(TEMPLATE_MARKER) {
                    use_references(&mut catalog);
                }
                for (line, message) in &catalog.errors {
                    errors.push((file.rel.clone(), *line, message.clone()));
                }
                let namespace = locales
                    .entry(locale)
                    .or_default()
                    .entry(file.namespace.clone())
                    .or_default();
                if let Some(units) = &units {
                    namespace
                        .units
                        .extend(units.entries.iter().map(|e| (e.key.clone(), e.line)));
                }
                merge(namespace, catalog, file, errors);
            }
        }
        let counts: BTreeMap<String, usize> = locales
            .iter()
            .map(|(l, ns)| (l.clone(), ns.values().map(|n| n.entries.len()).sum()))
            .collect();
        let source = discover::resolve_source(
            bundle,
            config,
            project.source_hint.as_deref(),
            doc_source.as_deref(),
            &counts,
        );
        loaded.push(LoadedBundle {
            bundle: bundle.clone(),
            source,
            locales,
        });
    }
    loaded
}

fn use_references(catalog: &mut Catalog) {
    for entry in &mut catalog.entries {
        if let Some(reference) = entry.reference.clone() {
            entry.message = reference;
        }
        entry.fuzzy = false;
    }
}

fn paired_units(
    bundle: &Bundle,
    file: &discover::LocaleFile,
    doc: &mut formats::Document,
) -> Option<Catalog> {
    let source = bundle.source_file.as_ref()?;
    if *source == file.rel || doc.locales.len() < 2 {
        return None;
    }
    doc.locales.remove(doc.source_locale.as_ref()?)
}

fn record_duplicates(
    duplicates: Vec<(String, usize)>,
    file: &discover::LocaleFile,
    errors: &mut Vec<(String, usize, String)>,
) {
    for (key, line) in duplicates {
        errors.push((
            file.rel.clone(),
            line,
            format!("\u{1}duplicate key `{key}`"),
        ));
    }
}

fn merge(
    namespace: &mut Namespace,
    catalog: Catalog,
    file: &discover::LocaleFile,
    errors: &mut Vec<(String, usize, String)>,
) {
    namespace.files.push((file.rel.clone(), file.path.clone()));
    if catalog.nplurals.is_some() {
        namespace.nplurals = catalog.nplurals;
    }
    record_duplicates(catalog.duplicates, file, errors);
    for entry in catalog.entries {
        if let Some(first) = namespace.entries.get(&entry.key) {
            errors.push((
                file.rel.clone(),
                entry.line,
                format!(
                    "\u{1}duplicate key `{}`, first defined at {}:{}",
                    entry.key, first.rel, first.entry.line
                ),
            ));
            continue;
        }
        drop(namespace.entries.insert(
            entry.key.clone(),
            Located {
                entry,
                rel: file.rel.clone(),
            },
        ));
    }
}

fn plural_suffix(key: &str) -> Option<(&str, &str)> {
    let (base, category) = key.rsplit_once('_')?;
    if !plural::is_category(category) {
        return None;
    }
    let base = base.strip_suffix("_ordinal").unwrap_or(base);
    Some((base, category))
}

fn plural_groups(keys: &BTreeSet<&str>) -> BTreeSet<String> {
    keys.iter()
        .filter_map(|k| plural_suffix(k))
        .filter(|(base, category)| *category == "other" && !base.is_empty())
        .map(|(base, _)| base.to_owned())
        .collect()
}

struct Checker<'a> {
    config: &'a I18nConfig,
    allow_keys: globset::GlobSet,
    key_pattern: Option<Regex>,
}

impl Checker<'_> {
    fn allowed_untranslated(&self, key: &str, text: &str) -> bool {
        self.allow_keys.is_match(key)
            || self
                .config
                .allow_untranslated
                .iter()
                .any(|a| a.eq_ignore_ascii_case(text.trim()))
            || !message::has_letters(text)
            || message::only_acronyms(text)
    }

    fn naming(&self, key: &str) -> Option<String> {
        let separator = self.config.separator();
        if key.trim() != key || key.is_empty() {
            return Some(format!("key `{key}` has surrounding whitespace"));
        }
        if key.split(separator).any(str::is_empty)
            && separator.len() == 1
            && key.contains(separator)
        {
            return Some(format!("key `{key}` has an empty segment"));
        }
        if let Some(re) = &self.key_pattern
            && !re.is_match(key)
        {
            return Some(format!(
                "key `{key}` does not match key-pattern `{}`",
                re.as_str()
            ));
        }
        if let Some(style) = self.config.key_style {
            let base = plural_suffix(key).map_or(key, |(b, _)| b);
            for segment in base.split(separator) {
                if segment.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                if !style.matches(segment) {
                    return Some(format!(
                        "key segment `{segment}` of `{key}` is not {}",
                        style.label()
                    ));
                }
            }
        }
        None
    }
}

fn union(message: &Message) -> (Analysis, Vec<String>) {
    let mut merged = Analysis::default();
    let mut errors = Vec::new();
    let texts = message.texts();
    for text in &texts {
        let a = message::analyze(text);
        if let Some(e) = a.error {
            errors.push(e);
        }
        for (k, v) in a.placeholders {
            let slot = merged.placeholders.entry(k).or_default();
            *slot = (*slot).max(v);
        }
        for (k, v) in a.tags {
            let slot = merged.tags.entry(k).or_default();
            *slot = (*slot).max(v);
        }
        merged.branchings.extend(a.branchings);
    }
    if matches!(message, Message::Plural(_)) {
        for (k, v) in &mut merged.placeholders {
            if k.starts_with('%') || k.starts_with('{') {
                *v = 1;
            }
        }
    }
    (merged, errors)
}

fn diff(
    source: &BTreeMap<String, usize>,
    target: &BTreeMap<String, usize>,
) -> (Vec<String>, Vec<String>) {
    let mut missing = Vec::new();
    let mut extra = Vec::new();
    for (k, n) in source {
        let have = target.get(k).copied().unwrap_or(0);
        if have < *n {
            missing.push(format!("`{k}`"));
        }
    }
    for (k, n) in target {
        if source.get(k).copied().unwrap_or(0) < *n {
            extra.push(format!("`{k}`"));
        }
    }
    (missing, extra)
}

pub(crate) struct Finding {
    pub(crate) rule: &'static str,
    pub(crate) message: String,
}

#[expect(
    clippy::too_many_lines,
    reason = "one block per comparison rule keeps every finding in source order"
)]
pub(crate) fn compare(
    source: &Message,
    target: &Message,
    locale: &str,
    nplurals: Option<usize>,
    untranslated_ok: bool,
    same_language: bool,
) -> Vec<Finding> {
    let mut out = Vec::new();
    if target.is_empty() {
        out.push(Finding {
            rule: "empty-value",
            message: "translation is empty".to_owned(),
        });
        return out;
    }
    match (source, target) {
        (Message::Plural(src), Message::Plural(tgt)) => {
            let numeric = tgt.keys().all(|k| k.chars().all(|c| c.is_ascii_digit()));
            if numeric {
                let expected = nplurals.unwrap_or_else(|| plural::categories(locale).len());
                if tgt.len() != expected {
                    out.push(Finding {
                        rule: "plural-forms",
                        message: format!(
                            "has {} plural forms, {locale} needs {expected}",
                            tgt.len()
                        ),
                    });
                }
            } else {
                let required = plural::categories(locale);
                let missing: Vec<&str> = required
                    .iter()
                    .copied()
                    .filter(|c| !tgt.contains_key(*c))
                    .collect();
                if !missing.is_empty() {
                    out.push(Finding {
                        rule: "plural-forms",
                        message: format!(
                            "missing plural {} `{}` required by {locale}",
                            if missing.len() == 1 {
                                "category"
                            } else {
                                "categories"
                            },
                            missing.join("`, `")
                        ),
                    });
                }
            }
            let _ = src;
        }
        (Message::Plural(_), Message::Text(_)) => {
            out.push(Finding {
                rule: "plural-forms",
                message: "source is a plural message but the translation is not".to_owned(),
            });
            return out;
        }
        (Message::Text(_), Message::Plural(_)) => {
            out.push(Finding {
                rule: "plural-forms",
                message: "translation is a plural message but the source is not".to_owned(),
            });
            return out;
        }
        (Message::Text(_), Message::Text(_)) => {}
    }
    let (src, _) = union(source);
    let (tgt, errors) = union(target);
    if let Some(error) = errors.first() {
        out.push(Finding {
            rule: "invalid-message",
            message: format!("invalid message: {error}"),
        });
        return out;
    }
    let (missing, extra) = diff(&src.placeholders, &tgt.placeholders);
    if !missing.is_empty() || !extra.is_empty() {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("missing {}", missing.join(", ")));
        }
        if !extra.is_empty() {
            parts.push(format!("unexpected {}", extra.join(", ")));
        }
        out.push(Finding {
            rule: "placeholder-mismatch",
            message: format!("placeholders differ from the source: {}", parts.join("; ")),
        });
    }
    for branching in &src.branchings {
        let Some(other) = tgt
            .branchings
            .iter()
            .find(|b| b.name == branching.name && b.kind == branching.kind)
        else {
            out.push(Finding {
                rule: if branching.kind == "select" {
                    "select-mismatch"
                } else {
                    "plural-forms"
                },
                message: format!(
                    "source has `{{{}, {}}}` but the translation does not",
                    branching.name, branching.kind
                ),
            });
            continue;
        };
        match branching.kind.as_str() {
            "select" => {
                let missing: Vec<_> = branching
                    .selectors
                    .difference(&other.selectors)
                    .cloned()
                    .collect();
                let extra: Vec<_> = other
                    .selectors
                    .difference(&branching.selectors)
                    .cloned()
                    .collect();
                if !missing.is_empty() || !extra.is_empty() {
                    let mut parts = Vec::new();
                    if !missing.is_empty() {
                        parts.push(format!("missing `{}`", missing.join("`, `")));
                    }
                    if !extra.is_empty() {
                        parts.push(format!("unexpected `{}`", extra.join("`, `")));
                    }
                    out.push(Finding {
                        rule: "select-mismatch",
                        message: format!(
                            "select `{}` branches differ: {}",
                            branching.name,
                            parts.join("; ")
                        ),
                    });
                }
            }
            "plural" => {
                let missing: Vec<&str> = plural::categories(locale)
                    .iter()
                    .copied()
                    .filter(|c| !plural::covered(c, &other.selectors))
                    .collect();
                if !missing.is_empty() {
                    out.push(Finding {
                        rule: "plural-forms",
                        message: format!(
                            "plural `{}` lacks `{}` required by {locale}",
                            branching.name,
                            missing.join("`, `")
                        ),
                    });
                }
            }
            _ => {}
        }
    }
    let (missing, extra) = diff(&src.tags, &tgt.tags);
    if !missing.is_empty() || !extra.is_empty() {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("missing {}", missing.join(", ")));
        }
        if !extra.is_empty() {
            parts.push(format!("unexpected {}", extra.join(", ")));
        }
        out.push(Finding {
            rule: "markup-mismatch",
            message: format!("tags differ from the source: {}", parts.join("; ")),
        });
    }
    if !same_language && !untranslated_ok && source == target {
        out.push(Finding {
            rule: "untranslated",
            message: "translation is identical to the source text".to_owned(),
        });
    }
    out
}

fn preview(message: &Message) -> String {
    let text = message.display().replace('\n', " ");
    let short: String = text.chars().take(60).collect();
    if short.len() < text.len() {
        format!("{short}...")
    } else {
        short
    }
}

pub(crate) fn run(
    root: &std::path::Path,
    config: &crate::config::Config,
    scan_usage: bool,
) -> Result<Report> {
    let started = Instant::now();
    let i18n = &config.i18n;
    let project = discover::discover(root, config)?;
    let mut errors = Vec::new();
    let bundles = load(&project, i18n, &mut errors);
    let level_map = levels(i18n)?;
    let texts: HashMap<String, String> = bundles
        .iter()
        .flat_map(|bundle| &bundle.bundle.files)
        .collect::<Vec<_>>()
        .par_iter()
        .filter_map(|file| {
            formats::read_text(&file.path)
                .ok()
                .map(|text| (file.rel.clone(), text))
        })
        .collect();
    let mut sink = Sink::new(&level_map);
    for (rel, line, message) in errors {
        match message.strip_prefix('\u{1}') {
            Some(dup) => sink.emit("duplicate-key", &rel, line, "", dup.to_owned()),
            None => sink.emit("parse-error", &rel, line, "", message),
        }
    }
    let checker = Checker {
        config: i18n,
        allow_keys: crate::config::globset(&i18n.allow_untranslated_keys)?,
        key_pattern: i18n.key_pattern.as_deref().map(Regex::new).transpose()?,
    };
    let mut stats = Vec::new();
    for bundle in &bundles {
        check_bundle(bundle, &checker, &mut sink, &mut stats);
    }
    let code_files = if scan_usage && i18n.usage.enabled {
        check_usage(root, config, &project.files, &bundles, &mut sink)?
    } else {
        0
    };
    let mut diagnostics = sink.finish(&texts, i18n.separator());
    diagnostics.sort_by(|a, b| {
        (&a.path, a.line, a.column, &a.rule, &a.message)
            .cmp(&(&b.path, b.line, b.column, &b.rule, &b.message))
    });
    diagnostics.dedup();
    let files_checked = bundles.iter().map(|b| b.bundle.files.len()).sum::<usize>() + code_files;
    Ok(Report {
        outcome: Outcome {
            diagnostics,
            files_checked,
            files_fixed: 0,
            fixes_applied: 0,
            duration: started.elapsed(),
            notes: Vec::new(),
            failed: Vec::new(),
        },
        stats,
        bundles,
    })
}

fn source_namespace(bundle: &LoadedBundle, namespace: &str) -> Option<Namespace> {
    if let Some(found) = bundle
        .locales
        .get(&bundle.source)
        .and_then(|n| n.get(namespace))
    {
        return Some(found.clone());
    }
    let mut synthesized = Namespace::default();
    for namespaces in bundle.locales.values() {
        let Some(ns) = namespaces.get(namespace) else {
            continue;
        };
        for (key, located) in &ns.entries {
            if let Some(reference) = &located.entry.reference
                && !synthesized.entries.contains_key(key)
            {
                let mut copy = located.clone();
                copy.entry.message = reference.clone();
                drop(synthesized.entries.insert(key.clone(), copy));
            }
        }
    }
    (!synthesized.entries.is_empty()).then_some(synthesized)
}

fn check_source_text(sink: &mut Sink<'_>, rel: &str, line: usize, key: &str, text: &str) {
    let analysis = message::analyze(text);
    if let Some(error) = analysis.error {
        sink.emit(
            "invalid-message",
            rel,
            line,
            key,
            format!("`{key}` is not valid ICU MessageFormat: {error}"),
        );
    }
}

fn check_bundle(
    bundle: &LoadedBundle,
    checker: &Checker<'_>,
    sink: &mut Sink<'_>,
    stats: &mut Vec<LocaleStats>,
) {
    let config = checker.config;
    let namespaces: BTreeSet<String> = bundle
        .locales
        .values()
        .flat_map(|n| n.keys().cloned())
        .collect();
    let targets = bundle.targets(config);
    let mut totals: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for namespace in &namespaces {
        let Some(source) = source_namespace(bundle, namespace) else {
            continue;
        };
        let has_source_file = bundle
            .locales
            .get(&bundle.source)
            .is_some_and(|n| n.contains_key(namespace));
        let keys: BTreeSet<&str> = source.entries.keys().map(String::as_str).collect();
        let groups = plural_groups(&keys);
        let levels = sink.levels;
        if has_source_file {
            let found: Vec<Vec<Pending>> = source
                .entries
                .par_iter()
                .map(|(key, located)| {
                    let mut local = Sink::new(levels);
                    check_source_entry(bundle, checker, &mut local, key, located);
                    local.pending
                })
                .collect();
            sink.pending.extend(found.into_iter().flatten());
        }
        let found: Vec<TargetResult<'_>> = targets
            .par_iter()
            .map(|target| {
                let mut local = Sink::new(levels);
                let mut tally = (0, 0, 0);
                check_target(
                    bundle,
                    checker,
                    &mut local,
                    &mut tally,
                    &Scope {
                        namespace,
                        source: &source,
                        groups: &groups,
                        has_source_file,
                    },
                    target,
                );
                (target, local.pending, tally)
            })
            .collect();
        for (target, pending, (total, translated, missing)) in found {
            sink.pending.extend(pending);
            let tally = totals.entry(target.clone()).or_default();
            tally.0 += total;
            tally.1 += translated;
            tally.2 += missing;
        }
    }
    for (locale, (total, translated, missing)) in totals {
        stats.push(LocaleStats {
            bundle: bundle.bundle.template.clone(),
            locale: LoadedBundle::display_locale(&locale),
            total,
            translated,
            missing,
        });
    }
}

fn check_source_entry(
    bundle: &LoadedBundle,
    checker: &Checker<'_>,
    sink: &mut Sink<'_>,
    key: &str,
    located: &Located,
) {
    let rel = &located.rel;
    if located.entry.message.is_empty() {
        sink.emit(
            "empty-value",
            rel,
            located.entry.line,
            key,
            format!("`{key}` has an empty source message"),
        );
    }
    for text in located.entry.message.texts() {
        check_source_text(sink, rel, located.entry.line, key, text);
    }
    if bundle.bundle.kind.key_based()
        && let Some(problem) = checker.naming(key)
    {
        sink.emit("key-naming", rel, located.entry.line, key, problem);
    }
}

struct Scope<'s> {
    namespace: &'s str,
    source: &'s Namespace,
    groups: &'s BTreeSet<String>,
    has_source_file: bool,
}

#[expect(
    clippy::too_many_lines,
    reason = "walks every source and target entry once, emitting each per-target rule in order"
)]
fn check_target(
    bundle: &LoadedBundle,
    checker: &Checker<'_>,
    sink: &mut Sink<'_>,
    tally: &mut (usize, usize, usize),
    scope: &Scope<'_>,
    target: &str,
) {
    let config = checker.config;
    let Scope {
        namespace,
        source,
        groups,
        has_source_file,
    } = *scope;
    let locale = LoadedBundle::plural_locale(target, config).to_owned();
    let display = LoadedBundle::display_locale(target);
    let Some(translated) = bundle.locales.get(target).and_then(|n| n.get(namespace)) else {
        tally.0 += source.entries.len();
        tally.2 += source.entries.len();
        if !bundle.bundle.kind.multi_locale() {
            let expected = bundle.bundle.expected_path(target, namespace);
            sink.emit(
                "missing-file",
                &expected,
                1,
                "",
                format!(
                    "{display} has no file for {} ({} keys)",
                    if namespace.is_empty() {
                        "this bundle".to_owned()
                    } else {
                        format!("namespace `{namespace}`")
                    },
                    source.entries.len()
                ),
            );
        }
        return;
    };
    let target_rel = translated.files.first().map_or_default(|(r, _)| r.clone());
    let required: BTreeSet<String> = groups
        .iter()
        .flat_map(|base| {
            plural::categories(&locale)
                .iter()
                .map(move |c| format!("{base}_{c}"))
        })
        .collect();
    let plural_member =
        |key: &str| plural_suffix(key).is_some_and(|(base, _)| groups.contains(base));
    for (key, located) in &source.entries {
        if plural_member(key) {
            continue;
        }
        tally.0 += 1;
        match translated.entries.get(key) {
            None => {
                tally.2 += 1;
                let line = match translated.units.get(key) {
                    Some(line) => *line,
                    None if bundle.bundle.kind.multi_locale()
                        && bundle.bundle.source_file.is_none() =>
                    {
                        located.entry.line
                    }
                    None => 1,
                };
                let rel = if bundle.bundle.kind == Kind::Xcstrings {
                    &located.rel
                } else {
                    &target_rel
                };
                sink.emit(
                    "missing-key",
                    rel,
                    line,
                    key,
                    format!(
                        "{display} is missing `{key}` ({}: \"{}\")",
                        LoadedBundle::display_locale(&bundle.source),
                        preview(&located.entry.message)
                    ),
                );
            }
            Some(t) => {
                if !t.entry.message.is_empty() {
                    tally.1 += 1;
                }
                compare_entry(
                    bundle,
                    checker,
                    sink,
                    key,
                    located,
                    t,
                    &locale,
                    translated.nplurals,
                );
            }
        }
    }
    for key in &required {
        tally.0 += 1;
        match translated.entries.get(key) {
            None => {
                tally.2 += 1;
                sink.emit(
                    "missing-key",
                    &target_rel,
                    1,
                    "",
                    format!("{display} is missing plural key `{key}` required by {locale}"),
                );
            }
            Some(t) => {
                if !t.entry.message.is_empty() {
                    tally.1 += 1;
                }
                let base = plural_suffix(key).map_or(key.as_str(), |(b, _)| b);
                let reference = source
                    .entries
                    .get(key)
                    .or_else(|| source.entries.get(&format!("{base}_other")));
                if let Some(reference) = reference {
                    compare_entry(
                        bundle,
                        checker,
                        sink,
                        key,
                        reference,
                        t,
                        &locale,
                        translated.nplurals,
                    );
                }
            }
        }
    }
    for (key, located) in &translated.entries {
        if source.entries.contains_key(key) && !plural_member(key) || required.contains(key) {
            continue;
        }
        if plural_member(key) {
            sink.emit(
                "plural-forms",
                &located.rel,
                located.entry.line,
                key,
                format!("`{key}` is not a plural category of {locale}"),
            );
        } else if has_source_file || bundle.bundle.kind.key_based() {
            sink.emit(
                "extra-key",
                &located.rel,
                located.entry.line,
                key,
                format!(
                    "`{key}` is not in the source locale {}",
                    LoadedBundle::display_locale(&bundle.source)
                ),
            );
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the comparison needs both sides and their context"
)]
fn compare_entry(
    bundle: &LoadedBundle,
    checker: &Checker<'_>,
    sink: &mut Sink<'_>,
    key: &str,
    source: &Located,
    target: &Located,
    locale: &str,
    nplurals: Option<usize>,
) {
    let source_message = target
        .entry
        .reference
        .as_ref()
        .filter(|_| bundle.bundle.kind == Kind::Xliff)
        .unwrap_or(&source.entry.message);
    if target.entry.fuzzy && !target.entry.message.is_empty() {
        sink.emit(
            "fuzzy",
            &target.rel,
            target.entry.line,
            key,
            format!("`{key}` is marked fuzzy or needs review"),
        );
    }
    let same = plural::same_language(
        locale,
        LoadedBundle::plural_locale(&bundle.source, checker.config),
    ) || bundle.source == TEMPLATE_MARKER
        && plural::same_language(locale, checker.config.source.as_deref().unwrap_or("en"));
    let untranslated_ok = source_message
        .texts()
        .iter()
        .all(|t| checker.allowed_untranslated(key, t));
    for finding in compare(
        source_message,
        &target.entry.message,
        locale,
        nplurals,
        untranslated_ok,
        same,
    ) {
        sink.emit(
            finding.rule,
            &target.rel,
            target.entry.line,
            key,
            format!("`{key}`: {}", finding.message),
        );
    }
}

pub(crate) fn defined_keys(
    bundle: &LoadedBundle,
    separator: &str,
) -> Vec<(String, String, Located)> {
    let mut out = Vec::new();
    let Some(namespaces) = bundle.locales.get(&bundle.source) else {
        return out;
    };
    for (namespace, ns) in namespaces {
        for (key, located) in &ns.entries {
            out.push((namespace.clone(), key.clone(), located.clone()));
        }
    }
    let _ = separator;
    out
}

#[expect(
    clippy::too_many_lines,
    reason = "resolves every usage and then reports unused keys in one pass over shared indexes"
)]
fn check_usage(
    root: &std::path::Path,
    config: &crate::config::Config,
    files: &[(PathBuf, String)],
    bundles: &[LoadedBundle],
    sink: &mut Sink<'_>,
) -> Result<usize> {
    let i18n = &config.i18n;
    let separator = i18n.separator();
    let keyed: Vec<&LoadedBundle> = bundles
        .iter()
        .filter(|b| b.bundle.kind.key_based())
        .collect();
    if keyed.is_empty() {
        return Ok(0);
    }
    let mut defined: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();
    for bundle in &keyed {
        for (namespace, key, located) in defined_keys(bundle, separator) {
            _ = defined.insert(key.clone());
            if !namespace.is_empty() {
                let ns = namespace.replace('/', separator);
                _ = defined.insert(format!("{ns}{separator}{key}"));
                _ = defined.insert(format!("{ns}:{key}"));
            }
            entries.push((namespace, key, located));
        }
    }
    let segments: HashSet<String> = distinct(
        defined
            .par_iter()
            .flat_map_iter(|k| {
                let base = plural_suffix(k).map(|(b, _)| b);
                k.split(separator)
                    .chain(base.into_iter().flat_map(|b| b.split(separator)))
                    .flat_map(|part| part.split(':'))
            })
            .collect(),
    )
    .into_iter()
    .map(str::to_owned)
    .collect();
    let include = crate::config::globset(&i18n.usage.include)?;
    let include = (!i18n.usage.include.is_empty()).then_some(&include);
    let scanned = files
        .iter()
        .filter(|(path, rel)| usage::scanned(path, rel, include))
        .count();
    let usages = usage::scan(
        files,
        &i18n.usage.functions,
        separator,
        include,
        Some(segments),
        Some(root),
    );
    let parents = distinct(
        defined
            .par_iter()
            .flat_map_iter(|k| k.match_indices(separator).filter_map(|(at, _)| k.get(..at)))
            .collect(),
    );
    let bases = distinct(
        defined
            .par_iter()
            .filter_map(|k| plural_suffix(k).map(|(b, _)| b))
            .collect(),
    );
    let mut suffixes: Vec<(&str, &str)> = defined
        .par_iter()
        .flat_map_iter(|full| {
            full.match_indices(separator)
                .filter_map(|(at, _)| full.get(at + separator.len()..))
                .map(move |tail| (tail, full.as_str()))
        })
        .collect();
    suffixes.par_sort_unstable();
    let resolves = |key: &str| {
        let plain = key.split_once(':').map_or(key, |(_, rest)| rest);
        [key, plain]
            .iter()
            .any(|k| defined.contains(*k) || parents.contains(*k) || bases.contains(*k))
    };
    let outcomes: Vec<Resolution<'_>> = usages
        .par_iter()
        .map(|usage| {
            let names = std::iter::once(&usage.key).chain(usage.alternatives.iter());
            if usage.dynamic {
                return Resolution::Prefixes(
                    names
                        .filter(|n| !n.is_empty())
                        .map(String::as_str)
                        .collect(),
                );
            }
            let mut used = Vec::new();
            let leaf_only = usage.soft && usage.unbound;
            for name in names {
                let plain = name.split_once(':').map_or(name.as_str(), |(_, rest)| rest);
                let hit = if leaf_only {
                    defined.contains(name.as_str()) || defined.contains(plain)
                } else {
                    resolves(name)
                };
                if hit {
                    used.push(name.as_str());
                    if let Some((_, rest)) = name.split_once(':') {
                        used.push(rest);
                    }
                }
            }
            if used.is_empty() && usage.unbound {
                let key = usage.key.as_str();
                let start = suffixes.partition_point(|(tail, _)| *tail < key);
                used.extend(
                    suffixes
                        .iter()
                        .skip(start)
                        .take_while(|(tail, _)| *tail == key)
                        .map(|(_, full)| *full),
                );
            }
            if !used.is_empty() || usage.soft {
                Resolution::Used(used, !usage.soft)
            } else {
                Resolution::Undefined(usage)
            }
        })
        .collect();
    let matched_any = outcomes
        .par_iter()
        .any(|r| matches!(r, Resolution::Used(names, true) if !names.is_empty()));
    let used = distinct(
        outcomes
            .par_iter()
            .flat_map_iter(|r| match r {
                Resolution::Used(names, _) => names.as_slice(),
                _ => &[],
            })
            .copied()
            .collect(),
    );
    let prefixes = distinct(
        outcomes
            .par_iter()
            .flat_map_iter(|r| match r {
                Resolution::Prefixes(names) => names.as_slice(),
                _ => &[],
            })
            .copied()
            .collect(),
    );
    for resolution in &outcomes {
        if let Resolution::Undefined(usage) = resolution
            && looks_like_key(&usage.key, separator)
        {
            sink.emit_at(
                "undefined-key",
                &usage.rel,
                usage.line,
                (usage.column, usage.column + usage.key.chars().count()),
                format!(
                    "`{}` is used here but not defined in any source locale",
                    usage.key
                ),
            );
        }
    }
    if !matched_any {
        return Ok(scanned);
    }
    let ignore = crate::config::globset(&i18n.usage.ignore_unused)?;
    let unused: Vec<&(String, String, Located)> = entries
        .par_iter()
        .filter(|(namespace, key, _)| {
            let ns = namespace.replace('/', separator);
            let names = [
                key.clone(),
                format!("{ns}{separator}{key}"),
                format!("{ns}:{key}"),
            ];
            let base = plural_suffix(key).map(|(b, _)| b);
            let is_used = names.iter().any(|n| {
                used.contains(n.as_str())
                    || n.match_indices(separator)
                        .any(|(at, _)| n.get(..at).is_some_and(|parent| used.contains(parent)))
                    || n.char_indices()
                        .map(|(at, c)| at + c.len_utf8())
                        .any(|end| n.get(..end).is_some_and(|p| prefixes.contains(p)))
            }) || base.is_some_and(|b| {
                used.contains(b)
                    || used.contains(format!("{ns}{separator}{b}").as_str())
                    || used.contains(format!("{ns}:{b}").as_str())
            });
            !is_used && !ignore.is_match(key)
        })
        .collect();
    for (_, key, located) in unused {
        sink.emit(
            "unused-key",
            &located.rel,
            located.entry.line,
            key,
            format!("`{key}` is not used in code"),
        );
    }
    Ok(scanned)
}

fn distinct(mut items: Vec<&str>) -> HashSet<&str> {
    items.par_sort_unstable();
    items.dedup();
    items.into_iter().collect()
}

fn looks_like_key(key: &str, separator: &str) -> bool {
    !key.is_empty()
        && !key.contains(char::is_whitespace)
        && !key.starts_with(['/', '#', '@', '.'])
        && !key.contains("://")
        && (key.contains(separator)
            || key.contains(':')
            || key.chars().all(|c| c.is_alphanumeric() || c == '_'))
}
