use std::path::Path;

use super::parse;

fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let lower = tag.to_ascii_lowercase();
    lower.match_indices(name).find_map(|(at, _)| {
        let before = tag.get(..at)?.chars().next_back()?;
        let value = tag.get(at + name.len()..)?.trim_start();
        let value = value.strip_prefix('=').filter(|_| before.is_whitespace())?;
        let value = value.trim_start();
        match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value.get(1..).and_then(|v| v.split(quote).next()),
            _ => value.split([' ', '\t', '\n', '\r', '>']).next(),
        }
    })
}

fn without_comments(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let find = |from: usize, end: &str| {
        lower
            .get(from..)
            .and_then(|rest| rest.find(end))
            .map_or(source.len(), |at| from + at + end.len())
    };
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    let mut kept = 0;
    while let Some(at) = lower.get(from..).and_then(|rest| rest.find('<')) {
        let at = from + at;
        let rest = lower.get(at..).unwrap_or("");
        if rest.starts_with("<!--") {
            out.push_str(source.get(kept..at).unwrap_or(""));
            from = find(at, "-->");
            kept = from;
        } else if rest
            .strip_prefix("<script")
            .is_some_and(|tag| tag.starts_with(|c: char| c.is_whitespace() || c == '>'))
        {
            from = find(at, "</script");
        } else {
            from = at + 1;
        }
    }
    out.push_str(source.get(kept..).unwrap_or(""));
    out
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Page {
    pub(crate) scripts: Vec<String>,
    pub(crate) globs: Vec<Vec<String>>,
}

pub(crate) fn page(source: &str) -> Page {
    let source = without_comments(source);
    let lower = source.to_ascii_lowercase();
    let mut page = Page::default();
    for block in parse::script_blocks(&source) {
        let tag = lower
            .get(..block.0)
            .and_then(|head| head.rfind("<script"))
            .and_then(|at| source.get(at + "<script".len()..block.0))
            .unwrap_or("");
        if let Some(src) = attribute(tag, "src") {
            page.scripts.push(src.to_owned());
        } else if attribute(tag, "type") == Some("module") {
            let body = source.get(block.0..block.1).unwrap_or("");
            let module = parse::parse(Path::new("inline.tsx"), body, false);
            page.scripts
                .extend(module.imports.into_iter().map(|import| import.specifier));
            page.globs
                .extend(module.globs.into_iter().map(|glob| glob.patterns));
        }
    }
    page.scripts
        .retain(|src| !src.is_empty() && !src.starts_with("//") && !src.contains("://"));
    page
}

#[cfg(test)]
mod tests {
    use super::page;

    #[test]
    fn finds_module_scripts() {
        let html = "<!-- <script src=\"/old.js\"></script> -->\n<script type=\"module\" data-src=x src='/src/app.tsx'></script>\n<script type=module>import './boot.js'; import('./lazy.js'); import.meta.glob(['./t/*.ts'])</script>\n<script src=https://cdn.example.com/x.js></script>\n<script src=/src/plain.js defer></script><script>var a</script>";
        let page = page(html);
        assert_eq!(
            page.scripts,
            ["/src/app.tsx", "./boot.js", "./lazy.js", "/src/plain.js"]
        );
        assert_eq!(page.globs, [["./t/*.ts"]]);
    }
}
