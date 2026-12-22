use std::path::{Path, PathBuf};

use anyhow::Result;
use globset::{Glob, GlobSet, GlobSetBuilder};
use rayon::prelude::*;
use scraper::{ElementRef, Html};

use super::config::{Bytes, StaticConfig};
use super::markup;
use super::serve::below;
use crate::diagnostic::{Diagnostic, Severity};

pub(crate) const RULES: [(&str, Severity, &str); 11] = [
    (
        "image-alt",
        Severity::Error,
        "Every <img> needs an alt attribute; use alt=\"\" for decorative images",
    ),
    (
        "html-lang",
        Severity::Error,
        "The <html> element needs a lang attribute so screen readers pick the right voice",
    ),
    (
        "meta-viewport",
        Severity::Error,
        "Pages need <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
    ),
    (
        "viewport-zoom",
        Severity::Warn,
        "The viewport must not disable zooming with user-scalable=no or maximum-scale below 5",
    ),
    (
        "document-title",
        Severity::Error,
        "Pages need a non-empty <title>",
    ),
    (
        "render-blocking-script",
        Severity::Warn,
        "Scripts in <head> without async, defer or type=module block the first paint",
    ),
    (
        "render-blocking-css",
        Severity::Warn,
        "Stylesheets in <head> block the first paint; keep the blocking CSS under the limit",
    ),
    (
        "image-dimensions",
        Severity::Warn,
        "Give <img> explicit width and height attributes so the layout does not shift",
    ),
    (
        "large-asset",
        Severity::Warn,
        "Assets above the per-type size limit slow every visit",
    ),
    (
        super::discover::MISSING,
        Severity::Error,
        "Every page the sitemap lists must exist in the built folder",
    ),
    (
        super::discover::UNLISTED,
        Severity::Warn,
        "Pages the sitemap leaves out are found later or never by search engines",
    ),
];

pub(crate) fn rule_description(rule: &str) -> Option<&'static str> {
    RULES
        .iter()
        .find(|(id, _, _)| *id == rule)
        .map(|(_, _, text)| *text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetKind {
    Image,
    Script,
    Stylesheet,
    Font,
    Other,
}

impl AssetKind {
    fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
        Some(match extension.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "ico" | "bmp" => Self::Image,
            "js" | "mjs" | "cjs" => Self::Script,
            "css" => Self::Stylesheet,
            "woff" | "woff2" | "ttf" | "otf" | "eot" => Self::Font,
            "map" => return None,
            _ => Self::Other,
        })
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Script => "script",
            Self::Stylesheet => "stylesheet",
            Self::Font => "font",
            Self::Other => "other",
        }
    }

    const fn limit(self, config: &StaticConfig) -> Bytes {
        match self {
            Self::Image => config.limits.image,
            Self::Script => config.limits.script,
            Self::Stylesheet => config.limits.stylesheet,
            Self::Font => config.limits.font,
            Self::Other => config.limits.other,
        }
    }
}

pub(crate) fn human_bytes(bytes: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "display only, sizes are far below 2^52"
    )]
    let value = bytes as f64;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", value / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB", value / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn printable(text: String) -> String {
    let hidden = |c: char| c.is_control() && c != '\n' && c != '\t';
    if text.contains(hidden) {
        text.replace(hidden, "\u{fffd}")
    } else {
        text
    }
}

pub(crate) fn finding(
    config: &StaticConfig,
    path: &str,
    rule: &str,
    line: usize,
    message: String,
) -> Option<Diagnostic> {
    let default = RULES
        .iter()
        .find(|(id, _, _)| *id == rule)
        .map_or(Severity::Warn, |(_, severity, _)| *severity);
    let severity = config.rules.get(rule).copied().unwrap_or(default);
    (severity != Severity::Off).then(|| Diagnostic {
        rule: rule.to_owned(),
        severity,
        path: printable(path.to_owned()),
        line,
        column: 1,
        end_line: line,
        end_column: 1,
        message: printable(message),
        source: None,
        fixable: false,
    })
}

struct Emitter<'a> {
    config: &'a StaticConfig,
    path: &'a str,
    out: Vec<Diagnostic>,
}

impl Emitter<'_> {
    fn emit(&mut self, rule: &str, line: usize, message: String) {
        self.out
            .extend(finding(self.config, self.path, rule, line, message));
    }
}

fn opens(rest: &str, needle: &str) -> bool {
    rest.starts_with(needle)
        && rest
            .as_bytes()
            .get(needle.len())
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
}

fn tag_lines(source: &str, tag: &str) -> Vec<usize> {
    let lower = source.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let mut lines = Vec::new();
    let mut line = 1;
    let mut index = 0;
    while let Some(rest) = lower.get(index..).filter(|rest| !rest.is_empty()) {
        let step = index + rest.chars().next().map_or(1, char::len_utf8);
        let next = if rest.starts_with("<!--") {
            rest.find("-->").map_or(lower.len(), |end| index + end + 3)
        } else {
            if opens(rest, &needle) {
                lines.push(line);
            }
            ["script", "style"]
                .into_iter()
                .find(|name| opens(rest, &format!("<{name}")))
                .and_then(|raw| rest.find(&format!("</{raw}")))
                .map_or(step, |end| index + end + 2)
        };
        line += lower
            .get(index..next)
            .map_or(0, |skipped| skipped.matches('\n').count());
        index = next;
    }
    lines
}

fn elements<'a>(document: &'a Html, tag: &'a str) -> impl Iterator<Item = ElementRef<'a>> {
    document
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
        .filter(move |element| element.value().name() == tag)
}

fn attr<'a>(element: &ElementRef<'a>, name: &str) -> Option<&'a str> {
    element.value().attr(name)
}

fn in_head(element: &ElementRef<'_>) -> bool {
    element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .any(|parent| parent.value().name() == "head")
}

fn exempt_from_alt(element: &ElementRef<'_>) -> bool {
    matches!(attr(element, "role"), Some("presentation" | "none"))
        || attr(element, "aria-hidden") == Some("true")
        || attr(element, "aria-label").is_some_and(|label| !label.trim().is_empty())
        || attr(element, "aria-labelledby").is_some()
}

pub(crate) fn audit_html(
    path: &str,
    source: &str,
    config: &StaticConfig,
    resolve: &dyn Fn(&str) -> Option<u64>,
) -> Vec<Diagnostic> {
    let mut emitter = Emitter {
        config,
        path,
        out: Vec::new(),
    };
    let document = Html::parse_document(source);
    let lower = source.to_ascii_lowercase();
    let is_document =
        lower.contains("<html") || lower.contains("<head") || lower.contains("<!doctype");
    if is_document && markup::kind(source, path) != markup::Kind::Redirect {
        document_rules(&mut emitter, &document, source);
    }
    image_rules(&mut emitter, &document, source);
    blocking_rules(&mut emitter, &document, source, resolve);
    emitter.out
}

fn document_rules(emitter: &mut Emitter<'_>, document: &Html, source: &str) {
    let html_line = tag_lines(source, "html").first().copied().unwrap_or(1);
    let lang = elements(document, "html")
        .next()
        .and_then(|html| attr(&html, "lang").map(str::trim).map(str::to_owned));
    if lang.as_deref().is_none_or(str::is_empty) {
        emitter.emit(
            "html-lang",
            html_line,
            "<html> has no lang attribute; add one like lang=\"en\"".to_owned(),
        );
    }
    let title = elements(document, "title")
        .next()
        .map(|t| t.text().collect::<String>());
    if title.as_deref().map(str::trim).is_none_or(str::is_empty) {
        let line = tag_lines(source, "title")
            .first()
            .copied()
            .or_else(|| tag_lines(source, "head").first().copied())
            .unwrap_or(html_line);
        emitter.emit(
            "document-title",
            line,
            "page has no <title> or it is empty".to_owned(),
        );
    }
    let metas = tag_lines(source, "meta");
    let viewport = elements(document, "meta")
        .zip(metas.iter().copied().chain(std::iter::repeat(1)))
        .find(|(meta, _)| {
            attr(meta, "name").is_some_and(|name| name.eq_ignore_ascii_case("viewport"))
        });
    match viewport {
        None => {
            let line = tag_lines(source, "head")
                .first()
                .copied()
                .unwrap_or(html_line);
            emitter.emit(
                "meta-viewport",
                line,
                "no <meta name=\"viewport\">; mobile browsers will render the desktop layout"
                    .to_owned(),
            );
        }
        Some((meta, line)) => {
            let content = attr(&meta, "content")
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !content.contains("width") {
                emitter.emit(
                    "meta-viewport",
                    line,
                    "the viewport meta tag has no width; use content=\"width=device-width, initial-scale=1\"".to_owned(),
                );
            }
            let compact: String = content.chars().filter(|c| !c.is_whitespace()).collect();
            let blocks_zoom = compact.split([',', ';']).any(|part| {
                part == "user-scalable=no"
                    || part == "user-scalable=0"
                    || part
                        .strip_prefix("maximum-scale=")
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_some_and(|v| v < 5.0)
            });
            if blocks_zoom {
                emitter.emit(
                    "viewport-zoom",
                    line,
                    format!("the viewport `{content}` stops users from zooming"),
                );
            }
        }
    }
}

fn image_rules(emitter: &mut Emitter<'_>, document: &Html, source: &str) {
    let lines = tag_lines(source, "img");
    for (index, image) in elements(document, "img").enumerate() {
        let line = lines.get(index).copied().unwrap_or(1);
        let name = attr(&image, "src")
            .or_else(|| attr(&image, "srcset"))
            .unwrap_or("image");
        let short: String = name.chars().take(80).collect();
        if attr(&image, "alt").is_none() && !exempt_from_alt(&image) {
            emitter.emit(
                "image-alt",
                line,
                format!("<img src=\"{short}\"> has no alt attribute"),
            );
        }
        if attr(&image, "width").is_none() || attr(&image, "height").is_none() {
            emitter.emit(
                "image-dimensions",
                line,
                format!("<img src=\"{short}\"> is missing width or height"),
            );
        }
    }
}

fn blocking_rules(
    emitter: &mut Emitter<'_>,
    document: &Html,
    source: &str,
    resolve: &dyn Fn(&str) -> Option<u64>,
) {
    let script_lines = tag_lines(source, "script");
    for (index, script) in elements(document, "script").enumerate() {
        let Some(src) = attr(&script, "src") else {
            continue;
        };
        let deferred = attr(&script, "async").is_some()
            || attr(&script, "defer").is_some()
            || attr(&script, "type").is_some_and(|t| t.eq_ignore_ascii_case("module"));
        if !deferred && in_head(&script) {
            emitter.emit(
                "render-blocking-script",
                script_lines.get(index).copied().unwrap_or(1),
                format!("<script src=\"{src}\"> in <head> blocks rendering; add defer or async"),
            );
        }
    }
    let link_lines = tag_lines(source, "link");
    let mut blocking_bytes = 0;
    let mut first_line = None;
    let mut sheets = 0;
    for (index, link) in elements(document, "link").enumerate() {
        let is_sheet = attr(&link, "rel").is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("stylesheet"))
        });
        let non_matching_media = attr(&link, "media").is_some_and(|media| {
            let media = media.trim().to_ascii_lowercase();
            !(media.is_empty() || media == "all" || media == "screen")
        });
        if !is_sheet || non_matching_media || attr(&link, "disabled").is_some() || !in_head(&link) {
            continue;
        }
        let Some(href) = attr(&link, "href") else {
            continue;
        };
        if let Some(size) = resolve(href) {
            blocking_bytes += size;
            sheets += 1;
            _ = first_line.get_or_insert_with(|| link_lines.get(index).copied().unwrap_or(1));
        }
    }
    let limit = emitter.config.limits.blocking_css;
    if blocking_bytes > limit.0 {
        emitter.emit(
            "render-blocking-css",
            first_line.unwrap_or(1),
            format!(
                "{sheets} blocking stylesheet(s) in <head> total {}, over the {} limit; inline the critical CSS or load the rest with media or preload",
                human_bytes(blocking_bytes),
                human_bytes(limit.0)
            ),
        );
    }
}

fn local_target(site: &Path, mount: &str, page: &Path, reference: &str) -> Option<PathBuf> {
    let lower = reference.to_ascii_lowercase();
    if lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("data:")
    {
        return None;
    }
    let clean = reference.split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(clean);
    let target = if decoded.starts_with('/') {
        site.join(below(mount, &decoded)?.trim_start_matches('/'))
    } else {
        page.parent().unwrap_or(site).join(&decoded)
    };
    target.is_file().then_some(target)
}

fn percent_decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

pub(crate) fn excludes(config: &StaticConfig) -> Result<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in &config.exclude {
        _ = builder.add(Glob::new(pattern)?);
    }
    Ok(builder.build()?)
}

pub(crate) fn audit_dir(
    site: &Path,
    mount: &str,
    display_root: &Path,
    config: &StaticConfig,
) -> Result<Vec<Diagnostic>> {
    let skip = excludes(config)?;
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(site)
        .standard_filters(false)
        .hidden(false)
        .build()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| !t.is_dir()))
        .map(ignore::DirEntry::into_path)
        .filter(|path| {
            path.strip_prefix(site)
                .is_ok_and(|relative| !skip.is_match(relative))
        })
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    let found: Vec<Vec<Diagnostic>> = files
        .par_iter()
        .map(|page| audit_file(site, mount, page, display_root, config))
        .collect::<Result<_>>()?;
    Ok(found.concat())
}

fn audit_file(
    site: &Path,
    mount: &str,
    page: &Path,
    display_root: &Path,
    config: &StaticConfig,
) -> Result<Vec<Diagnostic>> {
    let display = page
        .strip_prefix(display_root)
        .unwrap_or(page)
        .to_string_lossy()
        .replace('\\', "/");
    let bytes = std::fs::metadata(page)?.len();
    let is_html = page
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if is_html {
        let source = String::from_utf8_lossy(&std::fs::read(page)?).into_owned();
        let resolve = |reference: &str| {
            local_target(site, mount, page, reference)
                .and_then(|target| std::fs::metadata(target).ok())
                .map(|meta| meta.len())
        };
        return Ok(audit_html(&display, &source, config, &resolve));
    }
    let Some(kind) = AssetKind::of(page) else {
        return Ok(Vec::new());
    };
    let limit = kind.limit(config);
    if bytes <= limit.0 {
        return Ok(Vec::new());
    }
    let message = format!(
        "{} {display} is {}, over the {} limit",
        kind.name(),
        human_bytes(bytes),
        human_bytes(limit.0)
    );
    Ok(finding(config, &display, "large-asset", 1, message)
        .into_iter()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::{audit_html, tag_lines};
    use crate::audit::config::StaticConfig;
    use crate::diagnostic::Severity;

    fn rules(html: &str) -> Vec<(String, usize)> {
        audit_html("page.html", html, &StaticConfig::default(), &|_| {
            Some(80 * 1024)
        })
        .into_iter()
        .map(|d| (d.rule, d.line))
        .collect()
    }

    #[test]
    fn a_page_that_only_redirects_needs_no_language_or_viewport() {
        let audit = |head: &str| {
            audit_html(
                "old/index.html",
                &format!("<!doctype html><html><head><title>Moved</title>{head}</head></html>"),
                &StaticConfig::default(),
                &|_| None,
            )
            .len()
        };
        assert_eq!(audit(""), 2);
        assert_eq!(
            audit("<meta http-equiv=\"refresh\" content=\"0;url=/new/\">"),
            0
        );
    }

    #[test]
    fn clean_page_has_no_findings() {
        let html = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Home</title>\n<script src=\"/a.js\" defer></script>\n</head>\n<body><img src=\"a.png\" alt=\"\" width=\"1\" height=\"1\"></body></html>\n";
        assert!(rules(html).is_empty(), "{:?}", rules(html));
    }

    #[test]
    fn broken_page_reports_every_rule_with_lines() {
        let html = "<!doctype html>\n<html>\n<head>\n<meta name=\"viewport\" content=\"width=device-width, user-scalable=no\">\n<link rel=\"stylesheet\" href=\"/big.css\">\n<script src=\"/app.js\"></script>\n</head>\n<body>\n<!-- <img src=\"ghost.png\"> -->\n<img src=\"hero.png\">\n</body></html>\n";
        let found = rules(html);
        for expected in [
            ("html-lang", 2),
            ("document-title", 3),
            ("viewport-zoom", 4),
            ("render-blocking-css", 5),
            ("render-blocking-script", 6),
            ("image-alt", 10),
            ("image-dimensions", 10),
        ] {
            assert!(
                found.contains(&(expected.0.to_owned(), expected.1)),
                "{expected:?} in {found:?}"
            );
        }
    }

    #[test]
    fn missing_viewport_and_fragments() {
        let found = rules("<html lang=\"en\"><head><title>x</title></head><body></body></html>");
        assert_eq!(found, vec![("meta-viewport".to_owned(), 1)], "viewport");
        assert!(rules("<p>fragment</p>").is_empty(), "fragment");
    }

    #[test]
    fn severity_overrides_and_off() {
        let mut config = StaticConfig::default();
        _ = config.rules.insert("image-alt".to_owned(), Severity::Off);
        _ = config
            .rules
            .insert("image-dimensions".to_owned(), Severity::Error);
        let found = audit_html("p.html", "<img src=a.png>", &config, &|_| None);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Error, "override");
    }

    #[test]
    fn tag_lines_skip_comments_and_script_bodies() {
        let source = "<img>\n<!--\n<img>\n-->\n<script>let a = '<img>';\n</script>\n<IMG src=x>";
        assert_eq!(tag_lines(source, "img"), vec![1, 7], "lines");
        assert_eq!(tag_lines(source, "script"), vec![5], "script");
    }
}
