use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow, bail};
use globset::{GlobBuilder, GlobMatcher};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde_json::{Map, Value};

use super::editorconfig::{self, EditorConfig};
use super::node_config::NodeError;
use super::options::{
    ArrowParens, AstroCompressHtml, EmbeddedFormatting, EndOfLine, Expand, ObjectWrap,
    OperatorPosition, Options, Parser, QuoteProps, TrailingComma, WhitespaceSensitivity,
};
use crate::config::FmtConfig;
use crate::deadcode::glob::{self, Glob};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    Script,
    Json,
    Css,
    Html,
    Svelte,
    Markdown,
    Yaml,
    Toml,
    Graphql,
    Python,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Defaults,
    Prettier,
    Oxfmt,
    Biome,
}

const PRETTIER_FILES: &[&str] = &[
    "package.json",
    "package.yaml",
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.json5",
    ".prettierrc.js",
    ".prettierrc.ts",
    ".prettierrc.mjs",
    ".prettierrc.mts",
    ".prettierrc.cjs",
    ".prettierrc.cts",
    "prettier.config.js",
    "prettier.config.ts",
    "prettier.config.mjs",
    "prettier.config.mts",
    "prettier.config.cjs",
    "prettier.config.cts",
    ".prettierrc.toml",
];

const OXFMT_FILES: &[&str] = &[
    ".oxfmtrc.json",
    ".oxfmtrc.jsonc",
    "oxfmt.config.ts",
    "oxfmt.config.mts",
];

const BIOME_FILES: &[&str] = &["biome.json", "biome.jsonc", ".biome.json", ".biome.jsonc"];

pub(crate) fn is_formatter_config(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            PRETTIER_FILES.contains(&name)
                || OXFMT_FILES.contains(&name)
                || BIOME_FILES.contains(&name)
                || name.starts_with(".prettierrc")
                || name.starts_with("prettier.config.")
                || name.rsplit_once('.').is_some_and(|(_, ext)| {
                    matches!(
                        ext,
                        "json"
                            | "json5"
                            | "jsonc"
                            | "yaml"
                            | "yml"
                            | "js"
                            | "cjs"
                            | "mjs"
                            | "ts"
                            | "cts"
                            | "mts"
                    )
                })
        })
}

#[derive(Debug)]
struct Rule {
    negated: bool,
    glob: GlobMatcher,
    base_name: bool,
}

#[derive(Debug)]
struct Matcher {
    dir: PathBuf,
    rules: Vec<Rule>,
    folders: bool,
}

impl Matcher {
    fn new(dir: &Path, patterns: &[(bool, String)], folders: bool) -> Result<Self> {
        let mut rules = Vec::new();
        for (negated, pattern) in patterns {
            let pattern = pattern.trim_start_matches("./");
            let base_name = !folders && !pattern.contains('/');
            let glob = GlobBuilder::new(pattern.trim_end_matches('/'))
                .literal_separator(true)
                .backslash_escape(true)
                .build()
                .with_context(|| format!("invalid glob `{pattern}`"))?
                .compile_matcher();
            rules.push(Rule {
                negated: *negated,
                glob,
                base_name,
            });
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            rules,
            folders,
        })
    }

    fn matches(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.dir) else {
            return false;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
        let mut candidates = vec![rel.clone()];
        if self.folders {
            let mut prefix = String::new();
            let mut parts = rel.split('/').peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_none() {
                    break;
                }
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                candidates.push(prefix.clone());
            }
        }
        let mut state = self.rules.first().is_some_and(|rule| rule.negated);
        for rule in &self.rules {
            let hit = if rule.base_name {
                rule.glob.is_match(&name) || rule.glob.is_match(&rel)
            } else {
                candidates.iter().any(|c| rule.glob.is_match(c))
            };
            if hit {
                state = !rule.negated;
            }
        }
        state
    }
}

#[derive(Debug)]
struct PrettierPattern {
    text: String,
    negated: bool,
    glob: Option<Glob>,
}

impl PrettierPattern {
    fn new(pattern: String) -> Self {
        let body = pattern
            .strip_prefix('!')
            .filter(|body| !body.starts_with('('));
        let glob = body.unwrap_or(&pattern);
        Self {
            negated: body.is_some(),
            glob: glob::compile(glob.strip_prefix("./").unwrap_or(glob)),
            text: pattern,
        }
    }

    fn matches(&self, path: &str, tested: &str) -> bool {
        self.text == path
            || self
                .glob
                .as_ref()
                .is_some_and(|glob| glob.is_match(tested) != self.negated)
    }
}

#[derive(Debug)]
struct PrettierFiles {
    dir: PathBuf,
    files: Vec<PrettierPattern>,
    excluded: Vec<PrettierPattern>,
}

impl PrettierFiles {
    fn matches(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.dir) else {
            return false;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        let any = |patterns: &[PrettierPattern], tested: &str, with_slash: Option<bool>| {
            patterns
                .iter()
                .filter(|pattern| {
                    with_slash.is_none_or(|slash| pattern.text.contains('/') == slash)
                })
                .any(|pattern| pattern.matches(&rel, tested))
        };
        [(name, false), (rel.as_str(), true)]
            .into_iter()
            .any(|(tested, with_slash)| {
                any(&self.files, tested, Some(with_slash)) && !any(&self.excluded, tested, None)
            })
    }
}

#[derive(Debug)]
enum Files {
    Rasp(Matcher),
    Prettier(PrettierFiles),
}

impl Files {
    fn matches(&self, path: &Path) -> bool {
        match self {
            Self::Rasp(matcher) => matcher.matches(path),
            Self::Prettier(files) => files.matches(path),
        }
    }
}

#[derive(Debug)]
struct Layer {
    groups: Option<Vec<Group>>,
    matcher: Option<Files>,
    options: Options,
    enabled: Option<bool>,
}

impl Layer {
    fn applies(&self, path: &Path, group: Group) -> bool {
        self.groups
            .as_ref()
            .is_none_or(|groups| groups.contains(&group))
            && self.matcher.as_ref().is_none_or(|m| m.matches(path))
    }
}

#[derive(Debug)]
pub(crate) struct External {
    origin: Origin,
    path: PathBuf,
    base: Options,
    layers: Vec<Layer>,
    includes: Vec<Matcher>,
    ignores: Option<Gitignore>,
    editorconfig: bool,
}

impl External {
    fn enabled_for(&self, path: &Path, group: Group) -> bool {
        !self.ignores.iter().any(|ignore| ignores(ignore, path))
            && self.includes.iter().all(|m| m.matches(path))
            && self
                .layers
                .iter()
                .filter(|layer| layer.applies(path, group))
                .fold(true, |enabled, layer| layer.enabled.unwrap_or(enabled))
    }

    fn biome_formats(&self, path: &Path, group: Group) -> bool {
        let css_file = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("css"));
        biome_formats(group) && (group != Group::Css || css_file) && self.enabled_for(path, group)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    pub(crate) options: Options,
    pub(crate) skip: bool,
    pub(crate) origin: Origin,
    pub(crate) source: Option<PathBuf>,
}

#[derive(Debug)]
struct RaspLayers {
    global: Options,
    sections: HashMap<Group, Options>,
    overrides: Vec<(Matcher, Options)>,
}

#[derive(Debug)]
pub(crate) enum Discovery {
    Auto,
    Off,
    Fixed(Arc<External>),
}

#[derive(Debug, Clone)]
pub(crate) struct ConfigError {
    pub(crate) path: PathBuf,
    pub(crate) reason: String,
    message: String,
}

impl ConfigError {
    pub(crate) fn new(path: PathBuf, reason: String) -> Self {
        let message = format!("{}: {reason}", path.display());
        Self {
            path,
            reason,
            message,
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

type Found = Result<Option<Arc<External>>, ConfigError>;

fn in_helm_templates(path: &Path) -> bool {
    if path
        .to_str()
        .is_some_and(|path| !path.contains("templates"))
    {
        return false;
    }
    path.ancestors().skip(1).any(|dir| {
        dir.ends_with("templates")
            && dir
                .parent()
                .is_some_and(|chart| chart.join("Chart.yaml").is_file())
    })
}

#[derive(Debug)]
pub(crate) struct Resolver {
    discovery: Discovery,
    rasp: Option<RaspLayers>,
    cache: Mutex<HashMap<PathBuf, Found>>,
    prettier_cache: Mutex<HashMap<PathBuf, Found>>,
    python_sites: Mutex<HashMap<PathBuf, Arc<[PathBuf]>>>,
    editorconfigs: Mutex<HashMap<PathBuf, Arc<[Arc<EditorConfig>]>>>,
    #[cfg(feature = "js")]
    astro_projects: Mutex<HashMap<PathBuf, Option<AstroCompressHtml>>>,
    ignores: Vec<Gitignore>,
    notes: Mutex<BTreeSet<String>>,
    left: Mutex<Option<String>>,
    external: FmtConfig,
}

impl Resolver {
    pub(crate) fn new(
        root: &Path,
        fmt: &FmtConfig,
        discovery: Discovery,
        ignore_paths: &[PathBuf],
    ) -> Result<Self> {
        let mut notes = Vec::new();
        let rasp = if matches!(discovery, Discovery::Off) {
            None
        } else {
            Some(rasp_layers(root, fmt, &mut notes)?)
        };
        let mut ignores = Vec::new();
        let defaults = [root.join(".prettierignore")];
        let paths = if ignore_paths.is_empty() {
            &defaults[..]
        } else {
            ignore_paths
        };
        for path in paths {
            let path = if path.is_absolute() {
                path.clone()
            } else {
                root.join(path)
            };
            if path.is_file() {
                let dir = path.parent().unwrap_or(root);
                let mut builder = GitignoreBuilder::new(dir);
                _ = builder.case_insensitive(true)?;
                if let Some(error) = builder.add(&path) {
                    bail!("invalid ignore file {}: {error}", path.display());
                }
                ignores.push(builder.build()?);
            }
        }
        Ok(Self {
            discovery,
            rasp,
            cache: Mutex::new(HashMap::new()),
            prettier_cache: Mutex::new(HashMap::new()),
            python_sites: Mutex::new(HashMap::new()),
            editorconfigs: Mutex::new(HashMap::new()),
            #[cfg(feature = "js")]
            astro_projects: Mutex::new(HashMap::new()),
            ignores,
            notes: Mutex::new(notes.into_iter().collect()),
            left: Mutex::new(None),
            external: fmt.clone(),
        })
    }

    pub(crate) fn explicit(path: &Path) -> Result<Arc<External>> {
        let mut notes = Vec::new();
        let external = load(path, &mut notes)?
            .with_context(|| format!("{} holds no formatter configuration", path.display()))?;
        Ok(Arc::new(external))
    }

    pub(crate) fn notes(&self) -> Vec<String> {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }

    fn note(&self, more: Vec<String>, origin: &Path) {
        if more.is_empty() {
            return;
        }
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(
                more.into_iter()
                    .map(|note| format!("{}: {note}", origin.display())),
            );
    }

    pub(crate) fn leave(&self, rel: &str, reason: &str) {
        *self.left.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(super::stable::unchecked(reason));
        self.warn(super::stable::left(rel, reason));
    }

    pub(crate) fn unchecked(&self) -> Option<String> {
        self.left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn warn(&self, note: String) {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend([note]);
    }

    pub(crate) fn ignored(&self, path: &Path) -> bool {
        self.ignores.iter().any(|ignore| ignores(ignore, path)) || in_helm_templates(path)
    }

    fn external_for(&self, dir: &Path) -> Found {
        self.find(dir, true)
    }

    fn prettier_for(&self, dir: &Path) -> Found {
        self.find(dir, false)
    }

    fn find(&self, dir: &Path, with_biome: bool) -> Found {
        let cache = if with_biome {
            &self.cache
        } else {
            &self.prettier_cache
        };
        if let Some(found) = cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(dir)
        {
            return found.clone();
        }
        let mut notes = Vec::new();
        let mut found = Ok(None);
        let biome_files: &[&str] = if with_biome { BIOME_FILES } else { &[] };
        for name in OXFMT_FILES.iter().chain(PRETTIER_FILES).chain(biome_files) {
            let candidate = dir.join(name);
            if !candidate.is_file() {
                continue;
            }
            match load(&candidate, &mut notes) {
                Ok(Some(external)) => {
                    found = Ok(Some(Arc::new(external)));
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    found = Err(ConfigError {
                        path: candidate,
                        reason: error
                            .chain()
                            .skip(1)
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(": "),
                        message: format!("{error:#}"),
                    });
                    break;
                }
            }
        }
        self.note(notes, dir);
        let found = match found {
            Ok(None) => dir
                .parent()
                .map_or(Ok(None), |parent| self.find(parent, with_biome)),
            other => other,
        };
        drop(
            cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(dir.to_path_buf(), found.clone()),
        );
        found
    }

    fn editorconfigs(&self, dir: &Path) -> Arc<[Arc<EditorConfig>]> {
        if let Some(found) = self
            .editorconfigs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(dir)
        {
            return Arc::clone(found);
        }
        let own = EditorConfig::read(&dir.join(".editorconfig"));
        let above = dir
            .parent()
            .filter(|_| !own.as_ref().is_some_and(|own| own.root))
            .map_or_default(|parent| self.editorconfigs(parent));
        let found = match own {
            Some(own) => above.iter().cloned().chain([Arc::new(own)]).collect(),
            None => above,
        };
        drop(
            self.editorconfigs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(dir.to_path_buf(), Arc::clone(&found)),
        );
        found
    }

    fn python_site_pages(&self, dir: &Path) -> Arc<[PathBuf]> {
        if let Some(found) = self
            .python_sites
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(dir)
        {
            return Arc::clone(found);
        }
        let pages = site_pages(dir);
        let found = match dir.parent() {
            Some(parent) if pages.is_empty() => self.python_site_pages(parent),
            _ => pages.into(),
        };
        drop(
            self.python_sites
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(dir.to_path_buf(), Arc::clone(&found)),
        );
        found
    }

    #[cfg(feature = "js")]
    fn astro_compress_html(&self, dir: &Path) -> Option<AstroCompressHtml> {
        if let Some(&found) = self
            .astro_projects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(dir)
        {
            return found;
        }
        let found =
            super::astro::compress_html(dir).or_else(|| self.astro_compress_html(dir.parent()?));
        _ = self
            .astro_projects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(dir.to_path_buf(), found);
        found
    }

    pub(crate) const fn external(&self) -> &FmtConfig {
        &self.external
    }

    pub(crate) fn resolve(&self, path: &Path, group: Group) -> Result<Resolved> {
        let mut options = Options::default();
        if group == Group::Python {
            options.print_width = Some(88);
            options.tab_width = Some(4);
        }
        let dir = path.parent().unwrap_or(path);
        #[cfg(feature = "js")]
        if path.extension().is_some_and(|ext| ext == "astro") {
            options.astro_compress_html = self.astro_compress_html(dir);
        }
        let external = match &self.discovery {
            Discovery::Off => None,
            Discovery::Fixed(external) => Some(Arc::clone(external)),
            Discovery::Auto => match self.external_for(dir)? {
                Some(biome)
                    if biome.origin == Origin::Biome && !biome.biome_formats(path, group) =>
                {
                    self.prettier_for(dir)?.or(Some(biome))
                }
                other => other,
            },
        };
        let mut skip = false;
        let mut origin = Origin::Defaults;
        let mut source = None;
        let editorconfig = external.as_ref().map_or_else(
            || !matches!(self.discovery, Discovery::Off),
            |external| external.editorconfig,
        );
        if let Some(external) = external.as_ref().filter(|_| group != Group::Python) {
            origin = external.origin;
            source = Some(external.path.clone());
            options.layer(&external.base);
        }
        if editorconfig {
            let unlimited =
                !matches!(origin, Origin::Biome | Origin::Oxfmt) && group != Group::Python;
            let read = |dir: &Path| EditorConfig::read(&dir.join(".editorconfig")).map(Arc::new);
            let mut above = external
                .iter()
                .flat_map(|external| external.path.ancestors().skip(1));
            let configs = match origin {
                Origin::Biome => above.next().and_then(read).into_iter().collect(),
                Origin::Oxfmt => above.find_map(read).into_iter().collect(),
                Origin::Defaults | Origin::Prettier => self.editorconfigs(dir),
            };
            options.layer(&editorconfig_options(path, &configs, unlimited));
        }
        if let Some(external) = external.as_ref().filter(|_| group != Group::Python) {
            if external.origin == Origin::Biome && !biome_formats(group) {
                skip = true;
            }
            for layer in external
                .layers
                .iter()
                .filter(|layer| layer.applies(path, group))
            {
                options.layer(&layer.options);
            }
            skip |= group == Group::Svelte && options.svelte == Some(false);
            skip |= !external.enabled_for(path, group);
        }
        if let Some(rasp) = &self.rasp {
            options.layer(&rasp.global);
            if let Some(section) = rasp.sections.get(&group) {
                options.layer(section);
            }
            for (matcher, layer) in &rasp.overrides {
                if matcher.matches(path) {
                    options.layer(layer);
                }
            }
        }
        options.python_markdown = group == Group::Markdown
            && self
                .python_site_pages(dir)
                .iter()
                .any(|pages| path.starts_with(pages));
        Ok(Resolved {
            options,
            skip,
            origin,
            source,
        })
    }
}

fn ignores(ignore: &Gitignore, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(ignore.path()) else {
        return false;
    };
    let mut current = ignore.path().to_path_buf();
    let mut parts = rel.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        if ignore.matched(&current, parts.peek().is_some()).is_ignore() {
            return true;
        }
    }
    false
}

fn site_pages(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            let name = name.to_str()?;
            if !name.starts_with("mkdocs") && !name.starts_with("zensical") {
                return None;
            }
            let docs_dir = match super::extension(name).as_str() {
                "yml" | "yaml" => yaml_docs_dir,
                "toml" => toml_docs_dir,
                _ => return None,
            };
            let config = std::fs::read_to_string(dir.join(name)).ok()?;
            Some(dir.join(docs_dir(&config).unwrap_or_else(|| PathBuf::from("docs"))))
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct Site {
    docs_dir: Option<PathBuf>,
}

fn yaml_docs_dir(config: &str) -> Option<PathBuf> {
    serde_yaml_ng::from_str::<Site>(config).ok()?.docs_dir
}

fn toml_docs_dir(config: &str) -> Option<PathBuf> {
    #[derive(serde::Deserialize)]
    struct Zensical {
        project: Option<Site>,
        #[serde(flatten)]
        site: Site,
    }
    let config = toml::from_str::<Zensical>(config).ok()?;
    config.project.unwrap_or(config.site).docs_dir
}

const fn biome_formats(group: Group) -> bool {
    matches!(
        group,
        Group::Script | Group::Json | Group::Css | Group::Graphql | Group::Html | Group::Svelte
    )
}

fn rasp_layers(root: &Path, fmt: &FmtConfig, notes: &mut Vec<String>) -> Result<RaspLayers> {
    let sections = [
        (Group::Python, &fmt.python),
        (Group::Script, &fmt.javascript),
        (Group::Json, &fmt.json),
        (Group::Markdown, &fmt.markdown),
        (Group::Css, &fmt.css),
        (Group::Html, &fmt.html),
        (Group::Svelte, &fmt.html),
        (Group::Yaml, &fmt.yaml),
        (Group::Toml, &fmt.toml),
        (Group::Graphql, &fmt.graphql),
    ]
    .into_iter()
    .map(|(group, table)| (group, Options::from_rasp(table, notes)))
    .collect();
    let mut overrides = Vec::new();
    for entry in &fmt.overrides {
        let patterns = entry
            .files
            .iter()
            .map(|p| (false, p.clone()))
            .chain(entry.exclude_files.iter().map(|p| (true, p.clone())))
            .collect::<Vec<_>>();
        overrides.push((
            Matcher::new(root, &patterns, false)?,
            Options::from_rasp(&entry.options, notes),
        ));
    }
    Ok(RaspLayers {
        global: Options::from_rasp(&fmt.options, notes),
        sections,
        overrides,
    })
}

fn editorconfig_options(path: &Path, configs: &[Arc<EditorConfig>], unlimited: bool) -> Options {
    let found = editorconfig::properties(path, configs.iter().map(AsRef::as_ref));
    let value = |key: &str| found.get(key).map(|value| value.to_ascii_lowercase());
    let style = value("indent_style");
    let mut indent_size = value("indent_size");
    let mut tab_width = value("tab_width");
    if style.as_deref() == Some("tab") && indent_size.is_none() {
        indent_size = Some("tab".to_owned());
    }
    if indent_size.as_deref() == Some("tab") {
        indent_size = tab_width.clone().or(indent_size);
    } else if tab_width.is_none() {
        tab_width.clone_from(&indent_size);
    }
    let use_tabs = match style.as_deref() {
        Some("space") => Some(false),
        Some("tab") => Some(true),
        _ => (indent_size.as_deref() == Some("tab")).then_some(true),
    };
    let columns = |text: Option<String>| text?.parse().ok().filter(|width| *width > 0);
    let spaces = indent_size.filter(|_| use_tabs == Some(false));
    Options {
        use_tabs,
        tab_width: columns(spaces).or_else(|| columns(tab_width)),
        print_width: match value("max_line_length").as_deref() {
            Some("off") => unlimited.then_some(u16::MAX),
            Some(width) => width.parse().ok().filter(|width| *width > 0),
            None => None,
        },
        end_of_line: match value("end_of_line").as_deref() {
            Some("lf") => Some(EndOfLine::Lf),
            Some("crlf") => Some(EndOfLine::Crlf),
            Some("cr") => Some(EndOfLine::Cr),
            _ => None,
        },
        single_quote: match value("quote_type").as_deref() {
            Some("single") => Some(true),
            Some("double") => Some(false),
            _ => None,
        },
        ..Options::default()
    }
}

fn load(path: &Path, notes: &mut Vec<String>) -> Result<Option<External>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let dir = path.parent().unwrap_or(path);
    if BIOME_FILES.contains(&name) {
        let value = read_biome(path, &mut Vec::new())?;
        return biome(path, dir, &value, notes).map(Some);
    }
    if OXFMT_FILES.contains(&name) {
        return oxfmt(path, dir, &read_value(path)?, notes).map(Some);
    }
    let Some(value) = prettier_value(path)? else {
        return Ok(None);
    };
    Ok(Some(prettier(path, dir, &value, notes)))
}

pub(super) fn prettier_value(path: &Path) -> Result<Option<Value>> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let value = if name == "package.json" || name == "package.yaml" {
        let text = crate::engine::read_text(path)?;
        let package: Value = if name == "package.json" {
            serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))?
        } else {
            serde_yaml_ng::from_str(&text).with_context(|| format!("invalid {}", path.display()))?
        };
        match package.get("prettier") {
            Some(value) => value.clone(),
            None => return Ok(None),
        }
    } else {
        read_value(path)?
    };
    Ok(Some(match value {
        Value::String(shared) => external_value(path, &shared)
            .with_context(|| format!("invalid config {}", path.display()))?,
        other => other,
    }))
}

fn read_value(path: &Path) -> Result<Value> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    if matches!(ext, "js" | "cjs" | "mjs" | "ts" | "cts" | "mts") {
        return script_value(path).with_context(|| format!("invalid config {}", path.display()));
    }
    let text = crate::engine::read_text(path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let parsed = match ext {
        "json" if !name.starts_with(".oxfmtrc") => {
            serde_json::from_str(&text).map_err(anyhow::Error::from)
        }
        "json" | "json5" | "jsonc" => json5::from_str(&text).map_err(anyhow::Error::from),
        "yaml" | "yml" => serde_yaml_ng::from_str(&text).map_err(anyhow::Error::from),
        "toml" => toml::from_str(&text).map_err(anyhow::Error::from),
        _ => serde_json::from_str(&text)
            .map_err(anyhow::Error::from)
            .or_else(|_| serde_yaml_ng::from_str(&text).map_err(anyhow::Error::from)),
    };
    parsed.with_context(|| format!("invalid config {}", path.display()))
}

#[cfg(feature = "js")]
fn script_value(path: &Path) -> Result<Value> {
    super::static_config::evaluate(path)
        .or_else(|error| node_value(path, None, &format!("{error:#}")))
}

#[cfg(not(feature = "js"))]
fn script_value(path: &Path) -> Result<Value> {
    node_value(
        path,
        None,
        "this build reads JavaScript configs only through node",
    )
}

#[cfg(feature = "js")]
fn external_value(config: &Path, spec: &str) -> Result<Value> {
    super::static_config::evaluate_external(config, spec)
        .or_else(|error| node_value(config, Some(spec), &format!("{error:#}")))
}

#[cfg(not(feature = "js"))]
fn external_value(config: &Path, spec: &str) -> Result<Value> {
    read_value(&shared_config(config.parent().unwrap_or(config), spec)?)
}

fn node_value(config: &Path, spec: Option<&str>, reason: &str) -> Result<Value> {
    super::node_config::evaluate(config, spec).map_err(|error| match error {
        NodeError::Missing => anyhow!(
            "{reason}, and node is not on PATH to evaluate it the way prettier does; install Node.js or write the config as a plain object"
        ),
        NodeError::Failed(message) => anyhow!("node could not load it: {message}"),
        NodeError::TimedOut(limit) => anyhow!(
            "node was still loading it after {}s, so rasp stopped it; a config must finish loading on its own",
            limit.as_secs()
        ),
    })
}

#[cfg(not(feature = "js"))]
fn shared_config(dir: &Path, name: &str) -> Result<PathBuf> {
    if name.starts_with('.') || Path::new(name).is_absolute() {
        return Ok(dir.join(name));
    }
    for base in dir.ancestors() {
        let package = base.join("node_modules").join(name);
        if package.is_file() {
            return Ok(package);
        }
        if package.is_dir() {
            let manifest = package.join("package.json");
            if let Ok(text) = crate::engine::read_text(&manifest)
                && let Ok(json) = serde_json::from_str::<Value>(&text)
            {
                let entry = json
                    .pointer("/exports/./default")
                    .or_else(|| json.pointer("/exports/."))
                    .or_else(|| json.get("exports"))
                    .or_else(|| json.get("main"))
                    .and_then(Value::as_str);
                if let Some(entry) = entry {
                    return Ok(package.join(entry));
                }
            }
            for index in ["index.json", "index.js", "index.cjs", "index.mjs"] {
                if package.join(index).is_file() {
                    return Ok(package.join(index));
                }
            }
        }
    }
    bail!("shared config `{name}` was not found in node_modules")
}

fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

const fn parser_group(parser: Parser) -> Group {
    match parser {
        Parser::Babel | Parser::Typescript => Group::Script,
        Parser::Json | Parser::Json5 | Parser::Jsonc | Parser::JsonStringify => Group::Json,
        Parser::Css | Parser::Scss | Parser::Less => Group::Css,
        Parser::Markdown | Parser::Mdx => Group::Markdown,
        Parser::Yaml => Group::Yaml,
        Parser::Graphql => Group::Graphql,
        Parser::Html
        | Parser::Vue
        | Parser::Angular
        | Parser::Lwc
        | Parser::Glimmer
        | Parser::Astro => Group::Html,
        Parser::Svelte => Group::Svelte,
    }
}

fn override_layers(
    dir: &Path,
    map: &Map<String, Value>,
    notes: &mut Vec<String>,
    read: fn(&Map<String, Value>, &mut Vec<String>) -> Options,
) -> Vec<Layer> {
    let empty = Map::new();
    let mut layers = Vec::new();
    if let Some(Value::Array(overrides)) = map.get("overrides") {
        for entry in overrides {
            let patterns = |key| {
                strings(entry.get(key))
                    .into_iter()
                    .map(PrettierPattern::new)
                    .collect()
            };
            let options = entry
                .get("options")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            layers.push(Layer {
                groups: None,
                matcher: Some(Files::Prettier(PrettierFiles {
                    dir: dir.to_path_buf(),
                    files: patterns("files"),
                    excluded: patterns("excludeFiles"),
                })),
                options: read(options, notes),
                enabled: None,
            });
        }
    }
    layers
}

fn prettier(path: &Path, dir: &Path, value: &Value, notes: &mut Vec<String>) -> External {
    let empty = Map::new();
    let map = value.as_object().unwrap_or(&empty);
    let mut layers = override_layers(dir, map, notes, Options::from_json);
    let mut options = Options::from_json(map, notes);
    let whole_project = options.parser.take().map(|parser| Layer {
        groups: Some(vec![parser_group(parser)]),
        matcher: None,
        options: Options {
            parser: Some(parser),
            ..Options::default()
        },
        enabled: None,
    });
    let base = Layer {
        groups: None,
        matcher: None,
        options,
        enabled: None,
    };
    drop(layers.splice(..0, std::iter::once(base).chain(whole_project)));
    External {
        origin: Origin::Prettier,
        path: path.to_path_buf(),
        base: Options::default(),
        layers,
        includes: Vec::new(),
        ignores: None,
        editorconfig: true,
    }
}

fn oxfmt(path: &Path, dir: &Path, value: &Value, notes: &mut Vec<String>) -> Result<External> {
    let empty = Map::new();
    let map = value.as_object().unwrap_or(&empty);
    let mut ignores = GitignoreBuilder::new(dir);
    for pattern in strings(map.get("ignorePatterns")) {
        _ = ignores
            .add_line(None, &pattern)
            .with_context(|| format!("invalid config {}", path.display()))?;
    }
    let mut layers = vec![Layer {
        groups: None,
        matcher: None,
        options: oxfmt_options(map, notes),
        enabled: None,
    }];
    layers.extend(override_layers(dir, map, notes, oxfmt_options));
    Ok(External {
        origin: Origin::Oxfmt,
        path: path.to_path_buf(),
        base: Options {
            oxfmt: Some(true),
            svelte: Some(false),
            print_width: Some(100),
            ..Options::default()
        },
        layers,
        includes: Vec::new(),
        ignores: Some(ignores.build()?),
        editorconfig: true,
    })
}

const PRETTIER_ONLY: &[&str] = &[
    "experimentalTernaries",
    "insertPragma",
    "parser",
    "requirePragma",
];

const OXFMT_SWITCHES: &[&str] = &["sortImports", "sortPackageJson", "sortTailwindcss", "jsdoc"];

fn oxfmt_options(map: &Map<String, Value>, notes: &mut Vec<String>) -> Options {
    let mut rest = Map::new();
    let mut svelte = None;
    for (key, value) in map {
        match (key.as_str(), value) {
            ("svelte", Value::Bool(false)) => svelte = Some(false),
            ("svelte", value) => {
                svelte = Some(true);
                let indent = value.get("indentScriptAndStyle");
                if indent.is_some() || value.is_boolean() {
                    let indent = indent.cloned().unwrap_or(Value::Bool(true));
                    drop(rest.insert("svelteIndentScriptAndStyle".to_owned(), indent));
                }
                nested_notes("svelte", value, "indentScriptAndStyle", notes);
            }
            ("astro", Value::Bool(false))
            | ("insertFinalNewline", Value::Bool(true))
            | ("ignorePatterns", _) => {}
            ("astro", value) => {
                let compress = value.get("compressHTML");
                if compress.is_some() || value.is_boolean() {
                    let compress = compress.cloned().unwrap_or_else(|| "jsx".into());
                    drop(rest.insert("astroCompressHTML".to_owned(), compress));
                }
                nested_notes("astro", value, "compressHTML", notes);
            }
            (key, Value::Bool(false)) if OXFMT_SWITCHES.contains(&key) => {}
            (key, _) if PRETTIER_ONLY.contains(&key) => {
                notes.push(format!(
                    "option `{key}` is not an oxfmt option and was ignored"
                ));
            }
            _ => drop(rest.insert(key.clone(), value.clone())),
        }
    }
    Options {
        svelte,
        ..Options::from_json(&rest, notes)
    }
}

fn nested_notes(section: &str, value: &Value, known: &str, notes: &mut Vec<String>) {
    let keys = value.as_object().into_iter().flat_map(Map::keys);
    notes.extend(
        keys.filter(|key| *key != known)
            .map(|key| format!("option `{section}.{key}` is not supported and was ignored")),
    );
}

fn read_biome(path: &Path, seen: &mut Vec<PathBuf>) -> Result<Value> {
    if seen.contains(&path.to_path_buf()) {
        bail!("biome config {} extends itself", path.display());
    }
    seen.push(path.to_path_buf());
    let text = crate::engine::read_text(path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let mut value: Value =
        json5::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    let dir = path.parent().unwrap_or(path);
    let mut merged = Value::Object(Map::new());
    for parent in strings(value.get("extends")) {
        let parent_path = if parent == "//" {
            dir.ancestors()
                .skip(1)
                .flat_map(|d| BIOME_FILES.iter().map(move |n| d.join(n)))
                .find(|p| p.is_file())
        } else {
            Some(dir.join(&parent)).filter(|p| p.is_file())
        };
        if let Some(parent_path) = parent_path {
            deep_merge(&mut merged, read_biome(&parent_path, seen)?);
        }
    }
    if let Some(object) = value.as_object_mut() {
        drop(object.remove("extends"));
    }
    deep_merge(&mut merged, value);
    Ok(merged)
}

fn deep_merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Object(base), Value::Object(over)) => {
            for (key, value) in over {
                deep_merge(base.entry(key).or_insert(Value::Null), value);
            }
        }
        (slot, value) => *slot = value,
    }
}

fn biome_options(
    section: Option<&Value>,
    json: bool,
    notes: &mut Vec<String>,
) -> (Options, Option<bool>) {
    let mut options = Options::default();
    let Some(map) = section.and_then(Value::as_object) else {
        return (options, None);
    };
    let text = |key: &str| map.get(key).and_then(Value::as_str);
    let flag = |key: &str| map.get(key).and_then(Value::as_bool);
    let number = |key: &str| map.get(key).and_then(Value::as_u64);
    for key in map.keys() {
        match key.as_str() {
            "enabled" | "includes" | "include" | "ignore" | "useEditorconfig"
            | "formatWithErrors" => {}
            "indentStyle" => options.use_tabs = text(key).map(|v| v == "tab"),
            "indentWidth" | "indentSize" => {
                options.tab_width = number(key).and_then(|v| u8::try_from(v).ok());
            }
            "lineWidth" => options.print_width = number(key).and_then(|v| u16::try_from(v).ok()),
            "lineEnding" => {
                options.end_of_line = match text(key) {
                    Some("crlf") => Some(EndOfLine::Crlf),
                    Some("cr") => Some(EndOfLine::Cr),
                    Some("auto") => Some(EndOfLine::Auto),
                    _ => Some(EndOfLine::Lf),
                };
            }
            "bracketSpacing" => options.bracket_spacing = flag(key),
            "bracketSameLine" => options.bracket_same_line = flag(key),
            "attributePosition" => {
                options.single_attribute_per_line = Some(text(key) == Some("multiline"));
            }
            "expand" => match text(key) {
                Some("never") => {
                    options.expand = Some(Expand::Never);
                    options.object_wrap = Some(ObjectWrap::Collapse);
                }
                Some("always") => options.expand = Some(Expand::Always),
                _ => {
                    options.expand = Some(Expand::Auto);
                    options.object_wrap = Some(ObjectWrap::Preserve);
                }
            },
            "quoteStyle" => options.single_quote = text(key).map(|v| v == "single"),
            "jsxQuoteStyle" => options.jsx_single_quote = text(key).map(|v| v == "single"),
            "quoteProperties" => {
                options.quote_props = match text(key) {
                    Some("preserve") => Some(QuoteProps::Preserve),
                    _ => Some(QuoteProps::AsNeeded),
                };
            }
            "trailingCommas" | "trailingComma" => {
                options.trailing_comma = match text(key) {
                    Some("none") => Some(TrailingComma::None),
                    Some("es5") => Some(TrailingComma::Es5),
                    _ => Some(TrailingComma::All),
                };
                if json && text(key) == Some("all") {
                    notes.push("biome option `json.formatter.trailingCommas: all` only applies to .jsonc and .json5 files".to_owned());
                }
            }
            "semicolons" => options.semi = text(key).map(|v| v == "always"),
            "arrowParentheses" => {
                options.arrow_parens = match text(key) {
                    Some("asNeeded") => Some(ArrowParens::Avoid),
                    _ => Some(ArrowParens::Always),
                };
            }
            "operatorLinebreak" => {
                options.experimental_operator_position = match text(key) {
                    Some("before") => Some(OperatorPosition::Start),
                    _ => Some(OperatorPosition::End),
                };
            }
            "whitespaceSensitivity" => {
                options.html_whitespace_sensitivity = match text(key) {
                    Some("strict") => Some(WhitespaceSensitivity::Strict),
                    Some("ignore") => Some(WhitespaceSensitivity::Ignore),
                    _ => Some(WhitespaceSensitivity::Css),
                };
            }
            "indentScriptAndStyle" => {
                options.vue_indent_script_and_style = flag(key);
                options.svelte_indent_script_and_style = flag(key);
            }
            other => notes.push(format!(
                "biome formatter option `{other}` is not supported and was ignored"
            )),
        }
    }
    (options, flag("enabled"))
}

fn biome_patterns(map: Option<&Value>) -> Option<Vec<(bool, String)>> {
    let map = map?.as_object()?;
    let mut patterns = Vec::new();
    if let Some(includes) = map.get("includes") {
        for pattern in strings(Some(includes)) {
            match pattern.strip_prefix('!') {
                Some(rest) => patterns.push((true, rest.trim_start_matches('!').to_owned())),
                None => patterns.push((false, pattern)),
            }
        }
    }
    let include = strings(map.get("include"));
    let ignore = strings(map.get("ignore"));
    if !include.is_empty() || !ignore.is_empty() {
        if include.is_empty() {
            patterns.push((false, "**".to_owned()));
        }
        patterns.extend(include.into_iter().map(|p| (false, p)));
        patterns.extend(ignore.into_iter().map(|p| (true, p)));
    }
    (!patterns.is_empty()).then_some(patterns)
}

const BIOME_SECTIONS: &[(&str, &[Group])] = &[
    ("javascript", &[Group::Script]),
    ("json", &[Group::Json]),
    ("css", &[Group::Css]),
    ("graphql", &[Group::Graphql]),
    ("html", &[Group::Html, Group::Svelte]),
];

fn biome_layers(
    entry: &Map<String, Value>,
    matcher: Option<&(PathBuf, Vec<(bool, String)>)>,
    layers: &mut Vec<Layer>,
    notes: &mut Vec<String>,
) -> Result<()> {
    let build = |matcher: Option<&(PathBuf, Vec<(bool, String)>)>| {
        matcher
            .map(|(dir, patterns)| Matcher::new(dir, patterns, true).map(Files::Rasp))
            .transpose()
    };
    let (options, enabled) = biome_options(entry.get("formatter"), false, notes);
    layers.push(Layer {
        groups: None,
        matcher: build(matcher)?,
        options,
        enabled,
    });
    for (section, groups) in BIOME_SECTIONS {
        let formatter = entry.get(*section).and_then(|s| s.get("formatter"));
        let (mut options, mut enabled) = biome_options(formatter, *section == "json", notes);
        let parser = entry.get(*section).and_then(|s| s.get("parser"));
        let flag = |key: &str| parser.and_then(|p| p.get(key)).and_then(Value::as_bool);
        match *section {
            "javascript" => {
                options.parameter_decorators = flag("unsafeParameterDecoratorsEnabled");
            }
            "json" => {
                options.json_comments = flag("allowComments");
                options.json_trailing_commas = flag("allowTrailingCommas");
            }
            "css" => {
                options.css_modules = flag("cssModules");
                options.css_tailwind = flag("tailwindDirectives");
            }
            _ => {}
        }
        if *section == "html" && matcher.is_none() && enabled.is_none() {
            enabled = Some(false);
        }
        layers.push(Layer {
            groups: Some(groups.to_vec()),
            matcher: build(matcher)?,
            options,
            enabled,
        });
    }
    Ok(())
}

fn biome(path: &Path, dir: &Path, value: &Value, notes: &mut Vec<String>) -> Result<External> {
    let empty = Map::new();
    let root = value.as_object().unwrap_or(&empty);
    let mut layers = vec![Layer {
        groups: Some(vec![Group::Json]),
        matcher: None,
        options: Options {
            trailing_comma: Some(TrailingComma::None),
            ..Options::default()
        },
        enabled: None,
    }];
    biome_layers(root, None, &mut layers, notes)?;
    if let Some(Value::Array(overrides)) = root.get("overrides") {
        for entry in overrides {
            let Some(entry) = entry.as_object() else {
                continue;
            };
            let patterns = biome_patterns(Some(&Value::Object(entry.clone())))
                .unwrap_or_else(|| vec![(false, "**".to_owned())]);
            biome_layers(
                entry,
                Some(&(dir.to_path_buf(), patterns)),
                &mut layers,
                notes,
            )?;
        }
    }
    let mut includes = Vec::new();
    for section in [root.get("files"), root.get("formatter")] {
        if let Some(patterns) = biome_patterns(section) {
            includes.push(Matcher::new(dir, &patterns, true)?);
        }
    }
    let editorconfig = root
        .get("formatter")
        .and_then(|f| f.get("useEditorconfig"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    Ok(External {
        origin: Origin::Biome,
        path: path.to_path_buf(),
        base: Options {
            biome: Some(true),
            use_tabs: Some(true),
            embedded_language_formatting: Some(EmbeddedFormatting::Off),
            ..Options::default()
        },
        layers,
        includes,
        ignores: None,
        editorconfig,
    })
}
