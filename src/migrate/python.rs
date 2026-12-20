use std::path::PathBuf;

use anyhow::{Context as _, Result};
use indexmap::IndexMap;
use toml_edit::{DocumentMut, Value};

use super::toml_doc::{self, Set};
use super::{Files, Removal, Source, ini};

const BLACK_WIDTH: i64 = 88;

#[derive(Debug, Clone)]
enum Raw {
    Toml(toml::Value),
    Ini(String),
}

impl Raw {
    fn text(&self) -> Option<String> {
        match self {
            Self::Toml(toml::Value::String(text)) | Self::Ini(text) => Some(text.trim().to_owned()),
            Self::Toml(_) => None,
        }
    }

    fn flag(&self) -> Option<bool> {
        match self {
            Self::Toml(value) => value.as_bool(),
            Self::Ini(text) => ini::flag(text),
        }
    }

    fn int(&self) -> Option<i64> {
        match self {
            Self::Toml(value) => value.as_integer(),
            Self::Ini(text) => text.trim().parse().ok(),
        }
    }

    fn list(&self) -> Option<Vec<String>> {
        match self {
            Self::Toml(toml::Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect(),
            Self::Toml(toml::Value::String(text)) | Self::Ini(text) => Some(ini::list(text)),
            Self::Toml(_) => None,
        }
    }

    fn shown(&self) -> String {
        match self {
            Self::Toml(value) => value.to_string(),
            Self::Ini(text) => text.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }
}

type Settings = IndexMap<String, Raw>;

struct Writer {
    path: PathBuf,
    name: String,
    prefix: Vec<&'static str>,
    doc: DocumentMut,
}

impl Writer {
    fn open(files: &Files) -> Result<Self> {
        let pyproject = files.path("pyproject.toml");
        let found = [".ruff.toml", "ruff.toml"]
            .into_iter()
            .find(|name| files.has(name));
        let (name, prefix) = match found {
            Some(name) => (name, Vec::new()),
            None if files.has("pyproject.toml") => ("pyproject.toml", vec!["tool", "ruff"]),
            None => ("ruff.toml", Vec::new()),
        };
        let path = if name == "pyproject.toml" {
            pyproject
        } else {
            files.path(name)
        };
        let text = files.read(&path)?.unwrap_or_default();
        let doc = text
            .parse()
            .with_context(|| format!("invalid TOML in {name}"))?;
        Ok(Self {
            path,
            name: name.to_owned(),
            prefix,
            doc,
        })
    }

    fn full(&self, section: &[&'static str]) -> Vec<&'static str> {
        self.prefix.iter().chain(section).copied().collect()
    }

    fn label(section: &[&str], key: &str, value: &Value) -> String {
        let mut shown = value.clone();
        shown.decor_mut().clear();
        let mut path: Vec<String> = section.iter().map(|part| (*part).to_owned()).collect();
        path.push(toml_edit::Key::new(key).display_repr().into_owned());
        format!("{} = {}", path.join("."), shown.to_string().trim())
    }

    fn set(&mut self, source: &mut Source, section: &[&'static str], key: &str, value: Value) {
        let label = Self::label(section, key, &value);
        let path = self.full(section);
        match toml_doc::set(&mut self.doc, &path, key, value) {
            Set::Added | Set::Same => source.imported(label),
            Set::Conflict(existing) => source.lost(
                label,
                format!("{} already sets it to {existing}", self.name),
            ),
        }
    }

    fn extend(
        &mut self,
        source: &mut Source,
        section: &[&'static str],
        key: &str,
        items: &[String],
    ) {
        let path = self.full(section);
        let mut merged: Vec<String> = toml_doc::get(&self.doc, &path, key)
            .and_then(toml_edit::Item::as_array)
            .map_or_default(|array| {
                array
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            });
        for item in items {
            if !merged.contains(item) {
                merged.push(item.clone());
            }
        }
        let label = Self::label(section, key, &toml_doc::strings(items.iter().cloned()));
        toml_doc::put(&mut self.doc, &path, key, toml_doc::strings(merged));
        source.imported(label);
    }

    fn integer(&self, section: &[&'static str], key: &str) -> Option<i64> {
        toml_doc::get(&self.doc, &self.full(section), key).and_then(toml_edit::Item::as_integer)
    }

    fn finish(self, files: &mut Files) {
        let text = self.doc.to_string();
        let before = files.read(&self.path).ok().flatten().unwrap_or_default();
        if text != before {
            files.write(self.path, text);
        }
    }
}

fn table_settings(table: &toml::Table, order: &[String]) -> Settings {
    let mut keys: Vec<&String> = table.keys().collect();
    keys.sort_by_key(|key| order.iter().position(|ordered| ordered == *key));
    keys.into_iter()
        .map(|key| {
            (
                key.replace('_', "-"),
                Raw::Toml(table[key.as_str()].clone()),
            )
        })
        .collect()
}

fn ini_settings(section: ini::Section) -> Settings {
    section
        .into_iter()
        .map(|(key, value)| (key, Raw::Ini(value)))
        .collect()
}

fn pyproject_table(files: &Files, name: &str) -> Result<Option<Settings>> {
    let Some(text) = files.read(&files.path("pyproject.toml"))? else {
        return Ok(None);
    };
    let table: toml::Table = text.parse().context("invalid TOML in pyproject.toml")?;
    let Some(found) = table
        .get("tool")
        .and_then(|tool| tool.get(name))
        .and_then(toml::Value::as_table)
    else {
        return Ok(None);
    };
    let doc: DocumentMut = text.parse().context("invalid TOML in pyproject.toml")?;
    let order: Vec<String> = toml_doc::get(&doc, &["tool"], name)
        .and_then(toml_edit::Item::as_table_like)
        .map_or_default(|table| table.iter().map(|(key, _)| key.to_owned()).collect());
    Ok(Some(table_settings(found, &order)))
}

fn ini_file(files: &Files, file: &str, names: &[&str]) -> Result<Option<(String, Settings)>> {
    let Some(text) = files.read(&files.path(file))? else {
        return Ok(None);
    };
    let found = ini::section(&text, names).with_context(|| format!("invalid {file}"))?;
    Ok(found.map(|(name, section)| (name, ini_settings(section))))
}

pub(crate) fn exclude_globs(pattern: &str) -> Option<Vec<String>> {
    let compact: String = if pattern.contains('\n') {
        pattern
            .lines()
            .map(|line| line.split('#').next().unwrap_or_default())
            .collect::<String>()
            .split_whitespace()
            .collect()
    } else {
        pattern.trim().to_owned()
    };
    let mut body = compact.as_str();
    body = body.strip_prefix('^').unwrap_or(body);
    body = body.strip_suffix('$').unwrap_or(body);
    body = body.strip_prefix('/').unwrap_or(body);
    body = body.strip_suffix('/').unwrap_or(body);
    let inner = body
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(body);
    let mut globs = Vec::new();
    for alternative in inner.split('|') {
        let alternative = alternative.trim_matches('/');
        let plain = alternative.replace("\\.", ".").replace("\\-", "-");
        if plain.is_empty()
            || !plain
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
        {
            return None;
        }
        globs.push(plain);
    }
    Some(globs)
}

fn black(files: &Files, writer: &mut Writer, sources: &mut Vec<Source>) -> Result<()> {
    let Some(table) = pyproject_table(files, "black")? else {
        return Ok(());
    };
    let mut source = Source::new("[tool.black] in pyproject.toml", writer.name.clone());
    source.removal = Some(Removal::Table(
        files.path("pyproject.toml"),
        vec!["tool", "black"],
    ));
    for (key, raw) in table {
        let shown = format!("{key} = {}", raw.shown());
        match key.as_str() {
            "line-length" => match raw.int() {
                Some(width) => writer.set(&mut source, &[], "line-length", width.into()),
                None => source.lost(shown, "not a number"),
            },
            "target-version" => {
                let oldest = raw.list().and_then(|versions| {
                    versions
                        .into_iter()
                        .filter_map(|version| {
                            let minor = version.strip_prefix("py3")?.parse::<u32>().ok()?;
                            Some((minor, version))
                        })
                        .min()
                });
                match oldest {
                    Some((_, version)) => {
                        writer.set(&mut source, &[], "target-version", version.into());
                    }
                    None => source.lost(shown, "no Python 3 version ruff can target"),
                }
            }
            "skip-string-normalization" => match raw.flag() {
                Some(true) => {
                    writer.set(&mut source, &["format"], "quote-style", "preserve".into());
                }
                Some(false) => source.imported(format!("{shown} (ruff's default)")),
                None => source.lost(shown, "not true or false"),
            },
            "skip-magic-trailing-comma" | "preview" => match raw.flag() {
                Some(value) => writer.set(&mut source, &["format"], &key, value.into()),
                None => source.lost(shown, "not true or false"),
            },
            "exclude" | "extend-exclude" | "force-exclude" => {
                match raw.text().as_deref().and_then(exclude_globs) {
                    Some(globs) => {
                        writer.extend(&mut source, &[], "extend-exclude", &globs);
                        if key == "force-exclude" {
                            writer.set(&mut source, &[], "force-exclude", true.into());
                        }
                    }
                    None => source.lost(
                        shown,
                        "a regular expression with no glob equivalent; list the paths in extend-exclude",
                    ),
                }
            }
            "include" if raw.text().as_deref() == Some(r"(\.pyi?|\.ipynb)$") => {
                source.imported(format!("{shown} (ruff's default)"));
            }
            "include" => source.lost(shown, "ruff picks files with globs in include"),
            "required-version" | "workers" | "color" | "quiet" | "verbose" | "check" | "diff"
            | "fast" | "code" | "line-ranges" => {
                source.dropped(shown, "a command-line option, not a formatting setting");
            }
            _ => source.lost(shown, "ruff's formatter has no equivalent"),
        }
    }
    sources.push(source);
    Ok(())
}

fn section_name(name: &str) -> Option<&'static str> {
    match name.to_ascii_uppercase().as_str() {
        "FUTURE" => Some("future"),
        "STDLIB" => Some("standard-library"),
        "THIRDPARTY" => Some("third-party"),
        "FIRSTPARTY" => Some("first-party"),
        "LOCALFOLDER" => Some("local-folder"),
        _ => None,
    }
}

fn isort_config(files: &Files) -> Result<Option<(String, Settings, Removal)>> {
    if let Some((name, settings)) = ini_file(files, ".isort.cfg", &["settings", "isort"])? {
        return Ok(Some((
            ".isort.cfg".to_owned(),
            settings,
            Removal::IniSection(files.path(".isort.cfg"), name),
        )));
    }
    if let Some(table) = pyproject_table(files, "isort")? {
        return Ok(Some((
            "[tool.isort] in pyproject.toml".to_owned(),
            table,
            Removal::Table(files.path("pyproject.toml"), vec!["tool", "isort"]),
        )));
    }
    for file in ["setup.cfg", "tox.ini"] {
        if let Some((name, settings)) = ini_file(files, file, &["isort", "tool:isort"])? {
            return Ok(Some((
                format!("[{name}] in {file}"),
                settings,
                Removal::IniSection(files.path(file), name),
            )));
        }
    }
    Ok(None)
}

const ISORT_FLAGS: &[&str] = &[
    "force-single-line",
    "force-sort-within-sections",
    "case-sensitive",
    "combine-as-imports",
    "force-wrap-aliases",
    "split-on-trailing-comma",
    "order-by-type",
    "from-first",
    "length-sort",
    "length-sort-straight",
    "no-sections",
];

const ISORT_LISTS: &[&str] = &[
    "known-first-party",
    "known-third-party",
    "known-local-folder",
    "extra-standard-library",
    "force-to-top",
    "single-line-exclusions",
    "forced-separate",
    "classes",
    "constants",
    "variables",
];

fn black_style(key: &str, raw: &Raw) -> Option<bool> {
    match key {
        "multi-line-output" => raw.int().map(|mode| mode == 3).or_else(|| {
            raw.text()
                .map(|text| matches!(text.as_str(), "3" | "VERTICAL_HANGING_INDENT"))
        }),
        "include-trailing-comma" | "use-parentheses" | "ensure-newline-before-comments" => {
            raw.flag()
        }
        "force-grid-wrap" => raw.int().map(|value| value == 0),
        _ => None,
    }
}

fn isort(files: &Files, writer: &mut Writer, sources: &mut Vec<Source>, width: i64) -> Result<()> {
    let Some((name, settings, removal)) = isort_config(files)? else {
        return Ok(());
    };
    let mut source = Source::new(name, writer.name.clone());
    source.removal = Some(removal);
    let section: &[&'static str] = &["lint", "isort"];
    for (key, raw) in settings {
        let shown = format!("{key} = {}", raw.shown());
        if ISORT_FLAGS.contains(&key.as_str()) {
            match raw.flag() {
                Some(value) => writer.set(&mut source, section, &key, value.into()),
                None => source.lost(shown, "not true or false"),
            }
            continue;
        }
        if ISORT_LISTS.contains(&key.as_str()) {
            match raw.list() {
                Some(items) => writer.set(&mut source, section, &key, toml_doc::strings(items)),
                None => source.lost(shown, "not a list"),
            }
            continue;
        }
        if let Some(compatible) = black_style(&key, &raw) {
            if compatible {
                source.dropped(shown, "ruff already wraps imports this way");
            } else {
                source.lost(shown, "ruff wraps imports only in Black's style");
            }
            continue;
        }
        match key.as_str() {
            "profile" if raw.text().as_deref() == Some("black") => {
                source.dropped(shown, "ruff sorts imports the way the black profile does");
            }
            "profile" => source.lost(
                shown,
                "ruff has no isort profiles; set the profile's options one by one",
            ),
            "line-length" | "line-width" if raw.int() == Some(width) => {
                source.dropped(shown, "ruff wraps imports at line-length");
            }
            "line-length" | "line-width" => source.lost(
                shown,
                format!("ruff wraps imports at line-length, which is {width}"),
            ),
            "lines-after-imports" | "lines-between-types" => match raw.int() {
                Some(value) => writer.set(&mut source, section, &key, value.into()),
                None => source.lost(shown, "not a number"),
            },
            "no-lines-before" | "sections" => {
                let names = raw.list().unwrap_or_default();
                let mapped: Option<Vec<&str>> =
                    names.iter().map(|name| section_name(name)).collect();
                let ruff_key = if key == "sections" {
                    "section-order"
                } else {
                    "no-lines-before"
                };
                match mapped {
                    Some(mapped) => writer.set(&mut source, section, ruff_key, toml_doc::strings(mapped)),
                    None => source.lost(shown, "custom sections are not imported; set [tool.ruff.lint.isort.sections] by hand"),
                }
            }
            "default-section" => match raw.text().as_deref().and_then(section_name) {
                Some(name) => writer.set(&mut source, section, "default-section", name.into()),
                None => source.lost(shown, "not one of isort's standard sections"),
            },
            "add-imports" => match raw.list() {
                Some(items) => writer.set(
                    &mut source,
                    section,
                    "required-imports",
                    toml_doc::strings(items),
                ),
                None => source.lost(shown, "not a list"),
            },
            "reverse-relative" => match raw.flag() {
                Some(true) => writer.set(
                    &mut source,
                    section,
                    "relative-imports-order",
                    "closest-to-furthest".into(),
                ),
                Some(false) => source.imported(format!("{shown} (ruff's default)")),
                None => source.lost(shown, "not true or false"),
            },
            "src-paths" => match raw.list() {
                Some(items) => writer.set(&mut source, &[], "src", toml_doc::strings(items)),
                None => source.lost(shown, "not a list"),
            },
            _ => source.lost(shown, "ruff's import sorting has no equivalent"),
        }
    }
    sources.push(source);
    Ok(())
}

fn flake8_config(files: &Files) -> Result<Option<(String, Settings, Removal)>> {
    for file in ["setup.cfg", "tox.ini", ".flake8"] {
        if let Some((name, settings)) = ini_file(files, file, &["flake8"])? {
            let label = if file == ".flake8" {
                file.to_owned()
            } else {
                format!("[flake8] in {file}")
            };
            return Ok(Some((
                label,
                settings,
                Removal::IniSection(files.path(file), name),
            )));
        }
    }
    Ok(None)
}

fn codes(source: &mut Source, key: &str, value: &Raw, ignoring: bool) -> Vec<String> {
    let mut kept = Vec::new();
    for code in value.list().unwrap_or_default() {
        match crate::python::ruff_code(&code) {
            Some(found) => {
                if !ignoring && found.stable == 0 {
                    source.lost(
                        format!("{key} {code}"),
                        "ruff has it only as a preview rule; set preview = true to run it",
                    );
                } else if !ignoring && found.stable < found.all {
                    source.dropped(
                        format!("{key} {code}"),
                        format!(
                            "{} of its {} ruff rules are preview rules; set preview = true to run them",
                            found.all - found.stable,
                            found.all
                        ),
                    );
                }
                if !kept.contains(&found.code) {
                    kept.push(found.code);
                }
            }
            None if ignoring => source.dropped(
                format!("{key} {code}"),
                "ruff has no such rule, so there is nothing to ignore",
            ),
            None => source.lost(format!("{key} {code}"), "ruff does not implement it"),
        }
    }
    kept
}

fn per_file_ignores(text: &str) -> IndexMap<String, Vec<String>> {
    let mut map: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut current: Option<String> = None;
    for token in text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|token| !token.is_empty())
    {
        let code = match token.rsplit_once(':') {
            Some((pattern, code)) => {
                current = Some(pattern.to_owned());
                code
            }
            None => token,
        };
        if let Some(pattern) = &current
            && !code.is_empty()
        {
            map.entry(pattern.clone())
                .or_default()
                .push(code.to_owned());
        }
    }
    map
}

const QUOTES: &[&str] = &["inline-quotes", "multiline-quotes", "docstring-quotes"];

fn quote(value: &str) -> Option<&'static str> {
    match value.trim() {
        "'" | "single" => Some("single"),
        "\"" | "double" => Some("double"),
        _ => None,
    }
}

fn flake8_setting(
    writer: &mut Writer,
    source: &mut Source,
    key: &str,
    raw: &Raw,
    has_black: bool,
    ignored: &mut Vec<String>,
) {
    let lint: &[&'static str] = &["lint"];
    let shown = format!("{key} = {}", raw.shown());
    match key {
        "max-line-length" => match raw.int() {
            Some(width) => {
                let formatter = writer.integer(&[], "line-length");
                if has_black || formatter.is_some() {
                    let formatter = formatter.unwrap_or(BLACK_WIDTH);
                    if width == formatter {
                        source.imported(format!("{shown} (the same as line-length)"));
                    } else {
                        writer.set(
                            source,
                            &["lint", "pycodestyle"],
                            "max-line-length",
                            width.into(),
                        );
                    }
                } else {
                    writer.set(source, &[], "line-length", width.into());
                }
            }
            None => source.lost(shown, "not a number"),
        },
        "max-doc-length" => match raw.int() {
            Some(width) => writer.set(
                source,
                &["lint", "pycodestyle"],
                "max-doc-length",
                width.into(),
            ),
            None => source.lost(shown, "not a number"),
        },
        "select" | "extend-select" | "enable-extensions" | "extend-default-select" => {
            let kept = codes(source, key, raw, false);
            let ruff_key = if key == "select" {
                "select"
            } else {
                "extend-select"
            };
            if ruff_key == "extend-select" {
                writer.extend(source, lint, ruff_key, &kept);
            } else {
                writer.set(source, lint, ruff_key, toml_doc::strings(kept));
            }
        }
        "ignore" | "extend-ignore" => ignored.extend(codes(source, key, raw, true)),
        "per-file-ignores" => {
            for (pattern, list) in per_file_ignores(&raw.text().unwrap_or_default()) {
                let kept = codes(
                    source,
                    &format!("per-file-ignores {pattern}"),
                    &Raw::Ini(list.join(",")),
                    true,
                );
                writer.set(
                    source,
                    &["lint", "per-file-ignores"],
                    &pattern,
                    toml_doc::strings(kept),
                );
            }
        }
        "exclude" | "extend-exclude" => {
            let globs = raw.list().unwrap_or_default();
            writer.extend(source, &[], "extend-exclude", &globs);
        }
        "max-complexity" => match raw.int() {
            Some(value) => writer.set(source, &["lint", "mccabe"], "max-complexity", value.into()),
            None => source.lost(shown, "not a number"),
        },
        "docstring-convention" => match raw.text().as_deref() {
            Some(convention @ ("pep257" | "numpy" | "google")) => {
                writer.set(
                    source,
                    &["lint", "pydocstyle"],
                    "convention",
                    convention.into(),
                );
            }
            _ => source.lost(shown, "ruff's pydocstyle supports pep257, numpy and google"),
        },
        quotes if QUOTES.contains(&quotes) => match raw.text().as_deref().and_then(quote) {
            Some(style) => writer.set(source, &["lint", "flake8-quotes"], quotes, style.into()),
            None => source.lost(shown, "not single or double"),
        },
        "avoid-escape" => match raw.flag() {
            Some(value) => writer.set(
                source,
                &["lint", "flake8-quotes"],
                "avoid-escape",
                value.into(),
            ),
            None => source.lost(shown, "not true or false"),
        },
        "application-import-names" => match raw.list() {
            Some(items) => writer.set(
                source,
                &["lint", "isort"],
                "known-first-party",
                toml_doc::strings(items),
            ),
            None => source.lost(shown, "not a list"),
        },
        "builtins" => match raw.list() {
            Some(items) => writer.set(source, &[], "builtins", toml_doc::strings(items)),
            None => source.lost(shown, "not a list"),
        },
        "count" | "statistics" | "show-source" | "format" | "jobs" | "verbose" | "quiet"
        | "color" | "output-file" | "tee" | "benchmark" | "exit-zero" | "require-plugins" => {
            source.dropped(shown, "an output or run option, not a lint setting");
        }
        "filename" if raw.text().as_deref() == Some("*.py") => {
            source.imported(format!("{shown} (ruff's default)"));
        }
        _ => source.lost(shown, "ruff has no equivalent"),
    }
}

fn flake8(
    files: &Files,
    writer: &mut Writer,
    sources: &mut Vec<Source>,
    has_black: bool,
) -> Result<()> {
    let Some((name, settings, removal)) = flake8_config(files)? else {
        return Ok(());
    };
    let mut source = Source::new(name, writer.name.clone());
    source.removal = Some(removal);
    let lint: &[&'static str] = &["lint"];
    let mut ignored = Vec::new();
    if !settings.contains_key("select") {
        let mut defaults = vec!["E", "F", "W"];
        if settings.contains_key("max-complexity") {
            defaults.push("C90");
        }
        let kept = codes(
            &mut source,
            "default select",
            &Raw::Ini(defaults.join(",")),
            false,
        );
        writer.set(&mut source, lint, "select", toml_doc::strings(kept));
    }
    for (key, raw) in &settings {
        flake8_setting(writer, &mut source, key, raw, has_black, &mut ignored);
    }
    if !ignored.is_empty() {
        writer.set(&mut source, lint, "ignore", toml_doc::strings(ignored));
    }
    sources.push(source);
    Ok(())
}

pub(crate) fn import(files: &mut Files, sources: &mut Vec<Source>) -> Result<()> {
    let has_black = pyproject_table(files, "black")?.is_some();
    let has_isort = isort_config(files)?.is_some();
    let has_flake8 = flake8_config(files)?.is_some();
    if !has_black && !has_isort && !has_flake8 {
        return Ok(());
    }
    let mut writer = Writer::open(files)?;
    black(files, &mut writer, sources)?;
    flake8(files, &mut writer, sources, has_black)?;
    let width = writer.integer(&[], "line-length").unwrap_or(BLACK_WIDTH);
    isort(files, &mut writer, sources, width)?;
    writer.finish(files);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{exclude_globs, per_file_ignores, quote};

    #[test]
    fn turns_simple_black_excludes_into_globs() {
        assert_eq!(
            exclude_globs("/(\n  \\.eggs  # eggs\n  | build\n  | migrations/generated\n)/\n")
                .unwrap(),
            [".eggs", "build", "migrations/generated"]
        );
        assert_eq!(exclude_globs("^/docs/").unwrap(), ["docs"]);
        assert!(exclude_globs(".*_pb2\\.py").is_none());
    }

    #[test]
    fn reads_flake8_per_file_ignores_in_both_layouts() {
        let map =
            per_file_ignores("\n__init__.py:F401\ntests/*:S101,D\nsetup.py:E501 docs/conf.py:E402");
        assert_eq!(map["__init__.py"], ["F401"]);
        assert_eq!(map["tests/*"], ["S101", "D"]);
        assert_eq!(map["setup.py"], ["E501"]);
        assert_eq!(map["docs/conf.py"], ["E402"]);
    }

    #[test]
    fn maps_quote_settings() {
        assert_eq!(quote("'"), Some("single"));
        assert_eq!(quote("\""), Some("double"));
        assert_eq!(quote("double"), Some("double"));
        assert_eq!(quote("both"), None);
    }
}
