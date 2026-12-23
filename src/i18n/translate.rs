use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};

use super::check::{self, LoadedBundle};
use super::config::{AgentDef, I18nConfig};
use super::discover::{SOURCE_MARKER, TEMPLATE_MARKER};
use super::formats::{Kind, Message};
use super::{message, plural, write};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Item {
    pub(crate) locale: String,
    pub(crate) id: String,
    #[serde(skip)]
    pub(crate) key: String,
    pub(crate) source: Message,
    pub(crate) reason: &'static str,
    pub(crate) forms: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) current: Option<Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) problem: Option<String>,
    #[serde(skip)]
    pub(crate) path: PathBuf,
    #[serde(skip)]
    pub(crate) kind: Kind,
    #[serde(skip)]
    pub(crate) write_locale: String,
    #[serde(skip)]
    pub(crate) nplurals: Option<usize>,
    #[serde(skip)]
    pub(crate) plural_locale: String,
    pub(crate) file: String,
    #[serde(skip)]
    pub(crate) units_from: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scope {
    pub(crate) untranslated: bool,
    pub(crate) fuzzy: bool,
}

fn plural_suffix(key: &str) -> Option<(&str, &str)> {
    let (base, category) = key.rsplit_once('_')?;
    plural::is_category(category).then_some((base, category))
}

struct Assessment<'a> {
    plural_locale: &'a str,
    source_locale: &'a str,
    nplurals: Option<usize>,
    config: &'a I18nConfig,
    allow_keys: Option<&'a globset::GlobSet>,
    scope: Scope,
}

fn assess(
    key: &str,
    source: &Message,
    existing: Option<&super::formats::Entry>,
    context: &Assessment<'_>,
) -> (Option<&'static str>, Option<(Message, String)>) {
    let Some(existing) = existing else {
        return (Some("missing"), None);
    };
    let problem = check::compare(
        source,
        &existing.message,
        context.plural_locale,
        context.nplurals,
        true,
        true,
    )
    .into_iter()
    .find(|f| f.rule != "untranslated" && f.rule != "fuzzy")
    .map(|f| (existing.message.clone(), f.message));
    let text = source.display();
    let untranslated_ok = plural::same_language(context.plural_locale, context.source_locale)
        || !message::has_letters(&text)
        || message::only_acronyms(&text)
        || context
            .config
            .allow_untranslated
            .iter()
            .any(|a| a.eq_ignore_ascii_case(text.trim()))
        || context.allow_keys.is_some_and(|g| g.is_match(key));
    let reason = if existing.message.is_empty() {
        Some("empty")
    } else if context.scope.fuzzy && existing.fuzzy {
        Some("fuzzy")
    } else if context.scope.untranslated && !untranslated_ok && existing.message == *source {
        Some("untranslated")
    } else if problem.is_some() {
        Some("invalid")
    } else {
        None
    };
    (reason, problem.filter(|_| reason != Some("empty")))
}

pub(crate) fn collect(
    bundles: &[LoadedBundle],
    config: &I18nConfig,
    root: &Path,
    scope: Scope,
) -> Vec<Item> {
    let mut items = Vec::new();
    let allow_keys = crate::config::globset(&config.allow_untranslated_keys).ok();
    for bundle in bundles {
        let Some(sources) = bundle.locales.get(&bundle.source) else {
            continue;
        };
        for target in bundle.targets(config) {
            let plural_locale = LoadedBundle::plural_locale(&target, config).to_owned();
            let write_locale = if target == SOURCE_MARKER || target == TEMPLATE_MARKER {
                plural_locale.clone()
            } else {
                target.clone()
            };
            for (namespace, source) in sources {
                let translated = bundle.locales.get(&target).and_then(|n| n.get(namespace));
                let path = match (bundle.bundle.kind, translated.and_then(|t| t.files.first())) {
                    (Kind::Xcstrings, _) => source.files.first().map_or_default(|(_, p)| p.clone()),
                    (_, Some((_, p))) => p.clone(),
                    (_, None) => root.join(bundle.bundle.expected_path(&target, namespace)),
                };
                let file = super::discover::normalize(path.strip_prefix(root).unwrap_or(&path));
                let units_from = source
                    .files
                    .first()
                    .map(|(_, p)| p.clone())
                    .filter(|_| bundle.bundle.source_file.is_some());
                let nplurals = translated.and_then(|t| t.nplurals);
                let groups: BTreeSet<&str> = source
                    .entries
                    .keys()
                    .filter_map(|k| plural_suffix(k))
                    .filter(|(_, c)| *c == "other")
                    .map(|(b, _)| b)
                    .collect();
                let mut push = |key: String,
                                source: Message,
                                reason: &'static str,
                                broken: Option<(Message, String)>| {
                    if source.is_empty() {
                        return;
                    }
                    let forms = match &source {
                        Message::Plural(_) => Some(
                            plural::categories(&plural_locale)
                                .iter()
                                .map(|c| (*c).to_owned())
                                .collect(),
                        ),
                        Message::Text(_) => None,
                    };
                    let id = if namespace.is_empty() {
                        key.clone()
                    } else {
                        format!("{namespace}:{key}")
                    };
                    items.push(Item {
                        locale: LoadedBundle::display_locale(&target),
                        id,
                        key,
                        source,
                        reason,
                        forms,
                        current: broken.as_ref().map(|(m, _)| m.clone()),
                        problem: broken.map(|(_, p)| p),
                        path: path.clone(),
                        kind: bundle.bundle.kind,
                        write_locale: write_locale.clone(),
                        nplurals,
                        plural_locale: plural_locale.clone(),
                        file: file.clone(),
                        units_from: units_from.clone(),
                    });
                };
                for (key, located) in &source.entries {
                    if plural_suffix(key).is_some_and(|(b, _)| groups.contains(b)) {
                        continue;
                    }
                    let existing = translated.and_then(|t| t.entries.get(key));
                    let (reason, problem) = assess(
                        key,
                        &located.entry.message,
                        existing.map(|t| &t.entry),
                        &Assessment {
                            plural_locale: &plural_locale,
                            source_locale: LoadedBundle::plural_locale(&bundle.source, config),
                            nplurals,
                            config,
                            allow_keys: allow_keys.as_ref(),
                            scope,
                        },
                    );
                    if let Some(reason) = reason {
                        let source_message = existing
                            .and_then(|t| t.entry.reference.clone())
                            .filter(|_| bundle.bundle.kind == Kind::Xliff)
                            .unwrap_or_else(|| located.entry.message.clone());
                        push(key.clone(), source_message, reason, problem);
                    }
                }
                let plural_keys = groups.iter().flat_map(|base| {
                    plural::categories(&plural_locale)
                        .iter()
                        .map(move |c| (*base, format!("{base}_{c}")))
                });
                for (base, key) in plural_keys {
                    let missing = translated
                        .and_then(|t| t.entries.get(&key))
                        .is_none_or(|t| t.entry.message.is_empty());
                    let reference = source
                        .entries
                        .get(&key)
                        .or_else(|| source.entries.get(&format!("{base}_other")));
                    if let Some(reference) = reference.filter(|_| missing) {
                        push(key, reference.entry.message.clone(), "missing", None);
                    }
                }
            }
        }
    }
    items
}

pub(crate) fn separate_shared_ids(items: &mut [Item]) {
    let mut texts: BTreeMap<(String, String), BTreeSet<Message>> = BTreeMap::new();
    for item in &*items {
        _ = texts
            .entry((item.locale.clone(), item.id.clone()))
            .or_default()
            .insert(item.source.clone());
    }
    for item in items {
        if texts
            .get(&(item.locale.clone(), item.id.clone()))
            .is_some_and(|sources| sources.len() > 1)
        {
            item.id = format!("{}:{}", item.file, item.key);
        }
    }
}

pub(crate) fn glossary(config: &I18nConfig, root: &Path) -> Result<BTreeMap<String, String>> {
    let mut terms = config.translate.glossary.clone();
    if let Some(file) = &config.translate.glossary_file {
        let path = root.join(file);
        let text = crate::engine::read_text(&path)
            .with_context(|| format!("cannot read glossary {}", path.display()))?;
        if Path::new(file)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            let parsed: BTreeMap<String, String> = serde_json::from_str(&text)
                .with_context(|| format!("{file} must map terms to translations"))?;
            terms.extend(parsed);
        } else {
            for line in text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
            {
                let (term, note) = line
                    .split_once(['=', ':', '\t'])
                    .map_or((line, ""), |(a, b)| (a.trim(), b.trim()));
                drop(terms.insert(term.to_owned(), note.to_owned()));
            }
        }
    }
    Ok(terms)
}

pub(crate) fn prompt(
    items: &[Item],
    glossary: &BTreeMap<String, String>,
    instructions: Option<&str>,
    source_label: &str,
) -> String {
    let mut by_locale: BTreeMap<&str, serde_json::Map<String, Value>> = BTreeMap::new();
    for item in items {
        let mut entry = serde_json::Map::new();
        drop(entry.insert(
            "source".to_owned(),
            serde_json::to_value(&item.source).unwrap_or(Value::Null),
        ));
        if let Some(forms) = &item.forms {
            drop(entry.insert("forms".to_owned(), json!(forms)));
        }
        if let Some((_, category)) =
            plural_suffix(&item.key).filter(|_| matches!(item.source, Message::Text(_)))
        {
            drop(entry.insert(
                "note".to_owned(),
                json!(format!("plural form `{category}` of {}", item.locale)),
            ));
        }
        if item.reason != "missing" {
            drop(entry.insert("reason".to_owned(), json!(item.reason)));
        }
        if let (Some(current), Some(problem)) = (&item.current, &item.problem) {
            drop(entry.insert(
                "current".to_owned(),
                serde_json::to_value(current).unwrap_or(Value::Null),
            ));
            drop(entry.insert("problem".to_owned(), json!(problem)));
        }
        drop(
            by_locale
                .entry(item.locale.as_str())
                .or_default()
                .insert(item.id.clone(), Value::Object(entry)),
        );
    }
    let mut text = String::new();
    _ = writeln!(
        text,
        "You are translating user interface strings for a software project from {source_label}."
    );
    text.push_str("Translate every source message below into its target locale.\n\n");
    text.push_str("Rules:\n");
    text.push_str("- Keep every placeholder exactly as written in the source: {name}, {{name}}, %s, %1$d, %@, %(name)s, %{name} and $t(...).\n");
    text.push_str("- Keep ICU MessageFormat structure: keep argument names, types and select keys, and translate only the text inside branches. A plural or selectordinal argument needs one branch for every plural category of the target locale listed below, plus any exact =N branches of the source.\n");
    text.push_str("- Keep HTML and rich-text tags such as <b>, <0>, <link>, <x id=\"...\"/> with the same names, counts and nesting.\n");
    text.push_str("- When an item lists \"forms\", return an object that maps each listed plural category to its text instead of a string.\n");
    text.push_str("- When an item has \"current\" and \"problem\", its existing translation fails validation: return a corrected translation that fixes the problem.\n");
    text.push_str("- Write natural, concise UI text in the target language and keep the tone and capitalization style of the source.\n");
    text.push_str("- Do not translate brand names, code, URLs or keys.\n");
    if !glossary.is_empty() {
        text.push_str("\nGlossary, use these renderings consistently:\n");
        for (term, note) in glossary {
            if note.is_empty() {
                _ = writeln!(text, "- {term}");
            } else {
                _ = writeln!(text, "- {term}: {note}");
            }
        }
    }
    if let Some(extra) = instructions.filter(|i| !i.trim().is_empty()) {
        _ = writeln!(text, "\nProject instructions:\n{}", extra.trim());
    }
    text.push_str("\nPlural categories by locale (CLDR):\n");
    let locales: BTreeSet<(&str, &str)> = items
        .iter()
        .map(|i| (i.locale.as_str(), i.plural_locale.as_str()))
        .collect();
    for (locale, plural_locale) in locales {
        _ = writeln!(
            text,
            "- {locale}: {}",
            plural::categories(plural_locale).join(", ")
        );
    }
    text.push_str("\nReply with only one JSON object in a ```json fenced block, shaped as {\"<locale>\": {\"<key>\": \"<translation>\"}}, covering every key below. Do not edit any files.\n\n");
    text.push_str("```json\n");
    text.push_str(&serde_json::to_string_pretty(&by_locale).unwrap_or_default());
    text.push_str("\n```\n");
    text
}

pub(crate) fn parse_response(text: &str) -> Result<BTreeMap<String, BTreeMap<String, Value>>> {
    let mut candidates: Vec<&str> = text
        .split("```")
        .enumerate()
        .filter(|(i, _)| i % 2 == 1)
        .map(|(_, block)| block.strip_prefix("json").unwrap_or(block).trim())
        .collect();
    candidates.reverse();
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}'))
        && start < end
    {
        candidates.push(text.get(start..=end).unwrap_or(""));
    }
    for candidate in candidates {
        if let Ok(parsed) =
            serde_json::from_str::<BTreeMap<String, BTreeMap<String, Value>>>(candidate)
        {
            return Ok(parsed);
        }
    }
    bail!(
        "the agent reply has no JSON object shaped as {{\"<locale>\": {{\"<key>\": \"<translation>\"}}}}"
    )
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Rejection {
    pub(crate) locale: String,
    pub(crate) key: String,
    pub(crate) reason: String,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Applied {
    pub(crate) written: usize,
    pub(crate) files: Vec<String>,
    pub(crate) rejected: Vec<Rejection>,
    pub(crate) skipped: Vec<Rejection>,
}

fn to_message(item: &Item, value: &Value) -> Option<Message> {
    match (value, &item.source) {
        (Value::String(text), Message::Text(_)) => Some(Message::Text(text.clone())),
        (Value::Object(map), Message::Plural(_)) => {
            let forms: BTreeMap<String, String> = map
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect();
            let numeric = item.kind == Kind::Po;
            if numeric {
                let order = plural::categories(&item.plural_locale);
                let mapped: BTreeMap<String, String> =
                    if forms.keys().all(|k| k.chars().all(|c| c.is_ascii_digit())) {
                        forms
                    } else {
                        order
                            .iter()
                            .enumerate()
                            .filter_map(|(i, c)| forms.get(*c).map(|v| (i.to_string(), v.clone())))
                            .collect()
                    };
                Some(Message::Plural(mapped))
            } else {
                Some(Message::Plural(forms))
            }
        }
        _ => None,
    }
}

type Destination = (PathBuf, Kind, String, Option<PathBuf>);

pub(crate) fn apply(
    items: &[Item],
    response: &BTreeMap<String, BTreeMap<String, Value>>,
    separator: &str,
    dry_run: bool,
    root: &Path,
) -> Result<Applied> {
    let mut applied = Applied::default();
    let mut writes: BTreeMap<Destination, Vec<(String, Message)>> = BTreeMap::new();
    for item in items {
        let Some(value) = response.get(&item.locale).and_then(|m| m.get(&item.id)) else {
            applied.skipped.push(Rejection {
                locale: item.locale.clone(),
                key: item.id.clone(),
                reason: "no translation in the reply".to_owned(),
            });
            continue;
        };
        let Some(candidate) = to_message(item, value) else {
            applied.rejected.push(Rejection {
                locale: item.locale.clone(),
                key: item.id.clone(),
                reason: "wrong shape, expected a string or plural forms object".to_owned(),
            });
            continue;
        };
        let findings = check::compare(
            &item.source,
            &candidate,
            &item.plural_locale,
            item.nplurals,
            true,
            true,
        );
        if let Some(problem) = findings
            .iter()
            .find(|f| f.rule != "untranslated" && f.rule != "fuzzy")
        {
            applied.rejected.push(Rejection {
                locale: item.locale.clone(),
                key: item.id.clone(),
                reason: format!("{}: {}", problem.rule, problem.message),
            });
            continue;
        }
        writes
            .entry((
                item.path.clone(),
                item.kind,
                item.write_locale.clone(),
                item.units_from.clone(),
            ))
            .or_default()
            .push((item.key.clone(), candidate));
    }
    for ((path, kind, locale, units_from), additions) in writes {
        applied.written += additions.len();
        applied.files.push(super::discover::normalize(
            path.strip_prefix(root).unwrap_or(&path),
        ));
        if !dry_run {
            write::apply(
                &path,
                kind,
                &locale,
                separator,
                &additions,
                units_from.as_deref(),
            )?;
        }
    }
    Ok(applied)
}

#[derive(Debug, Clone)]
pub(crate) struct Agent {
    pub(crate) name: String,
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) stdin: bool,
}

const PROMPT_TOKEN: &str = "{prompt}";

const KNOWN: &[(&str, &[&str], bool)] = &[
    ("claude", &["-p", "--output-format", "text"], true),
    ("codex", &["exec", "--skip-git-repo-check", "-"], true),
    ("gemini", &[], true),
    ("cursor-agent", &["-p", "--output-format", "text"], false),
    ("opencode", &["run"], false),
    ("qwen", &[], true),
    ("copilot", &["-p"], false),
    ("amp", &["-x"], false),
];

pub(crate) fn find_on_path(name: &str) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let paths = std::env::var_os("PATH")?;
    let exts: Vec<OsString> = if cfg!(windows) {
        std::env::var_os("PATHEXT").map_or_else(
            || vec![".exe".into(), ".cmd".into(), ".bat".into()],
            |p| p.to_string_lossy().split(';').map(OsString::from).collect(),
        )
    } else {
        vec![OsString::new()]
    };
    std::env::split_paths(&paths).find_map(|dir| {
        exts.iter().find_map(|ext| {
            let mut file = name.to_owned();
            file.push_str(&ext.to_string_lossy().to_ascii_lowercase());
            let path = dir.join(file);
            path.is_file().then_some(path)
        })
    })
}

pub(crate) fn agents(config: &I18nConfig) -> Vec<Agent> {
    let mut found: Vec<Agent> = Vec::new();
    for (name, def) in &config.translate.agents {
        if let Some(agent) = custom(name, def) {
            found.push(agent);
        }
    }
    for (name, args, stdin) in KNOWN {
        if found.iter().any(|a| a.name == *name) {
            continue;
        }
        if let Some(program) = find_on_path(name) {
            found.push(Agent {
                name: (*name).to_owned(),
                program,
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                stdin: *stdin,
            });
        }
    }
    found
}

fn custom(name: &str, def: &AgentDef) -> Option<Agent> {
    let (program, args) = def.command.split_first()?;
    let program = find_on_path(program).unwrap_or_else(|| PathBuf::from(program));
    Some(Agent {
        name: name.to_owned(),
        program,
        args: args.to_vec(),
        stdin: def.stdin || !def.command.iter().any(|a| a.contains(PROMPT_TOKEN)),
    })
}

pub(crate) fn run_agent(agent: &Agent, prompt: &str, root: &Path) -> Result<String> {
    let mut command = Command::new(&agent.program);
    let _ = command.current_dir(root);
    let mut has_placeholder = false;
    for arg in &agent.args {
        if arg.contains(PROMPT_TOKEN) {
            has_placeholder = true;
            let _ = command.arg(arg.replace(PROMPT_TOKEN, prompt));
        } else {
            let _ = command.arg(arg);
        }
    }
    if !agent.stdin && !has_placeholder {
        let _ = command.arg(prompt);
    }
    let _ = command
        .stdin(if agent.stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot start {}", agent.program.display()))?;
    if agent.stdin
        && let Some(mut input) = child.stdin.take()
    {
        input
            .write_all(prompt.as_bytes())
            .with_context(|| format!("cannot send the prompt to {}", agent.name))?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("{} exited with {}", agent.name, output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) fn batches(items: &[Item], size: usize) -> Vec<&[Item]> {
    items.chunks(size.max(1)).collect()
}
