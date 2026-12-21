use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use regex::Regex;

use super::config::I18nConfig;
use super::formats::Kind;
use super::plural::is_locale;

pub(crate) const LOCALE_TOKEN: &str = "{locale}";
pub(crate) const NAMESPACE_TOKEN: &str = "{namespace}";

pub(crate) const SOURCE_MARKER: &str = "\u{0}source";
pub(crate) const TEMPLATE_MARKER: &str = "template";

const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "vendor",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".svelte-kit",
    "target",
    "Pods",
    "coverage",
    "compiled-lang",
    ".dart_tool",
    "out",
    "__tests__",
    "__fixtures__",
    "__mocks__",
    "fixtures",
    ".git",
    "bower_components",
    ".turbo",
    ".output",
    "storybook-static",
];

const I18N_DIRS: &[&str] = &[
    "locales",
    "locale",
    "i18n",
    "l10n",
    "lang",
    "langs",
    "language",
    "languages",
    "messages",
    "translations",
    "translation",
    "intl",
    "LC_MESSAGES",
    "dictionaries",
    "dictionary",
];

#[derive(Debug, Clone)]
pub(crate) struct LocaleFile {
    pub(crate) path: PathBuf,
    pub(crate) rel: String,
    pub(crate) locale: Option<String>,
    pub(crate) namespace: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Bundle {
    pub(crate) template: String,
    pub(crate) kind: Kind,
    pub(crate) framework: Option<&'static str>,
    pub(crate) files: Vec<LocaleFile>,
    pub(crate) source_file: Option<String>,
}

impl Bundle {
    pub(crate) fn expected_path(&self, locale: &str, namespace: &str) -> String {
        let locale = if self.kind == Kind::Android {
            android_qualifier(locale)
        } else {
            locale.to_owned()
        };
        self.template
            .replace(LOCALE_TOKEN, &locale)
            .replace(NAMESPACE_TOKEN, namespace)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Project {
    pub(crate) bundles: Vec<Bundle>,
    pub(crate) files: Vec<(PathBuf, String)>,
    pub(crate) source_hint: Option<String>,
}

#[derive(Debug, Clone)]
struct Candidate {
    template: String,
    locale: Option<String>,
    namespace: String,
    strong: bool,
}

pub(crate) fn normalize(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn split_ext(name: &str) -> (&str, &str) {
    name.rsplit_once('.')
        .map_or((name, ""), |(stem, ext)| (stem, ext))
}

fn android_locale(dir: &str) -> Option<String> {
    if dir == "values" {
        return Some(SOURCE_MARKER.to_owned());
    }
    let qualifier = dir.strip_prefix("values-")?;
    if let Some(bcp) = qualifier.strip_prefix("b+") {
        let code = bcp.replace('+', "-");
        return is_locale(&code).then_some(code);
    }
    let mut parts = qualifier.split('-');
    let lang = parts.next()?;
    let region = parts
        .next()
        .and_then(|r| r.strip_prefix('r'))
        .filter(|r| r.len() == 2);
    let code = region.map_or_else(|| lang.to_owned(), |r| format!("{lang}-{r}"));
    is_locale(&code).then_some(code)
}

pub(crate) fn android_qualifier(locale: &str) -> String {
    if locale == SOURCE_MARKER {
        return "values".to_owned();
    }
    let parts: Vec<&str> = locale.split(['-', '_']).collect();
    match parts.as_slice() {
        [lang] => format!("values-{lang}"),
        [lang, region] if region.len() == 2 => {
            format!("values-{lang}-r{}", region.to_ascii_uppercase())
        }
        _ => format!("values-b+{}", parts.join("+")),
    }
}

fn locale_suffix(stem: &str) -> Option<(String, String, char)> {
    let mut best: Option<(String, String, char)> = None;
    for (at, c) in stem.char_indices() {
        if !matches!(c, '_' | '.' | '-') {
            continue;
        }
        let prefix = stem.get(..at)?;
        let suffix = stem.get(at + 1..)?;
        if is_locale(suffix) && !prefix.is_empty() {
            let longer = best.as_ref().is_none_or(|b| suffix.len() > b.1.len());
            if longer {
                best = Some((prefix.to_owned(), suffix.to_owned(), c));
            }
        }
    }
    best
}

fn classify(rel: &str, kind: Kind) -> Option<Candidate> {
    let segments: Vec<&str> = rel.split('/').collect();
    let (name, dirs) = segments.split_last()?;
    let (stem, ext) = split_ext(name);
    let i18n_dir = dirs
        .iter()
        .any(|d| I18N_DIRS.iter().any(|i| d.eq_ignore_ascii_case(i)));
    let inherent = !matches!(kind, Kind::Json | Kind::Yaml);
    let dir_path = dirs.join("/");
    let join = |dir: &str, file: &str| {
        if dir.is_empty() {
            file.to_owned()
        } else {
            format!("{dir}/{file}")
        }
    };
    match kind {
        Kind::Xcstrings => {
            return Some(Candidate {
                template: rel.to_owned(),
                locale: None,
                namespace: stem.to_owned(),
                strong: true,
            });
        }
        Kind::Xliff => {
            let (template, namespace) = match locale_suffix(stem) {
                Some((prefix, _, sep)) => (
                    join(&dir_path, &format!("{prefix}{sep}{{locale}}.{ext}")),
                    prefix,
                ),
                None => (rel.to_owned(), stem.to_owned()),
            };
            return Some(Candidate {
                template,
                locale: None,
                namespace,
                strong: true,
            });
        }
        Kind::Android => {
            let (dir, parents) = dirs.split_last()?;
            let locale = android_locale(dir)?;
            let template = join(&parents.join("/"), &format!("{{locale}}/{name}"));
            return Some(Candidate {
                template,
                locale: Some(locale),
                namespace: stem.to_owned(),
                strong: true,
            });
        }
        _ => {}
    }
    if kind == Kind::Po && ext.eq_ignore_ascii_case("pot") {
        return Some(Candidate {
            template: join(&dir_path, name),
            locale: Some(TEMPLATE_MARKER.to_owned()),
            namespace: stem.to_owned(),
            strong: true,
        });
    }
    if let Some(index) = dirs.iter().rposition(|d| {
        Path::new(d)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lproj"))
    }) {
        let dir = dirs.get(index)?;
        let code = dir.trim_end_matches(".lproj");
        let locale = if code == "Base" {
            SOURCE_MARKER.to_owned()
        } else if is_locale(code) {
            code.to_owned()
        } else {
            return None;
        };
        let mut parts: Vec<String> = segments.iter().map(|s| (*s).to_owned()).collect();
        *parts.get_mut(index)? = format!("{LOCALE_TOKEN}.lproj");
        return Some(Candidate {
            template: parts.join("/"),
            locale: Some(locale),
            namespace: stem.to_owned(),
            strong: true,
        });
    }
    if is_locale(stem) {
        return Some(Candidate {
            template: join(&dir_path, &format!("{{locale}}.{ext}")),
            locale: Some(stem.to_owned()),
            namespace: String::new(),
            strong: inherent || i18n_dir,
        });
    }
    if let Some((prefix, locale, sep)) = locale_suffix(stem) {
        return Some(Candidate {
            template: join(&dir_path, &format!("{prefix}{sep}{{locale}}.{ext}")),
            locale: Some(locale),
            namespace: prefix,
            strong: inherent || i18n_dir,
        });
    }
    let index = dirs.iter().rposition(|d| is_locale(d))?;
    let locale = (*dirs.get(index)?).to_owned();
    let rest = segments.get(index + 1..)?.join("/");
    let namespace = split_ext(&rest).0.to_owned();
    let mut parts: Vec<String> = segments.iter().map(|s| (*s).to_owned()).collect();
    LOCALE_TOKEN.clone_into(parts.get_mut(index)?);
    let template_dir = parts.get(..=index)?.join("/");
    Some(Candidate {
        template: format!("{template_dir}/{{namespace}}.{ext}"),
        locale: Some(locale),
        namespace,
        strong: inherent || i18n_dir,
    })
}

fn configured(templates: &[String]) -> Result<Vec<(Regex, String)>> {
    templates
        .iter()
        .map(|template| {
            let mut pattern = String::from("^");
            let mut rest = template.trim_start_matches("./");
            while !rest.is_empty() {
                if let Some(after) = rest.strip_prefix(LOCALE_TOKEN) {
                    pattern.push_str("(?P<locale>[A-Za-z]{2,3}(?:[-_][A-Za-z0-9]{2,4})*)");
                    rest = after;
                } else if let Some(after) = rest.strip_prefix(NAMESPACE_TOKEN) {
                    pattern.push_str("(?P<namespace>.+?)");
                    rest = after;
                } else if let Some(after) = rest.strip_prefix("**/") {
                    pattern.push_str("(?:.*/)?");
                    rest = after;
                } else if let Some(after) = rest.strip_prefix('*') {
                    pattern.push_str("[^/]*");
                    rest = after;
                } else {
                    let c = rest.chars().next().unwrap_or(' ');
                    pattern.push_str(&regex::escape(&c.to_string()));
                    rest = rest.get(c.len_utf8()..).unwrap_or("");
                }
            }
            pattern.push('$');
            Ok((
                Regex::new(&pattern)
                    .with_context(|| format!("bad i18n path template `{template}`"))?,
                template.trim_start_matches("./").to_owned(),
            ))
        })
        .collect()
}

fn walk(root: &Path, excluded: &globset::GlobSet) -> Vec<(PathBuf, String)> {
    let mut builder = ignore::WalkBuilder::new(root);
    _ = builder
        .hidden(false)
        .git_ignore(true)
        .require_git(false)
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            !(entry.file_type().is_some_and(|t| t.is_dir())
                && SKIPPED_DIRS.contains(&name.as_ref()))
        });
    let found = std::sync::Mutex::new(Vec::new());
    builder.build_parallel().run(|| {
        let found = &found;
        Box::new(move |entry| {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    crate::skipped::walk_error(&error);
                    return ignore::WalkState::Continue;
                }
            };
            if entry.file_type().is_some_and(|t| !t.is_dir())
                && entry.file_name() != super::split::ORDER_FILE
            {
                let path = entry.into_path();
                if let Some(rel) = path.strip_prefix(root).ok().map(normalize)
                    && !excluded.is_match(&rel)
                    && let Ok(mut found) = found.lock()
                {
                    found.push((path, rel));
                }
            }
            ignore::WalkState::Continue
        })
    });
    let mut out = found.into_inner().unwrap_or_default();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

pub(crate) fn code_files(
    root: &Path,
    config: &crate::config::Config,
) -> Result<Vec<(PathBuf, String)>> {
    let mut patterns = config.files.exclude.clone();
    patterns.extend(config.i18n.exclude.iter().cloned());
    let excluded = crate::config::globset(&patterns)?;
    Ok(walk(root, &excluded))
}

fn has_android_strings(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "strings.xml")
        || std::fs::read_to_string(path)
            .is_ok_and(|t| t.contains("<string") || t.contains("<plurals"))
}

pub(crate) fn discover(root: &Path, config: &crate::config::Config) -> Result<Project> {
    let i18n = &config.i18n;
    let files = code_files(root, config)?;
    let templates = configured(&i18n.paths)?;
    let mut groups: Groups = BTreeMap::new();
    for (path, rel) in &files {
        let Some(kind) = Kind::from_path(path) else {
            continue;
        };
        let candidate = if templates.is_empty() {
            match classify(rel, kind) {
                Some(c) => c,
                None => continue,
            }
        } else {
            let Some((captures, template)) = templates
                .iter()
                .find_map(|(re, t)| re.captures(rel).map(|c| (c, t)))
            else {
                continue;
            };
            let locale = captures.name("locale").map(|m| m.as_str().to_owned());
            let namespace = captures
                .name("namespace")
                .map_or_else(String::new, |m| m.as_str().to_owned());
            let locale = if kind.multi_locale() {
                None
            } else {
                locale.or_else(|| Some(SOURCE_MARKER.to_owned()))
            };
            Candidate {
                template: template.clone(),
                locale,
                namespace,
                strong: true,
            }
        };
        if kind == Kind::Android && !has_android_strings(path) {
            continue;
        }
        let group = groups
            .entry((candidate.template.clone(), kind))
            .or_default();
        group.0 |= candidate.strong;
        group.1.push(LocaleFile {
            path: path.clone(),
            rel: rel.clone(),
            locale: candidate.locale,
            namespace: candidate.namespace,
        });
    }
    let sources = if templates.is_empty() {
        pair_xliff_sources(&mut groups)
    } else {
        BTreeMap::new()
    };
    let frameworks = frameworks(root);
    let source_hint = source_hint(root, &files);
    let bundles = groups
        .into_iter()
        .filter(|(_, (strong, files))| {
            let locales: BTreeSet<_> = files.iter().filter_map(|f| f.locale.as_deref()).collect();
            *strong || locales.len() >= 2
        })
        .filter(|(_, (_, files))| {
            i18n.locales.is_empty()
                || files.iter().any(|f| f.locale.is_none())
                || files.iter().filter_map(|f| f.locale.as_deref()).any(|l| {
                    l == SOURCE_MARKER
                        || l == TEMPLATE_MARKER
                        || i18n.locales.iter().any(|c| c == l)
                        || i18n.source.as_deref() == Some(l)
                })
        })
        .map(|((template, kind), (_, files))| {
            let framework = framework_for(kind, &template, &frameworks);
            Bundle {
                source_file: sources.get(&template).cloned(),
                template,
                kind,
                framework,
                files,
            }
        })
        .collect();
    Ok(Project {
        bundles,
        files,
        source_hint,
    })
}

type Groups = BTreeMap<(String, Kind), (bool, Vec<LocaleFile>)>;

fn pair_xliff_sources(groups: &mut Groups) -> BTreeMap<String, String> {
    let lone: Vec<String> = groups
        .iter()
        .filter(|((template, kind), (_, files))| {
            *kind == Kind::Xliff && files.len() == 1 && files.iter().all(|f| f.rel == *template)
        })
        .map(|((template, _), _)| template.clone())
        .collect();
    let mut sources = BTreeMap::new();
    for rel in lone {
        let (stem, ext) = split_ext(&rel);
        let Some(paired) = ['.', '_', '-']
            .iter()
            .map(|sep| format!("{stem}{sep}{LOCALE_TOKEN}.{ext}"))
            .find(|template| groups.contains_key(&(template.clone(), Kind::Xliff)))
        else {
            continue;
        };
        let Some((_, mut source)) = groups.remove(&(rel.clone(), Kind::Xliff)) else {
            continue;
        };
        if let Some((_, files)) = groups.get_mut(&(paired.clone(), Kind::Xliff)) {
            files.append(&mut source);
            drop(sources.insert(paired, rel));
        }
    }
    sources
}

fn framework_for(kind: Kind, template: &str, frameworks: &[&'static str]) -> Option<&'static str> {
    match kind {
        Kind::Android => return Some("android"),
        Kind::Strings | Kind::Xcstrings => return Some("ios"),
        Kind::Arb => return Some("flutter"),
        _ => {}
    }
    if kind == Kind::Yaml && template.starts_with("config/locales") && frameworks.contains(&"rails")
    {
        return Some("rails");
    }
    if kind == Kind::Po && frameworks.contains(&"lingui") {
        return Some("lingui");
    }
    frameworks.iter().copied().find(|f| {
        !matches!(*f, "rails" | "flutter" | "lingui") || (*f == "lingui" && kind == Kind::Json)
    })
}

pub(crate) fn frameworks(root: &Path) -> Vec<&'static str> {
    let mut found = Vec::new();
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
    let package = read("package.json");
    let deps = [
        ("\"next-intl\"", "next-intl"),
        ("\"@lingui/", "lingui"),
        ("\"vue-i18n\"", "vue-i18n"),
        ("\"@nuxtjs/i18n\"", "vue-i18n"),
        ("\"react-intl\"", "formatjs"),
        ("\"@formatjs/", "formatjs"),
        ("\"svelte-i18n\"", "svelte-i18n"),
        ("\"next-i18next\"", "i18next"),
        ("\"react-i18next\"", "i18next"),
        ("\"i18next\"", "i18next"),
    ];
    for (needle, name) in deps {
        if package.contains(needle) && !found.contains(&name) {
            found.push(name);
        }
    }
    if read("pubspec.yaml").contains("flutter_localizations") || root.join("l10n.yaml").is_file() {
        found.push("flutter");
    }
    if read("Gemfile").contains("rails") {
        found.push("rails");
    }
    found
}

fn source_hint(root: &Path, files: &[(PathBuf, String)]) -> Option<String> {
    let patterns = [
        r#"template-arb-file:\s*['"]?[A-Za-z]*_([A-Za-z_]+)\.arb"#,
        r#"sourceLocale['"]?\s*[:=]\s*['"]([A-Za-z_-]+)['"]"#,
        r#"defaultLocale['"]?\s*[:=]\s*['"]([A-Za-z_-]+)['"]"#,
        r#"fallbackLng['"]?\s*[:=]\s*\[?\s*['"]([A-Za-z_-]+)['"]"#,
        r#"fallbackLocale['"]?\s*[:=]\s*['"]([A-Za-z_-]+)['"]"#,
        r"default_locale\s*=\s*:([A-Za-z_]+)",
    ];
    let regexes: Vec<Regex> = patterns.iter().filter_map(|p| Regex::new(p).ok()).collect();
    let names = [
        "l10n.yaml",
        "lingui.config.js",
        "lingui.config.ts",
        "lingui.config.mjs",
        ".linguirc",
        "i18n.ts",
        "i18n.js",
        "i18n.config.ts",
        "i18n.config.js",
        "next-i18next.config.js",
        "next-i18next.config.mjs",
        "next.config.js",
        "next.config.mjs",
        "next.config.ts",
        "nuxt.config.ts",
        "routing.ts",
        "request.ts",
        "config/application.rb",
        "middleware.ts",
        "i18n/index.ts",
        "i18n/index.js",
    ];
    for (path, rel) in files {
        let matched = names
            .iter()
            .any(|n| rel == n || rel.ends_with(&format!("/{n}")));
        if !matched || rel.split('/').count() > 4 {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for re in &regexes {
            if let Some(code) = re.captures(&text).and_then(|c| c.get(1)) {
                let code = code.as_str().to_owned();
                if is_locale(&code) {
                    return Some(code);
                }
            }
        }
    }
    let _ = root;
    None
}

pub(crate) fn resolve_source(
    bundle: &Bundle,
    config: &I18nConfig,
    hint: Option<&str>,
    doc_source: Option<&str>,
    counts: &BTreeMap<String, usize>,
) -> String {
    if bundle
        .files
        .iter()
        .any(|f| f.locale.as_deref() == Some(TEMPLATE_MARKER))
    {
        return TEMPLATE_MARKER.to_owned();
    }
    if bundle
        .files
        .iter()
        .any(|f| f.locale.as_deref() == Some(SOURCE_MARKER))
    {
        return SOURCE_MARKER.to_owned();
    }
    let present = |code: &str| {
        counts
            .keys()
            .find(|k| {
                k.replace('_', "-")
                    .eq_ignore_ascii_case(&code.replace('_', "-"))
            })
            .cloned()
    };
    if let Some(source) = config.source.as_deref().and_then(present) {
        return source;
    }
    if let Some(source) = doc_source.and_then(present) {
        return source;
    }
    if let Some(source) = hint.and_then(present) {
        return source;
    }
    for code in ["en", "en-US", "en_US", "en-GB", "en_GB"] {
        if let Some(found) = present(code) {
            return found;
        }
    }
    counts
        .iter()
        .max_by_key(|(locale, count)| (**count, std::cmp::Reverse((*locale).clone())))
        .map_or_default(|(l, _)| l.clone())
}

#[cfg(test)]
mod tests {
    use super::{Kind, android_qualifier, classify};

    fn c(rel: &str, kind: Kind) -> (String, Option<String>, String, bool) {
        let c = classify(rel, kind).unwrap();
        (c.template, c.locale, c.namespace, c.strong)
    }

    #[test]
    fn layouts() {
        assert_eq!(
            c("messages/en.json", Kind::Json),
            (
                "messages/{locale}.json".into(),
                Some("en".into()),
                String::new(),
                true
            ),
            "next-intl"
        );
        assert_eq!(
            c("public/locales/pt-BR/common.json", Kind::Json).0,
            "public/locales/{locale}/{namespace}.json",
            "i18next"
        );
        assert_eq!(
            c("public/locales/pt-BR/common.json", Kind::Json).2,
            "common",
            "ns"
        );
        assert_eq!(
            c("lib/l10n/app_pt_BR.arb", Kind::Arb).1,
            Some("pt_BR".into()),
            "flutter"
        );
        assert_eq!(
            c("config/locales/devise.fr.yml", Kind::Yaml).0,
            "config/locales/devise.{locale}.yml",
            "rails"
        );
        assert_eq!(
            c("src/locales/fr/messages.po", Kind::Po).1,
            Some("fr".into()),
            "lingui"
        );
        assert_eq!(
            c("app/src/main/res/values-pt-rBR/strings.xml", Kind::Android).1,
            Some("pt-BR".into()),
            "android"
        );
        assert_eq!(
            c("Sources/fr.lproj/Localizable.strings", Kind::Strings).0,
            "Sources/{locale}.lproj/Localizable.strings",
            "ios"
        );
        assert!(!c("src/data/fr.json", Kind::Json).3, "weak");
        assert!(
            classify("src/ui/button.json", Kind::Json).is_none(),
            "not a locale"
        );
        assert_eq!(android_qualifier("pt-BR"), "values-pt-rBR", "qualifier");
    }
}
