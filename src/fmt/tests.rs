use std::path::Path;

use super::{Formatter, Kind};
use crate::config::{Config, FmtConfig};

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/fmt/",
                $name
            )),
        )
    };
}

const FIXTURES: &[(&str, &str)] = &[
    #[cfg(feature = "python")]
    fixture!("messy.py"),
    #[cfg(feature = "js")]
    fixture!("messy.ts"),
    #[cfg(feature = "js")]
    fixture!("messy.tsx"),
    #[cfg(feature = "json")]
    fixture!("messy.jsonc"),
    #[cfg(feature = "markdown")]
    fixture!("messy.md"),
    #[cfg(feature = "css")]
    fixture!("messy.css"),
    #[cfg(feature = "css")]
    fixture!("messy.scss"),
    #[cfg(feature = "css")]
    fixture!("messy.less"),
    #[cfg(feature = "markup")]
    fixture!("messy.html"),
    #[cfg(feature = "markup")]
    fixture!("messy.vue"),
    #[cfg(feature = "markup")]
    fixture!("messy.svelte"),
    #[cfg(feature = "markup")]
    fixture!("messy.astro"),
    #[cfg(feature = "yaml")]
    fixture!("messy.yaml"),
    #[cfg(feature = "toml-fmt")]
    fixture!("messy.toml"),
];

fn format(formatter: &Formatter<'_>, name: &str, text: &str) -> String {
    let kind = Kind::detect(name).unwrap_or_else(|| panic!("no engine for {name}"));
    formatter
        .format(Path::new(name), kind, text)
        .unwrap_or_else(|e| panic!("{name}: {e:#}"))
}

#[test]
fn every_fixture_is_reformatted_and_idempotent() {
    let config = FmtConfig::default();
    let formatter = Formatter::new(&config);
    for (name, text) in FIXTURES {
        let once = format(&formatter, name, text);
        assert_ne!(&once, text, "{name} should change");
        let twice = format(&formatter, name, &once);
        assert_eq!(once, twice, "{name} is not idempotent");
    }
}

#[test]
#[cfg(feature = "python")]
fn python_follows_black_style() {
    let config = FmtConfig::default();
    let out = format(&Formatter::new(&config), "messy.py", "x = {'a':1}\n");
    assert_eq!(out, "x = {\"a\": 1}\n", "double quotes and spacing");
}

#[test]
#[cfg(feature = "js")]
fn script_respects_quote_style_and_width() {
    let config = Config::parse(
        "[fmt]\nquote_style = \"single\"\n[fmt.javascript]\nindent_width = 4\n",
        Path::new("rasp.toml"),
    )
    .unwrap_or_else(|e| panic!("{e:#}"));
    let formatter = Formatter::new(&config.fmt);
    let out = format(&formatter, "a.ts", "function f(){return \"x\"}\n");
    assert_eq!(
        out, "function f() {\n    return 'x';\n}\n",
        "single quotes, 4 spaces"
    );
}

#[test]
#[cfg(feature = "markdown")]
fn markdown_formats_embedded_code() {
    let config = FmtConfig::default();
    let out = format(&Formatter::new(&config), "a.md", "```ts\nconst  a=1\n```\n");
    assert!(
        out.contains("const a = 1;"),
        "embedded block formatted: {out}"
    );
}

#[test]
#[cfg(feature = "toml-fmt")]
fn invalid_input_is_an_error() {
    let config = FmtConfig::default();
    let formatter = Formatter::new(&config);
    let kind = Kind::detect("a.toml").unwrap_or_else(|| panic!("toml"));
    assert!(
        formatter
            .format(Path::new("a.toml"), kind, "a = [")
            .is_err(),
        "syntax error"
    );
}

#[test]
fn diff_summary_counts_lines() {
    assert_eq!(super::line_changes("a\nb\n", "a\nc\nd\n"), (2, 1), "counts");
}
