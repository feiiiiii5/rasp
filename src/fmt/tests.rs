use std::path::{Path, PathBuf};

use super::options::Options;
use super::{Discovery, Kind, Resolver, Span, format_file, format_text, splice_range};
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
    #[cfg(feature = "js")]
    fixture!("messy.jsonc"),
    #[cfg(feature = "js")]
    fixture!("messy.md"),
    #[cfg(feature = "js")]
    fixture!("messy.css"),
    #[cfg(feature = "js")]
    fixture!("messy.scss"),
    #[cfg(feature = "js")]
    fixture!("messy.less"),
    #[cfg(feature = "js")]
    fixture!("messy.html"),
    #[cfg(feature = "js")]
    fixture!("messy.vue"),
    #[cfg(feature = "markup")]
    fixture!("messy.svelte"),
    #[cfg(feature = "js")]
    fixture!("messy.astro"),
    #[cfg(feature = "js")]
    fixture!("messy.yaml"),
    #[cfg(feature = "js")]
    fixture!("messy.toml"),
];

fn format_default(name: &str, text: &str) -> String {
    let kind = Kind::detect(name).unwrap_or_else(|| panic!("no engine for {name}"));
    let options = Options::default();
    format_text(Path::new(name), kind, text, &options).unwrap_or_else(|e| panic!("{name}: {e:#}"))
}

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap_or_else(|| dir.path()))
                .unwrap_or_else(|e| panic!("{e}"));
            std::fs::write(path, text).unwrap_or_else(|e| panic!("{e}"));
        }
        Self { dir }
    }

    fn root(&self) -> PathBuf {
        self.dir
            .path()
            .canonicalize()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    fn resolver(&self, rasp: &str) -> Resolver {
        let config =
            Config::parse(rasp, Path::new("rasp.toml")).unwrap_or_else(|e| panic!("{e:#}"));
        Resolver::new(&self.root(), &config.fmt, Discovery::Auto, &[])
            .unwrap_or_else(|e| panic!("{e:#}"))
    }

    fn format(&self, resolver: &Resolver, rel: &str, text: &str) -> Option<String> {
        let path = self.root().join(rel);
        format_file(resolver, &path, rel, text, None).unwrap_or_else(|e| panic!("{rel}: {e:#}"))
    }
}

#[test]
fn every_fixture_is_reformatted_and_idempotent() {
    for (name, text) in FIXTURES {
        let once = format_default(name, text);
        assert_ne!(&once, text, "{name} should change");
        let twice = format_default(name, &once);
        assert_eq!(once, twice, "{name} is not idempotent");
    }
}

#[test]
#[cfg(feature = "python")]
fn python_follows_black_style() {
    let out = format_default("messy.py", "x = {'a':1}\n");
    assert_eq!(out, "x = {\"a\": 1}\n", "double quotes and spacing");
}

#[test]
#[cfg(feature = "js")]
fn rasp_toml_sets_options_per_language() {
    let project = Project::new(&[]);
    let resolver =
        project.resolver("[fmt]\nsingle_quote = true\n[fmt.javascript]\ntab_width = 4\n");
    let out = project.format(&resolver, "a.ts", "function f(){return \"x\"}\n");
    assert_eq!(
        out.as_deref(),
        Some("function f() {\n    return 'x';\n}\n"),
        "single quotes, 4 spaces"
    );
}

#[test]
#[cfg(feature = "js")]
fn markdown_formats_embedded_code() {
    let out = format_default("a.md", "```ts\nconst  a=1\n```\n");
    assert!(
        out.contains("const a = 1;"),
        "embedded block formatted: {out}"
    );
}

#[test]
#[cfg(feature = "js")]
fn headless_for_loops_never_break_their_parentheses() {
    let expected: String = (0..45)
        .map(|level| format!("{}for (;;)\n", "  ".repeat(level)))
        .chain([format!("{}c++;\n", "  ".repeat(45))])
        .collect();
    assert_eq!(
        format_default("a.js", &("for (;;) ".repeat(45) + "c++;\n")),
        expected
    );
}

#[test]
#[cfg(feature = "js")]
fn headless_for_loops_with_comments_match_prettier_at_any_depth() {
    let pad = "  ".repeat(40);
    let outer = (0..40).fold(String::new(), |mut outer, level| {
        outer.push_str(&"  ".repeat(level));
        outer.push_str("for (;;)\n");
        outer
    });
    let moved = |comment: &str| {
        (
            format!("for (;;) {comment} x();\n"),
            format!("{pad}for (;;)\n{pad}  {comment} x();\n"),
        )
    };
    let cases = [
        ("for (;;) /* spin */ x();", moved("/* spin */")),
        ("for (; /* c */ ;) x();", moved("/* c */")),
        ("for (/* a */;;) x();", moved("/* a */")),
        ("for (;; /* u */) x();", moved("/* u */")),
        (
            "for (;;) // line\n  x();",
            (
                "for (;;)\n  // line\n  x();\n".to_owned(),
                format!("{pad}for (;;)\n{pad}  // line\n{pad}  x();\n"),
            ),
        ),
        (
            "for (;;);",
            ("for (;;);\n".to_owned(), format!("{pad}for (;;);\n")),
        ),
        (
            "for (;;) {}",
            ("for (;;) {}\n".to_owned(), format!("{pad}for (;;) {{}}\n")),
        ),
        (
            "for (; ; /* u */) {}",
            (
                "for (;;) /* u */ {}\n".to_owned(),
                format!("{pad}for (;;) /* u */ {{}}\n"),
            ),
        ),
    ];
    for (source, (shallow, deep)) in cases {
        assert_eq!(
            format_default("a.js", &format!("{source}\n")),
            shallow,
            "{source}"
        );
        assert_eq!(
            format_default("a.js", &format!("{}{source}\n", "for (;;) ".repeat(40))),
            format!("{outer}{deep}"),
            "{source} nested 40 deep"
        );
    }
}

#[test]
#[cfg(feature = "js")]
fn invalid_input_is_an_error() {
    let kind = Kind::detect("a.toml").unwrap_or_else(|| panic!("toml"));
    assert!(
        format_text(Path::new("a.toml"), kind, "a = [", &Options::default()).is_err(),
        "syntax error"
    );
}

#[test]
#[cfg(feature = "js")]
fn every_prettierrc_format_is_read() {
    let cases: &[(&str, &str)] = &[
        (".prettierrc", "semi: false\n"),
        (".prettierrc.json", "{\"semi\": false}"),
        (".prettierrc.json5", "{semi: false, // no\n}"),
        (".prettierrc.yaml", "semi: false\n"),
        (".prettierrc.toml", "semi = false\n"),
        (
            "package.json",
            "{\"name\":\"x\",\"prettier\":{\"semi\":false}}",
        ),
        (".prettierrc.js", "module.exports = { semi: false };\n"),
        (".prettierrc.mjs", "export default { semi: false };\n"),
        (
            "prettier.config.ts",
            "import type { Config } from 'prettier';\nconst config: Config = { semi: false };\nexport default config;\n",
        ),
        (
            ".prettierrc.cjs",
            "const base = { semi: false };\nmodule.exports = { ...base, printWidth: 80 };\n",
        ),
    ];
    for (name, text) in cases {
        let project = Project::new(&[(name, text)]);
        let resolver = project.resolver("");
        let out = project.format(&resolver, "src/a.js", "let a = 1;\n");
        assert_eq!(
            out.as_deref(),
            Some("let a = 1\n"),
            "{name} was not applied"
        );
    }
}

#[test]
#[cfg(feature = "js")]
fn prettier_overrides_and_ignore_apply() {
    let project = Project::new(&[
        (
            ".prettierrc.json",
            r#"{"overrides":[{"files":"*.test.js","excludeFiles":"skip/**","options":{"singleQuote":true}}]}"#,
        ),
        (".prettierignore", "ignored/\n"),
    ]);
    let resolver = project.resolver("");
    let source = "let a = \"x\";\n";
    assert_eq!(
        project
            .format(&resolver, "src/a.test.js", source)
            .as_deref(),
        Some("let a = 'x';\n"),
        "override applies by basename"
    );
    assert_eq!(
        project
            .format(&resolver, "skip/a.test.js", source)
            .as_deref(),
        Some(source),
        "excludeFiles wins"
    );
    assert!(
        resolver.ignored(&project.root().join("ignored/a.js")),
        ".prettierignore is honoured"
    );
}

#[test]
#[cfg(feature = "js")]
fn editorconfig_applies_and_prettierrc_wins() {
    let project = Project::new(&[
        (
            ".editorconfig",
            "root = true\n[*]\nindent_style = tab\n[*.md]\nmax_line_length = 40\n",
        ),
        ("sub/.prettierrc", "useTabs: false\ntabWidth: 3\n"),
    ]);
    let resolver = project.resolver("");
    let source = "function f(){return 1}\n";
    assert_eq!(
        project.format(&resolver, "a.js", source).as_deref(),
        Some("function f() {\n\treturn 1;\n}\n"),
        "tabs from editorconfig"
    );
    assert_eq!(
        project.format(&resolver, "sub/a.js", source).as_deref(),
        Some("function f() {\n   return 1;\n}\n"),
        "prettierrc overrides editorconfig"
    );
}

#[test]
#[cfg(feature = "js")]
fn rasp_toml_takes_precedence_over_prettier() {
    let project = Project::new(&[(".prettierrc", "semi: false\nsingleQuote: true\n")]);
    let resolver = project.resolver("[fmt]\nsemi = true\n");
    let out = project.format(&resolver, "a.js", "let a = \"x\"\n");
    assert_eq!(out.as_deref(), Some("let a = 'x';\n"), "rasp semi wins");
}

#[test]
#[cfg(feature = "js")]
fn biome_config_maps_options_and_scope() {
    let project = Project::new(&[(
        "biome.jsonc",
        r#"{
          // comment
          "files": { "includes": ["**", "!generated", "!**/*.min.js"] },
          "formatter": { "indentWidth": 4 },
          "javascript": { "formatter": { "quoteStyle": "single", "semicolons": "asNeeded" } },
          "css": { "formatter": { "enabled": false } },
          "overrides": [{ "includes": ["legacy/**"], "javascript": { "formatter": { "quoteStyle": "double" } } }],
        }"#,
    )]);
    let resolver = project.resolver("");
    let source = "function f(){return \"x\";}\n";
    assert_eq!(
        project.format(&resolver, "src/a.js", source).as_deref(),
        Some("function f() {\n\treturn 'x'\n}\n"),
        "tabs by default, quotes and semicolons from biome"
    );
    assert_eq!(
        project.format(&resolver, "legacy/a.js", source).as_deref(),
        Some("function f() {\n\treturn \"x\"\n}\n"),
        "override applies"
    );
    assert_eq!(
        project.format(&resolver, "generated/a.js", source),
        None,
        "folder excluded"
    );
    assert_eq!(
        project.format(&resolver, "a.min.js", source),
        None,
        "glob excluded"
    );
    assert_eq!(
        project.format(&resolver, "a.css", "a{}\n"),
        None,
        "css disabled"
    );
    assert_eq!(
        project.format(&resolver, "a.md", "# a\n"),
        None,
        "biome does not format markdown"
    );
}

#[test]
#[cfg(feature = "js")]
fn no_config_uses_defaults() {
    let project = Project::new(&[
        (".prettierrc", "semi: false\n"),
        (".editorconfig", "[*]\nindent_style = tab\n"),
    ]);
    let resolver = Resolver::new(&project.root(), &FmtConfig::default(), Discovery::Off, &[])
        .unwrap_or_else(|e| panic!("{e:#}"));
    let out = project.format(&resolver, "a.js", "if(a){b}\n");
    assert_eq!(out.as_deref(), Some("if (a) {\n  b;\n}\n"), "defaults only");
}

#[test]
#[cfg(feature = "js")]
fn unsupported_options_are_reported() {
    let project = Project::new(&[(".prettierrc", "experimentalTernaries: true\nplugins: [x]\n")]);
    let resolver = project.resolver("");
    drop(project.format(&resolver, "a.js", "a\n"));
    let notes = resolver.notes().join("\n");
    assert!(notes.contains("experimentalTernaries"), "{notes}");
    assert!(notes.contains("plugins"), "{notes}");
}

#[test]
#[cfg(feature = "js")]
fn end_of_line_auto_keeps_crlf() {
    let options = Options {
        end_of_line: Some(super::options::EndOfLine::Auto),
        ..Options::default()
    };
    let kind = Kind::detect("a.js").unwrap_or_else(|| panic!("js"));
    let out = format_text(Path::new("a.js"), kind, "a\r\nb\r\n", &options)
        .unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(out, "a;\r\nb;\r\n", "crlf kept");
}

#[test]
#[cfg(feature = "js")]
fn require_pragma_skips_unmarked_files() {
    let options = Options {
        require_pragma: Some(true),
        ..Options::default()
    };
    let kind = Kind::detect("a.js").unwrap_or_else(|| panic!("js"));
    let format = |text| {
        format_text(Path::new("a.js"), kind, text, &options).unwrap_or_else(|e| panic!("{e:#}"))
    };
    assert_eq!(format("a=1\n"), "a=1\n", "unmarked file untouched");
    assert_eq!(
        format("/** @format */\na=1\n"),
        "/** @format */\na = 1;\n",
        "marked file formatted"
    );
}

#[test]
fn range_only_changes_touched_lines() {
    let original = "a  =  1\nb  =  2\nc  =  3\n";
    let formatted = "a = 1\nb = 2\nc = 3\n";
    assert_eq!(
        splice_range(original, formatted, Span::Lines(2, 2)),
        "a  =  1\nb = 2\nc  =  3\n",
        "line range"
    );
    assert_eq!(
        splice_range(original, formatted, Span::Bytes(0, 3)),
        "a = 1\nb  =  2\nc  =  3\n",
        "byte range"
    );
}

#[test]
fn diff_summary_counts_lines() {
    assert_eq!(super::line_changes("a\nb\n", "a\nc\nd\n"), (2, 1), "counts");
}

#[test]
#[cfg(all(feature = "markup", feature = "js"))]
fn svelte_keeps_identifiers_attributes_and_comments_that_end_in_multibyte_characters() {
    let text = "<script>\n  let \u{3b1}\u{3b2} = 1; // \u{65e5}\u{672c}\n</script>\n\n{#each things as \u{102a7}}\n  <p class=\u{3b1}\u{3b2}>{\u{102a7}}</p>\n{/each}\n";
    let out = format_default("multibyte.svelte", text);
    assert!(out.contains("{#each things as \u{102a7}}"), "{out}");
    assert!(out.contains("class=\"\u{3b1}\u{3b2}\""), "{out}");
    assert!(out.contains("// \u{65e5}\u{672c}"), "{out}");
    assert_eq!(format_default("multibyte.svelte", &out), out);
}
