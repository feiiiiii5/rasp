use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use rayon::prelude::*;
use regex::Regex;

use super::message::pattern;

use super::formats::line_at;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Usage {
    pub(crate) key: String,
    pub(crate) dynamic: bool,
    pub(crate) soft: bool,
    pub(crate) unbound: bool,
    pub(crate) alternatives: Vec<String>,
    pub(crate) rel: String,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

const CODE_EXTS: &[&str] = &[
    "js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts", "vue", "svelte", "astro", "dart", "rb",
    "erb", "haml", "slim", "py", "kt", "java", "swift", "m", "mm", "html", "php", "twig",
];

const STRING: &str = r#"(?:'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)"|`((?:[^`\\]|\\.)*)`)"#;

static BINDING: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?:const|let|var)\s+(?:\{{\s*t\s*(?::\s*(\w+))?\s*\}}|(\w+))\s*(?::\s*[^=;]+?)?=\s*(?:await\s+)?(?:useTranslations|getTranslations|useTranslation|getFixedT|useScopedI18n|getScopedI18n)\(\s*(?:\{{[^}}]*namespace\s*:\s*{STRING}[^}}]*\}}|{STRING})?"
    ))
});

static NAMESPACE_ARG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?:useTranslations|getTranslations|useTranslation|getFixedT|useScopedI18n|getScopedI18n)(?:\(\s*|<\s*)(?:\{{[^}}]*namespace\s*:\s*{STRING}[^}}]*\}}|{STRING})"
    ))
});

static LITERAL: LazyLock<Regex> = LazyLock::new(|| pattern(STRING));

static PARAMETER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"[(,]\s*(\w+)\s*(?:\?\s*)?(?::\s*[^,)=]+)?\s*(?:,|\)\s*(?::[^={]+)?(?:=>|\{))")
});

static MEMBER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b[A-Za-z_$][\w$]*(?:\??\.[A-Za-z_$][\w$]*)+"));

static KEYISH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z_$][\w.:-]*$"));

static ATTRS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"\b(?:i18nKey|i18n-key|keypath|v-t|data-i18n|translate)\s*=\s*\{{?\s*{STRING}"
    ))
});

static FORMATJS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?:(?:<FormattedMessage|<Trans)\b[^>]*?\bid\s*=\s*\{{?|(?:formatMessage|defineMessage|\bmsg|\bt)\(\s*\{{[^}}]*?\bid\s*:)\s*{STRING}"
    ))
});

static DART: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?:AppLocalizations\.of\([^)]*\)!?|\bl10n|\bloc|\bS\.of\([^)]*\)|\bS\.current|\bcontext\.l10n|\bAppLocalizations)\??\.(\w+)",
    )
});

static ANDROID: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?:R\.(?:string|plurals|array)\.|@(?:string|plurals|array)/)(\w+)"));

static SWIFT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?:NSLocalizedString\(\s*@?|String\(\s*localized:\s*|LocalizedStringKey\(\s*|LocalizedStringResource\(\s*|\bText\(\s*|\bLabel\(\s*|\bButton\(\s*)"((?:[^"\\]|\\.)*)""#,
    )
});

static GETTEXT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"\b(?:_|gettext|ngettext|pgettext|npgettext|dgettext|__|_n|_x|_e|esc_html__|esc_html_e|esc_attr__)\(\s*{STRING}"
    ))
});

pub(crate) struct Matcher {
    regex: Regex,
    #[cfg(feature = "js")]
    names: std::collections::HashSet<String>,
    #[cfg(feature = "js")]
    segments: Option<std::collections::HashSet<String>>,
}

impl Matcher {
    pub(crate) fn new(extra: &[String]) -> Self {
        let mut functions: Vec<String> =
            DEFAULT_FUNCTIONS.iter().map(|s| (*s).to_owned()).collect();
        functions.extend(extra.iter().cloned());
        functions.sort_by_key(|f| std::cmp::Reverse(f.len()));
        Self {
            regex: call_regex(&functions),
            #[cfg(feature = "js")]
            names: functions.into_iter().collect(),
            #[cfg(feature = "js")]
            segments: None,
        }
    }
}

#[cfg(feature = "js")]
const SCRIPT_EXTS: &[&str] = &["js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts"];

#[cfg(feature = "js")]
fn script_blocks(text: &str) -> Vec<(usize, usize, bool)> {
    let lower = text.to_ascii_lowercase();
    let mut blocks = Vec::new();
    let mut cursor = 0;
    while let Some(open) = lower
        .get(cursor..)
        .and_then(|r| r.find("<script"))
        .map(|i| cursor + i)
    {
        let Some(body) = lower
            .get(open..)
            .and_then(|r| r.find('>'))
            .map(|i| open + i + 1)
        else {
            break;
        };
        let Some(end) = lower
            .get(body..)
            .and_then(|r| r.find("</script"))
            .map(|i| body + i)
        else {
            break;
        };
        let attributes = lower.get(open..body).unwrap_or_default();
        let typescript = attributes.contains("lang=\"ts\"")
            || attributes.contains("lang='ts'")
            || attributes.contains("lang=\"typescript\"");
        blocks.push((body, end, typescript));
        cursor = end;
    }
    blocks
}

#[cfg(feature = "js")]
fn scan_ast(rel: &str, text: &str, matcher: &Matcher, separator: &str) -> Option<Vec<Usage>> {
    use super::ast::{Block, scan_blocks, source_type};
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if SCRIPT_EXTS.contains(&ext) {
        let block = Block {
            offset: 0,
            source: text,
            source_type: source_type(ext)?,
        };
        return scan_blocks(
            rel,
            text,
            &[block],
            separator,
            &matcher.names,
            matcher.segments.as_ref(),
        );
    }
    if !matches!(ext, "vue" | "svelte") {
        return None;
    }
    let ranges = script_blocks(text);
    let blocks: Vec<Block<'_>> = ranges
        .iter()
        .filter_map(|(start, end, typescript)| {
            Some(Block {
                offset: *start,
                source: text.get(*start..*end)?,
                source_type: source_type(if *typescript { "ts" } else { "js" })?,
            })
        })
        .collect();
    let mut found = scan_blocks(
        rel,
        text,
        &blocks,
        separator,
        &matcher.names,
        matcher.segments.as_ref(),
    )?;
    let mut template = text.to_owned();
    for (start, end, _) in &ranges {
        if let Some(slice) = text.get(*start..*end) {
            let blank: String = slice
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' })
                .collect();
            template.replace_range(*start..*end, &blank);
        }
    }
    found.extend(scan_regex(rel, &template, &matcher.regex, separator));
    Some(found)
}

#[cfg(not(feature = "js"))]
fn scan_ast(_: &str, _: &str, _: &Matcher, _: &str) -> Option<Vec<Usage>> {
    None
}

pub(crate) fn scan_file(rel: &str, text: &str, matcher: &Matcher, separator: &str) -> Vec<Usage> {
    scan_ast(rel, text, matcher, separator)
        .unwrap_or_else(|| scan_regex(rel, text, &matcher.regex, separator))
}

fn call_regex(functions: &[String]) -> Regex {
    let names: Vec<String> = functions.iter().map(|f| regex::escape(f)).collect();
    pattern(&format!(
        r"(?:^|[^\w$.])({})(?:\.(?:rich|markup|raw|has))?\(\s*{STRING}",
        names.join("|")
    ))
}

const DEFAULT_FUNCTIONS: &[&str] = &[
    "t",
    "i18n.t",
    "i18next.t",
    "$t",
    "$tc",
    "$te",
    "$tm",
    "$rt",
    "$_",
    "$i18n.t",
    "i18n.global.t",
    "translate",
    "I18n.t",
    "I18n.translate",
    "tr",
    "this.$t",
    "this.t",
    "props.t",
    "this.props.t",
];

fn unescape(raw: &str) -> String {
    raw.replace("\\'", "'")
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
}

fn string_of(captures: &regex::Captures<'_>, first: usize) -> Option<(String, bool, usize)> {
    for (offset, group) in [first, first + 1, first + 2].into_iter().enumerate() {
        if let Some(m) = captures.get(group) {
            let text = m.as_str();
            if offset == 2 && text.contains("${") {
                let prefix = text.split("${").next().unwrap_or("");
                return Some((unescape(prefix), true, m.start()));
            }
            return Some((unescape(text), false, m.start()));
        }
    }
    None
}

fn rails_scope(rel: &str) -> Option<String> {
    let rest = rel.strip_prefix("app/views/")?;
    let without_ext = rest.split('.').next()?;
    Some(
        without_ext
            .split('/')
            .map(|s| s.trim_start_matches('_'))
            .collect::<Vec<_>>()
            .join("."),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one pass per call syntax over the same file text and offsets"
)]
fn scan_regex(rel: &str, text: &str, functions: &Regex, separator: &str) -> Vec<Usage> {
    let mut found = Vec::new();
    let mut push = |key: String,
                    dynamic: bool,
                    soft: bool,
                    unbound: bool,
                    alternatives: Vec<String>,
                    at: usize| {
        if key.is_empty() && !dynamic {
            return;
        }
        let line = line_at(text, at);
        let line_start = text
            .get(..at)
            .and_then(|p| p.rfind('\n'))
            .map_or(0, |i| i + 1);
        let column = text
            .get(line_start..at)
            .map_or(1, |s| s.chars().count() + 1);
        found.push(Usage {
            key,
            dynamic,
            soft,
            unbound,
            alternatives,
            rel: rel.to_owned(),
            line,
            column,
        });
    };
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let mut scopes: Vec<(usize, String, String, bool)> = Vec::new();
    for captures in BINDING.captures_iter(text) {
        let var = captures
            .get(1)
            .or_else(|| captures.get(2))
            .map_or("t", |m| m.as_str())
            .to_owned();
        let (namespace, dynamic_namespace) = string_of(&captures, 3)
            .or_else(|| string_of(&captures, 6))
            .map_or_default(|(ns, dynamic, _)| (ns, dynamic));
        let at = captures.get(0).map_or(0, |m| m.start());
        scopes.push((at, var, namespace, dynamic_namespace));
    }
    let mut shadows: Vec<(usize, String)> = PARAMETER
        .captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| (m.start(), m.as_str().to_owned())))
        .filter(|(_, name)| scopes.iter().any(|(_, var, _, _)| var == name))
        .collect();
    shadows.sort();
    let mut namespaces: Vec<String> = NAMESPACE_ARG
        .captures_iter(text)
        .filter_map(|c| string_of(&c, 1).or_else(|| string_of(&c, 4)))
        .filter(|(ns, dynamic, _)| !dynamic && !ns.is_empty())
        .map(|(ns, _, _)| ns)
        .collect();
    namespaces.sort();
    namespaces.dedup();
    let qualify = |key: &str| -> Vec<String> {
        if key.contains(':') {
            return Vec::new();
        }
        namespaces
            .iter()
            .map(|ns| format!("{ns}{separator}{key}"))
            .collect()
    };
    let scope_for = |at: usize, var: &str| {
        let binding = scopes
            .iter()
            .rev()
            .find(|(start, name, _, _)| *start <= at && name == var)?;
        let shadowed = shadows
            .iter()
            .any(|(start, name)| name == var && *start > binding.0 && *start <= at);
        (!shadowed).then(|| (binding.2.clone(), binding.3))
    };
    let mut extra_names: Vec<String> = scopes.iter().map(|(_, v, _, _)| v.clone()).collect();
    extra_names.sort();
    extra_names.dedup();
    let bound = (!extra_names.is_empty()).then(|| {
        let names: Vec<String> = extra_names.iter().map(|n| regex::escape(n)).collect();
        pattern(&format!(
            r"(?:^|[^\w$.])({})(?:\.(?:rich|markup|raw|has))?\(\s*{STRING}",
            names.join("|")
        ))
    });
    let mut seen_offsets = std::collections::HashSet::new();
    for re in [Some(functions), bound.as_ref()].into_iter().flatten() {
        for captures in re.captures_iter(text) {
            let Some((key, dynamic, at)) = string_of(&captures, 2) else {
                continue;
            };
            if !seen_offsets.insert(at) {
                continue;
            }
            let name = captures.get(1).map_or("", |m| m.as_str());
            let scope = scope_for(at, name);
            if let Some((ns, true)) = &scope {
                push(ns.clone(), true, false, false, Vec::new(), at);
                continue;
            }
            let unbound = scope.is_none() && !key.contains(':');
            let scope = scope.map(|(ns, _)| ns);
            let alternatives = if scope.as_deref().is_none_or(str::is_empty) {
                qualify(&key)
            } else {
                Vec::new()
            };
            let key = match (scope, key.strip_prefix('.')) {
                (_, Some(lazy)) if matches!(ext, "erb" | "haml" | "slim" | "rb") => {
                    rails_scope(rel).map_or_else(
                        || lazy.to_owned(),
                        |scope| format!("{scope}{separator}{lazy}"),
                    )
                }
                (Some(ns), _) if !ns.is_empty() && !key.contains(':') => {
                    format!("{ns}{separator}{key}")
                }
                _ => key,
            };
            push(key, dynamic, false, unbound, alternatives, at);
        }
    }
    for re in [&*ATTRS, &*FORMATJS] {
        for captures in re.captures_iter(text) {
            if let Some((key, dynamic, at)) = string_of(&captures, 1)
                && seen_offsets.insert(at)
            {
                push(key, dynamic, false, false, Vec::new(), at);
            }
        }
    }
    match ext {
        "dart" => {
            for captures in DART.captures_iter(text) {
                if let Some(m) = captures.get(1)
                    && m.as_str() != "of"
                {
                    push(
                        m.as_str().to_owned(),
                        false,
                        false,
                        false,
                        Vec::new(),
                        m.start(),
                    );
                }
            }
        }
        "kt" | "java" | "xml" => {
            for captures in ANDROID.captures_iter(text) {
                if let Some(m) = captures.get(1) {
                    push(
                        m.as_str().to_owned(),
                        false,
                        false,
                        false,
                        Vec::new(),
                        m.start(),
                    );
                }
            }
        }
        "swift" | "m" | "mm" => {
            for captures in SWIFT.captures_iter(text) {
                if let Some(m) = captures.get(1) {
                    push(
                        unescape(m.as_str()),
                        false,
                        false,
                        false,
                        Vec::new(),
                        m.start(),
                    );
                }
            }
        }
        "py" | "php" | "twig" => {
            for captures in GETTEXT.captures_iter(text) {
                if let Some((key, dynamic, at)) = string_of(&captures, 1) {
                    push(key, dynamic, false, false, Vec::new(), at);
                }
            }
        }
        _ => {}
    }
    {
        let mut chains = std::collections::HashSet::new();
        for chain in MEMBER.find_iter(text) {
            let path = chain.as_str().replace("?.", ".");
            if !chains.insert(path.clone()) {
                continue;
            }
            let tails: Vec<String> = path
                .match_indices('.')
                .filter_map(|(at, _)| path.get(at + 1..))
                .map(|tail| tail.replace('.', separator))
                .collect();
            push(
                path.replace('.', separator),
                false,
                true,
                false,
                tails,
                chain.start(),
            );
        }
        let mut regions = vec![(0, text)];
        while let Some((base, region)) = regions.pop() {
            for captures in LITERAL.captures_iter(region) {
                if let Some(template) = captures.get(3).filter(|m| m.as_str().contains("${")) {
                    regions.push((base + template.start(), template.as_str()));
                    let prefix = template.as_str().split("${").next().unwrap_or_default();
                    let at = base + template.start();
                    if prefix.contains(separator)
                        && !seen_offsets.contains(&at)
                        && KEYISH.is_match(prefix.trim_end_matches(['.', '_', '-']))
                    {
                        let alternatives = qualify(prefix);
                        push(unescape(prefix), true, true, true, alternatives, at);
                    }
                    continue;
                }
                let Some((key, dynamic, offset)) = string_of(&captures, 1) else {
                    continue;
                };
                let at = base + offset;
                if dynamic
                    || seen_offsets.contains(&at)
                    || key.len() > 200
                    || !KEYISH.is_match(&key)
                {
                    continue;
                }
                let alternatives = qualify(&key);
                push(key, dynamic, true, true, alternatives, at);
            }
        }
    }
    found
}

pub(crate) fn scanned(path: &Path, rel: &str, include: Option<&globset::GlobSet>) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let is_code = CODE_EXTS.contains(&ext)
        || (ext == "xml"
            && (rel.contains("/layout")
                || rel.ends_with("AndroidManifest.xml")
                || rel.contains("/menu/")
                || rel.contains("/xml/")));
    is_code && include.is_none_or(|include| include.is_match(rel))
}

pub(crate) fn scan(
    files: &[(PathBuf, String)],
    extra_functions: &[String],
    separator: &str,
    include: Option<&globset::GlobSet>,
    segments: Option<std::collections::HashSet<String>>,
    root: Option<&Path>,
) -> Vec<Usage> {
    let mut sorted_segments: Vec<&String> = segments.iter().flatten().collect();
    sorted_segments.sort_unstable();
    let results = root.map(|root| {
        crate::cache::ResultCache::open(
            root,
            "i18n",
            crate::cache::namespace(
                "i18n",
                &[
                    &extra_functions.join("\n"),
                    separator,
                    &format!("{}{sorted_segments:?}", segments.is_some()),
                ],
            ),
        )
    });
    #[cfg_attr(
        not(feature = "js"),
        expect(unused_mut, reason = "segments only filter the AST scan")
    )]
    let mut matcher = Matcher::new(extra_functions);
    #[cfg(feature = "js")]
    {
        matcher.segments = segments;
    }
    #[cfg(not(feature = "js"))]
    drop(segments);
    let mut usages: Vec<Usage> = files
        .par_iter()
        .filter(|(path, rel)| scanned(path, rel, include))
        .flat_map_iter(|(path, rel)| {
            let scan = |bytes: Option<Vec<u8>>| {
                let text = bytes.map_or_else(
                    || {
                        crate::engine::read_bytes(path)
                            .and_then(|bytes| String::from_utf8(bytes).ok())
                    },
                    |bytes| String::from_utf8(bytes).ok(),
                );
                text.map_or_else(Vec::new, |text| scan_file(rel, &text, &matcher, separator))
            };
            results.as_ref().map_or_else(
                || scan(None),
                |results| {
                    results
                        .get_or_compute(path, rel, |bytes| {
                            Some(crate::cache::Computed::keep(scan(Some(bytes?))))
                        })
                        .unwrap_or_default()
                },
            )
        })
        .collect();
    usages.par_sort_by(|a, b| (&a.rel, a.line, a.column).cmp(&(&b.rel, b.line, b.column)));
    usages
}

#[cfg(test)]
mod tests {
    use super::{Matcher, scan_file};

    fn keys(rel: &str, text: &str) -> Vec<(String, bool)> {
        scan_file(rel, text, &Matcher::new(&[]), ".")
            .into_iter()
            .filter(|u| !u.soft)
            .map(|u| (u.key, u.dynamic))
            .collect()
    }

    #[test]
    fn javascript_frameworks() {
        let found = keys(
            "a.tsx",
            "const t = useTranslations('Home');\nt('title'); t.rich('body');\nconst x = `${a}`; i18n.t(\"auth.login\"); t(`menu.${id}`)\n<Trans i18nKey=\"cart.empty\" />\n<FormattedMessage id=\"app.hello\" />",
        );
        assert!(found.contains(&("Home.title".into(), false)), "{found:?}");
        assert!(found.contains(&("Home.body".into(), false)), "{found:?}");
        assert!(found.contains(&("auth.login".into(), false)), "{found:?}");
        assert!(found.contains(&("Home.menu.".into(), true)), "{found:?}");
        assert!(found.contains(&("cart.empty".into(), false)), "{found:?}");
        assert!(found.contains(&("app.hello".into(), false)), "{found:?}");
        let vue = keys(
            "a.vue",
            "<p>{{ $t('nav.home') }}</p><i18n-t keypath=\"nav.about\" />",
        );
        assert!(
            vue.contains(&("nav.home".into(), false)) && vue.contains(&("nav.about".into(), false)),
            "{vue:?}"
        );
        let typed = keys(
            "c.tsx",
            "const t: any = useTranslations(\n'jobs.apply' as any);\nt('name');\nconst x = t('a');\n<section id=\"verdict\">",
        );
        assert!(
            typed.contains(&("jobs.apply.name".into(), false)),
            "{typed:?}"
        );
        assert!(!typed.iter().any(|(k, _)| k == "verdict"), "{typed:?}");
        let shadowed = keys(
            "d.tsx",
            "const t = useTranslations('hero');\nconst labels = (\n\tt: Translator,\n): Labels => ({ a: t('rows.one') });",
        );
        assert!(
            shadowed.contains(&("rows.one".into(), false)),
            "{shadowed:?}"
        );
        let scoped = keys(
            "b.tsx",
            "const t = useTranslations(`plans.${id}`);\nt('title');\nconst u = useTranslations('about.origin');\nconst KEYS = ['p1', 'p2'];\nKEYS.map((k) => u(k));",
        );
        assert!(scoped.contains(&("plans.".into(), true)), "{scoped:?}");
        assert!(!scoped.iter().any(|(k, _)| k == "title"), "{scoped:?}");
        let soft: Vec<_> = scan_file(
            "b.tsx",
            "const u = useTranslations('about.origin');\nconst KEYS = ['p1', 'p2'];\nconst s = `${ctx.t(\"ratio\")}`;",
            &Matcher::new(&[]),
            ".",
        )
        .into_iter()
        .filter(|u| u.soft)
        .collect();
        assert!(
            soft.iter()
                .any(|u| u.key == "p1" && u.alternatives == ["about.origin.p1"]),
            "{soft:?}"
        );
    }

    #[test]
    fn other_ecosystems() {
        let rails = keys(
            "app/views/users/index.html.erb",
            "<%= t('.title') %> <%= t('shared.ok') %>",
        );
        assert!(
            rails.contains(&("users.index.title".into(), false)),
            "{rails:?}"
        );
        let dart = keys(
            "lib/a.dart",
            "Text(AppLocalizations.of(context)!.helloWorld)",
        );
        assert!(dart.contains(&("helloWorld".into(), false)), "{dart:?}");
        let kt = keys("a.kt", "getString(R.string.app_name)");
        assert!(kt.contains(&("app_name".into(), false)), "{kt:?}");
        let swift = keys("a.swift", "Text(\"welcome_title\")");
        assert!(
            swift.contains(&("welcome_title".into(), false)),
            "{swift:?}"
        );
    }
}
