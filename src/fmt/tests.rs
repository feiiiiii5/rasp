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
        format_file(&self.root(), resolver, &path, rel, text, None)
            .unwrap_or_else(|e| panic!("{rel}: {e:#}"))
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
            r#"{"overrides":[{"files":"*.test.js","excludeFiles":"skip.test.js","options":{"singleQuote":true}}]}"#,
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
            .format(&resolver, "src/skip.test.js", source)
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
fn editorconfig_sections_match_as_in_prettier() {
    let source = "function f(){return 1}\n";
    for (pattern, matching, other) in [
        ("{js/**,docs/**}", &["js/a.js", "docs/a.js"][..], "a.js"),
        ("{js/*.js,a.js}", &["js/b.js", "a.js"], "docs/a.js"),
        ("[jd]*/**", &["js/a.js", "docs/a.js"], "a.js"),
        ("js/**.js", &["js/a.js", "js/deep/a.js"], "docs/a.js"),
        ("*.{js,ts}", &["a.js", "js/a.js"], "a.cjs"),
        ("js/**/a.js", &["js/a.js", "js/deep/er/a.js"], "js/b.js"),
        ("/js/*.js", &["js/a.js"], "docs/js/a.js"),
        ("js/", &[], "js/a.js"),
    ] {
        let config = format!("root = true\n[*]\nindent_size = 2\n[{pattern}]\nindent_size = 7\n");
        let project = Project::new(&[(".editorconfig", &config)]);
        let resolver = project.resolver("");
        for path in matching {
            assert_eq!(
                project.format(&resolver, path, source).as_deref(),
                Some("function f() {\n       return 1;\n}\n"),
                "[{pattern}] matches {path}"
            );
        }
        assert_eq!(
            project.format(&resolver, other, source).as_deref(),
            Some("function f() {\n  return 1;\n}\n"),
            "[{pattern}] does not match {other}"
        );
    }
}

#[test]
#[cfg(feature = "js")]
fn editorconfig_lines_read_as_before() {
    let source = "function f(){return 1}\n";
    for (config, indent) in [
        (
            "root = true\n[*.js] # docs\nindent_size = 5\nindent_style = space\n",
            "     ",
        ),
        (
            "root = true\n[*.js] ; docs\nindent_size = 5\nindent_style = space\n",
            "     ",
        ),
        (
            "Root = True\n[*]\nIndent_Size = 4\nINDENT_STYLE = Space\n",
            "    ",
        ),
        (
            "root = true\n[*]\nindent_size = 4\n[*.js]\nindent_size = tab\n",
            "\t",
        ),
        (
            "root = true\n[*]\nindent_size = 4\nindent_style = space\n[*.js]\nindent_size = tab\n",
            "  ",
        ),
        ("root = true\n[a{1..3}.js]\nindent_size = 6\n", "      "),
        (
            "root = true\n[*]\nindent_size = 4\ntab_width = 8\n",
            "        ",
        ),
        (
            "root = true\n[*]\nindent_size = 4\nnot a property\n",
            "       ",
        ),
    ] {
        let project = Project::new(&[
            (".editorconfig", "root = true\n[*]\nindent_size = 7\n"),
            ("in/.editorconfig", config),
        ]);
        let resolver = project.resolver("");
        assert_eq!(
            project.format(&resolver, "in/a2.js", source).as_deref(),
            Some(format!("function f() {{\n{indent}return 1;\n}}\n").as_str()),
            "{config}"
        );
    }
}

#[test]
#[cfg(feature = "js")]
fn nested_editorconfigs_layer_up_to_the_root() {
    let project = Project::new(&[
        (
            ".editorconfig",
            "root = true\n[*]\nindent_style = tab\nindent_size = 3\n",
        ),
        ("spaces/.editorconfig", "[*.js]\nindent_style = space\n"),
        (
            "plain/.editorconfig",
            "[*]\nindent_style = unset\nindent_size = unset\n",
        ),
        ("own/.editorconfig", "root = true\n[*]\nindent_size = 5\n"),
    ]);
    let resolver = project.resolver("");
    let source = "function f(){return 1}\n";
    for (path, indent) in [
        ("a.js", "\t"),
        ("spaces/a.js", "   "),
        ("spaces/deep/a.js", "   "),
        ("plain/a.js", "  "),
        ("own/a.js", "     "),
    ] {
        assert_eq!(
            project.format(&resolver, path, source).as_deref(),
            Some(format!("function f() {{\n{indent}return 1;\n}}\n").as_str()),
            "{path}"
        );
    }
}

#[test]
#[cfg(feature = "js")]
fn prettier_overrides_match_files_like_prettier() {
    let paths = [
        "a.css",
        "a.b.css",
        "sub/a.css",
        "sub/deep/a.css",
        "docs/a.css",
    ];
    let cases: &[(&str, &str, &[&str])] = &[
        ("*.+(css|less)", "[]", &paths),
        ("*.@(css|less)", "[]", &paths),
        ("@(sub|docs)/*.css", "[]", &["sub/a.css", "docs/a.css"]),
        ("!(sub)/**", "[]", &["a.css", "a.b.css", "docs/a.css"]),
        ("*.!(b).css", "[]", &[]),
        (
            "!(*.b).css",
            "[]",
            &["a.css", "sub/a.css", "sub/deep/a.css", "docs/a.css"],
        ),
        ("!sub/**", "[]", &["a.css", "a.b.css", "docs/a.css"]),
        ("!a.css", "[]", &["a.b.css"]),
        ("./a.css", "[]", &["a.css"]),
        (
            "**/*.css",
            "\"*.b.css\"",
            &["a.css", "sub/a.css", "sub/deep/a.css", "docs/a.css"],
        ),
        (
            "**/*.css",
            "\"a.css\"",
            &["a.b.css", "sub/a.css", "sub/deep/a.css", "docs/a.css"],
        ),
        (
            "**/*.css",
            "\"sub/**\"",
            &["a.css", "a.b.css", "docs/a.css"],
        ),
        ("*.css", "\"sub/**\"", &paths),
        ("*.css", "[\"a.css\"]", &["a.b.css"]),
    ];
    for (files, excluded, expected) in cases {
        let config = format!(
            r#"{{"overrides":[{{"files":"{files}","excludeFiles":{excluded},"options":{{"tabWidth":4}}}}]}}"#
        );
        let project = Project::new(&[(".prettierrc.json", &config)]);
        let resolver = project.resolver("");
        let hit: Vec<&str> = paths
            .into_iter()
            .filter(|path| {
                project
                    .format(&resolver, path, "a {\n  b: c;\n}\n")
                    .is_some_and(|out| out.contains("\n    b"))
            })
            .collect();
        assert_eq!(hit, *expected, "files {files}, excludeFiles {excluded}");
    }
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
fn biome_parser_options_accept_what_biome_accepts() {
    let project = Project::new(&[(
        "biome.json",
        r#"{
          "javascript": { "parser": { "unsafeParameterDecoratorsEnabled": true } },
          "json": { "parser": { "allowComments": true, "allowTrailingCommas": true } }
        }"#,
    )]);
    let resolver = project.resolver("");
    let class = "class A { constructor(@inject(B) private readonly b: B) {} }\n";
    assert_eq!(
        project.format(&resolver, "a.ts", class).as_deref(),
        Some("class A {\n\tconstructor(@inject(B) private readonly b: B) {}\n}\n")
    );
    assert_eq!(
        project
            .format(&resolver, "a.json", "{\n// c\n\"a\":1,}\n")
            .as_deref(),
        Some("{\n\t// c\n\t\"a\": 1\n}\n")
    );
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
fn files_biome_does_not_format_use_the_nearest_prettier_config() {
    let project = Project::new(&[
        (".prettierrc", "singleQuote: true\nuseTabs: true\n"),
        (
            "pkg/biome.json",
            r#"{
              "files": { "includes": ["**", "!**/*.vue"] },
              "formatter": { "indentStyle": "space", "indentWidth": 4 },
              "javascript": { "formatter": { "quoteStyle": "double" } }
            }"#,
        ),
    ]);
    let resolver = project.resolver("");
    assert_eq!(
        project
            .format(&resolver, "pkg/a.js", "function f(){return 'x'}\n")
            .as_deref(),
        Some("function f() {\n    return \"x\";\n}\n"),
        "biome formats js"
    );
    assert_eq!(
        project
            .format(&resolver, "pkg/a.scss", "a[x=\"y\"] { color: red; }\n")
            .as_deref(),
        Some("a[x='y'] {\n\tcolor: red;\n}\n"),
        "prettier formats scss"
    );
    assert_eq!(
        project
            .format(
                &resolver,
                "pkg/a.vue",
                "<script>\nconst a = \"x\"\n</script>\n"
            )
            .as_deref(),
        Some("<script>\nconst a = 'x';\n</script>\n"),
        "prettier formats vue that biome ignores"
    );
    assert_eq!(
        project
            .format(&resolver, "pkg/a.md", "# a\n\n*  b\n")
            .as_deref(),
        Some("# a\n\n- b\n"),
        "prettier formats markdown"
    );
    let css = project.format(&resolver, "pkg/a.css", "a[x='y'] { color: red; }\n");
    assert!(
        css.as_deref().is_some_and(|css| css.contains("\"y\"")),
        "biome formats css: {css:?}"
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
#[cfg(feature = "js")]
fn yaml_keeps_the_blank_lines_around_comments_after_an_anchor_or_a_tag() {
    for text in [
        "a: &a\n  # one\n\n  # two\n\n  b: 1\n",
        "a: &a\n  # one\n  # two\n\n  b: 1\n",
        "a: !!map\n  # one\n\n  # two\n  b: 1\n",
        "a: &a\n  # one\n\n  # two\n\n  - 1\n",
        "a: &a # one\n\n  b: 1\n",
        "a: &a # one\n  b: 1\n",
    ] {
        assert_eq!(format_default("a.yaml", text), text);
    }
    assert_eq!(
        format_default("a.yaml", "a: &a\n  # one\n\n\n\n  # two\n  b: 1\n"),
        "a: &a\n  # one\n\n  # two\n  b: 1\n"
    );
}

#[test]
#[cfg(feature = "js")]
fn rc_files_prettier_reads_as_yaml_are_formatted_like_prettier() {
    let options = Options::default();
    let format = |name: &str, text: &str| {
        let kind = Kind::detect(name).unwrap_or_else(|| panic!("{name} is not formatted"));
        format_text(Path::new(name), kind, text, &options).unwrap_or_else(|e| panic!("{e:#}"))
    };
    assert_eq!(
        format(".prettierrc", "{\"semi\":true,\n\"singleQuote\":true}"),
        "{ \"semi\": true, \"singleQuote\": true }\n"
    );
    assert_eq!(
        format(
            ".lintstagedrc",
            "{\"*.js\":\"eslint\",\n\"*.md\":\"prettier --write\"}"
        ),
        "{ \"*.js\": \"eslint\", \"*.md\": \"prettier --write\" }\n"
    );
    assert_eq!(
        format(
            ".stylelintrc",
            "{\n\t\"extends\": \"stylelint-config-standard\",\n\t\"rules\": {\"indentation\": 2}\n}"
        ),
        "{\n  \"extends\": \"stylelint-config-standard\",\n  \"rules\": { \"indentation\": 2 }\n}\n"
    );
    assert_eq!(
        format(".prettierrc", "semi:   true\nsingleQuote:  true"),
        "semi: true\nsingleQuote: true\n"
    );
    assert_eq!(
        format(".releaserc", "{\n  \"a\": 1,\n  \"b\": 2\n}\n"),
        "{ \"a\": 1, \"b\": 2 }\n"
    );
    assert_eq!(
        format(".clangd", "If:   {PathMatch: x}"),
        "If: { PathMatch: x }\n"
    );
}

#[test]
#[cfg(feature = "js")]
fn require_pragma_does_not_apply_to_plain_json() {
    let options = Options {
        require_pragma: Some(true),
        ..Options::default()
    };
    let format = |name: &str, text: &str| {
        let kind = Kind::detect(name).unwrap_or_else(|| panic!("{name}"));
        format_text(Path::new(name), kind, text, &options).unwrap_or_else(|e| panic!("{e:#}"))
    };
    for name in ["a.json", "tsconfig.json", ".babelrc"] {
        assert_eq!(format(name, "{\"a\" : 1}\n"), "{ \"a\": 1 }\n", "{name}");
    }
    assert_eq!(
        format("package.json", "{\"name\" : \"x\"}\n"),
        "{\"name\" : \"x\"}\n",
        "package.json untouched"
    );
    for name in ["a.jsonc", "a.json5"] {
        assert_eq!(format(name, "{\"a\" : 1}\n"), "{\"a\" : 1}\n", "{name}");
    }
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

#[test]
#[cfg(all(feature = "markup", feature = "js"))]
fn svelte_attribute_expressions_break_when_the_attribute_passes_the_print_width() {
    let flat = include_str!("../../tests/fixtures/svelte-attribute-width/input.svelte");
    let expected = include_str!("../../tests/fixtures/svelte-attribute-width/prettier.svelte");
    for semi in [true, false] {
        let options = Options {
            semi: Some(semi),
            single_quote: Some(true),
            ..Options::default()
        };
        let formatted = format_text(Path::new("a.svelte"), Kind::Svelte, flat, &options)
            .unwrap_or_else(|e| panic!("{e:#}"));
        let expected = if semi {
            expected.to_owned()
        } else {
            expected
                .replace("let a = 1;", "let a = 1")
                .replace("submitEverything(event);", "submitEverything(event)")
        };
        assert_eq!(formatted, expected, "semi {semi}");
        let again = format_text(Path::new("a.svelte"), Kind::Svelte, &formatted, &options)
            .unwrap_or_else(|e| panic!("{e:#}"));
        assert_eq!(again, expected, "second pass, semi {semi}");
    }
}

#[test]
#[cfg(all(feature = "markup", feature = "js"))]
fn svelte_template_literals_keep_the_column_their_text_sets() {
    let input = include_str!("../../tests/fixtures/svelte-attribute-width/template-input.svelte");
    let expected =
        include_str!("../../tests/fixtures/svelte-attribute-width/template-prettier.svelte");
    let options = Options {
        use_tabs: Some(true),
        single_quote: Some(true),
        ..Options::default()
    };
    for text in [input, expected] {
        let formatted = format_text(Path::new("a.svelte"), Kind::Svelte, text, &options)
            .unwrap_or_else(|e| panic!("{e:#}"));
        assert_eq!(formatted, expected);
    }
}

#[test]
#[cfg(feature = "markup")]
fn svelte_empty_elements_close_right_after_broken_attributes() {
    let text = "<div class=\"aaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbb\" id=\"cccccccccccccccccccccc\" title=\"ddd\"></div>\n<div class=\"a\"></div>\n";
    assert_eq!(
        format_default("a.svelte", text),
        "<div\n  class=\"aaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbb\"\n  id=\"cccccccccccccccccccccc\"\n  title=\"ddd\"\n></div>\n<div class=\"a\"></div>\n"
    );
}

#[test]
#[cfg(all(feature = "markup", feature = "js"))]
fn svelte_expressions_hold_quotes_and_braces_in_regexes_and_comments() {
    for text in [
        "<a\n  class={cn(\n    // the page's own style\n    \"one\",\n  )}\n></a>\n",
        "<a class={cn(/* it's } */ \"one\")}></a>\n",
        "<p>{text.replace(/['}]/g, \"\")}</p>\n",
        "<p>{one / 2} and {two / 3}, it's {(three + 1) / 4}</p>\n",
        "<p>{one /2} / {two}, it's</p>\n",
        "<p>{one /two}</p>\n",
        "<p>{one! / 2} and {two! / 3}, it's {items[0]! / 4} or {load()! / 5}</p>\n",
        "<p>{one++ / 2} and {two-- / 3}, it's</p>\n",
        "<p>{`${one ? \"}\" : `'${two}`}`}</p>\n",
        "{#each text.split(/ as '/) as part}\n  <p>{part}</p>\n{/each}\n",
        "{#each items.filter((item) => item !== \"}\") as item}\n  <p>{item}</p>\n{/each}\n",
        "{#await load(\"} then {\") then text}\n  <p>{text}</p>\n{/await}\n",
    ] {
        let once = format_default("a.svelte", text);
        for part in [
            "the page's own style",
            "it's",
            "/['}]/g",
            "/ as '/",
            "\"} then {\"",
        ] {
            assert_eq!(
                once.matches(part).count(),
                text.matches(part).count(),
                "{once}"
            );
        }
        assert_eq!(format_default("a.svelte", &once), once);
    }
}

#[cfg(feature = "js")]
struct Shape {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    config: &'static str,
    expected: &'static str,
}

#[cfg(feature = "js")]
const SHAPES: &[Shape] = &[
    Shape {
        name: "module.exports of a relative require",
        files: &[
            (
                "base.js",
                "module.exports = { semi: false, tabWidth: 4 };\n",
            ),
            (".prettierrc.js", "module.exports = require(\"./base\");\n"),
        ],
        config: ".prettierrc.js",
        expected: r#"{"semi":false,"tabWidth":4}"#,
    },
    Shape {
        name: "rest destructuring of a parent config",
        files: &[
            (
                ".prettierrc.js",
                "/** @type {import(\"prettier\").Config} */\nconst config = { semi: false, plugins: [\"prettier-plugin-toml\"] }\nmodule.exports = config\n",
            ),
            (
                "packages/codemod/.prettierrc.js",
                "const { plugins, ...config } = require(\"../../.prettierrc.js\")\nmodule.exports = config\n",
            ),
        ],
        config: "packages/codemod/.prettierrc.js",
        expected: r#"{"semi":false}"#,
    },
    Shape {
        name: "spread of a required preset with String.raw",
        files: &[
            (
                "config/preset.js",
                "module.exports = { semi: true, importOrder: [String.raw`^\\./__mocks__/.*$`, \"^[./]\"] };\n",
            ),
            (
                ".prettierrc.cjs",
                "const base = require(\"./config/preset\");\nmodule.exports = { ...base, printWidth: 110 };\n",
            ),
        ],
        config: ".prettierrc.cjs",
        expected: r#"{"semi":true,"importOrder":["^\\./__mocks__/.*$","^[./]"],"printWidth":110}"#,
    },
    Shape {
        name: "export default of a local const spreading an imported config",
        files: &[
            (
                "prettier.config.mjs",
                "const config = { arrowParens: \"always\", printWidth: 80 };\nexport default config;\n",
            ),
            (
                "www/prettier.config.mjs",
                "import baseConfig from \"../prettier.config.mjs\";\nconst config = { ...baseConfig, printWidth: 100, overrides: [{ files: \"*.astro\", options: { parser: \"astro\" } }] };\nexport default config;\n",
            ),
        ],
        config: "www/prettier.config.mjs",
        expected: r#"{"arrowParens":"always","printWidth":100,"overrides":[{"files":"*.astro","options":{"parser":"astro"}}]}"#,
    },
    Shape {
        name: "satisfies and as in a TypeScript config",
        files: &[(
            "prettier.config.ts",
            "import type { Config } from \"prettier\";\nconst base = { semi: false } satisfies Config;\nexport default { ...base, singleQuote: true } as Config;\n",
        )],
        config: "prettier.config.ts",
        expected: r#"{"semi":false,"singleQuote":true}"#,
    },
    Shape {
        name: "shared config package with an exports subpath",
        files: &[
            (
                "node_modules/@acme/style/package.json",
                r#"{"name":"@acme/style","exports":{"./prettier":{"require":"./prettier.cjs","import":"./prettier.mjs"}}}"#,
            ),
            (
                "node_modules/@acme/style/prettier.cjs",
                "module.exports = { printWidth: 120 };\n",
            ),
            (
                "node_modules/@acme/style/prettier.mjs",
                "export default { printWidth: 90 };\n",
            ),
            (
                "package.json",
                r#"{"name":"app","prettier":"@acme/style/prettier"}"#,
            ),
        ],
        config: "package.json",
        expected: r#"{"printWidth":120}"#,
    },
    Shape {
        name: "require of a package file without exports",
        files: &[
            (
                "node_modules/kcd-like/package.json",
                r#"{"name":"kcd-like","main":"index.js"}"#,
            ),
            (
                "node_modules/kcd-like/prettier.js",
                "module.exports = { arrowParens: \"avoid\", bracketSpacing: false };\n",
            ),
            (
                ".prettierrc.js",
                "module.exports = require(\"kcd-like/prettier\")\n",
            ),
        ],
        config: ".prettierrc.js",
        expected: r#"{"arrowParens":"avoid","bracketSpacing":false}"#,
    },
    Shape {
        name: "re-export of a workspace config package",
        files: &[
            (
                "node_modules/@acme/prettier-config/package.json",
                r#"{"name":"@acme/prettier-config","type":"module","exports":{".":"./src/index.js"}}"#,
            ),
            (
                "node_modules/@acme/prettier-config/src/index.js",
                "export default { semi: false, proseWrap: \"always\" }\n",
            ),
            (
                "prettier.config.mjs",
                "export { default } from \"@acme/prettier-config\"\n",
            ),
        ],
        config: "prettier.config.mjs",
        expected: r#"{"semi":false,"proseWrap":"always"}"#,
    },
    Shape {
        name: "named imports, member access and nullish fallbacks",
        files: &[
            (
                "scripts/paths.mjs",
                "export const esNext = [\"packages/*/src/**/*.js\"];\n",
            ),
            ("base.mjs", "export default { singleQuote: true };\n"),
            (
                "prettier.config.mjs",
                "import { esNext } from \"./scripts/paths.mjs\";\nimport base from \"./base.mjs\";\nexport default {\n  ...base,\n  printWidth: base.printWidth ?? 80,\n  overrides: [...(base.overrides ?? []), { files: esNext, options: { trailingComma: \"all\" } }],\n};\n",
            ),
        ],
        config: "prettier.config.mjs",
        expected: r#"{"singleQuote":true,"printWidth":80,"overrides":[{"files":["packages/*/src/**/*.js"],"options":{"trailingComma":"all"}}]}"#,
    },
    Shape {
        name: "plugin objects loaded with require",
        files: &[
            (
                "node_modules/fake-plugin/index.js",
                "module.exports = { languages: [], parsers: {} };\n",
            ),
            (
                ".prettierrc.cjs",
                "module.exports = { plugins: [require(\"fake-plugin\"), \"prettier-plugin-other\"], semi: false };\n",
            ),
        ],
        config: ".prettierrc.cjs",
        expected: r#"{"plugins":["[plugin object]","prettier-plugin-other"],"semi":false}"#,
    },
];

#[cfg(feature = "js")]
const NODE_SHAPES: &[Shape] = &[
    Shape {
        name: "a config computed by a function",
        files: &[(
            ".prettierrc.js",
            "module.exports = (() => ({ semi: false, printWidth: 70 + 10 }))();\n",
        )],
        config: ".prettierrc.js",
        expected: r#"{"semi":false,"printWidth":80}"#,
    },
    Shape {
        name: "a config filtering an imported list",
        files: &[
            (
                "base.mjs",
                "export default { plugins: [\"a\", \"prettier-plugin-sh\"], semi: false };\n",
            ),
            (
                "prettier.config.mjs",
                "import base from \"./base.mjs\";\nexport default { ...base, plugins: base.plugins.filter((p) => p !== \"prettier-plugin-sh\") };\n",
            ),
        ],
        config: "prettier.config.mjs",
        expected: r#"{"plugins":["a"],"semi":false}"#,
    },
];

#[cfg(feature = "js")]
#[test]
fn javascript_config_shapes_are_read_statically() {
    for shape in SHAPES {
        let project = Project::new(shape.files);
        let path = project.root().join(shape.config);
        let value = if shape.config.ends_with("package.json") {
            let package: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}")),
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let spec = package["prettier"].as_str().unwrap_or_default().to_owned();
            super::static_config::evaluate_external(&path, &spec)
        } else {
            super::static_config::evaluate(&path)
        }
        .unwrap_or_else(|e| panic!("{}: {e:#}", shape.name));
        let expected: serde_json::Value =
            serde_json::from_str(shape.expected).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(value, expected, "{}", shape.name);
    }
}

#[cfg(feature = "js")]
#[test]
fn configs_that_compute_options_are_not_guessed_statically() {
    let cases = [
        (
            "prettier.config.mjs",
            "export default createBaseConfig({ semi: false });\n",
        ),
        (
            ".prettierrc.js",
            "const config = { semi: false };\nconfig.semi = true;\nmodule.exports = config;\n",
        ),
        (
            ".prettierrc.js",
            "const base = Object.assign({}, { semi: false });\nmodule.exports = { printWidth: 100 };\n",
        ),
        (
            "prettier.config.mjs",
            "import base from \"./missing.mjs\";\nexport default { ...base };\n",
        ),
    ];
    for (name, text) in cases {
        let project = Project::new(&[(name, text)]);
        assert!(
            super::static_config::evaluate(&project.root().join(name)).is_err(),
            "{text} was read statically"
        );
    }
}

#[cfg(feature = "js")]
#[test]
fn resolved_javascript_configs_match_prettier() {
    let Some(prettier) = std::env::var_os("RASP_PARITY_PRETTIER") else {
        assert!(
            std::env::var_os("CI").is_none(),
            "RASP_PARITY_PRETTIER must point at the official prettier binary in CI"
        );
        return;
    };
    for shape in NODE_SHAPES {
        let project = Project::new(shape.files);
        assert!(
            super::static_config::evaluate(&project.root().join(shape.config)).is_err(),
            "{} needs node",
            shape.name
        );
    }
    let module = Path::new(&prettier)
        .parent()
        .and_then(Path::parent)
        .map_or_else(
            || panic!("prettier is not inside node_modules/.bin"),
            |modules| modules.join("prettier").join("index.mjs"),
        );
    let script = "const [, prettier, config, probe] = process.argv;\nconst { pathToFileURL } = require(\"node:url\");\nimport(pathToFileURL(prettier).href).then(async (p) => {\n  const options = await p.resolveConfig(probe, { config, editorconfig: false });\n  process.stdout.write(JSON.stringify(options, (key, value) => key === \"plugins\" && Array.isArray(value) ? value.map((x) => typeof x === \"string\" ? x : \"[plugin object]\") : value));\n});\n";
    for shape in SHAPES.iter().chain(NODE_SHAPES) {
        let project = Project::new(shape.files);
        let config = project.root().join(shape.config);
        let probe = config.with_file_name("zz-probe.unmatched");
        let output = std::process::Command::new("node")
            .arg("-e")
            .arg(script)
            .arg(&module)
            .arg(&config)
            .arg(&probe)
            .output()
            .unwrap_or_else(|e| panic!("node: {e}"));
        assert!(
            output.status.success(),
            "{}: {}",
            shape.name,
            String::from_utf8_lossy(&output.stderr)
        );
        let theirs: serde_json::Value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}"));
        let mut ours = super::discover::prettier_value(&config)
            .unwrap_or_else(|e| panic!("{}: {e:#}", shape.name))
            .unwrap_or_default();
        let expected: serde_json::Value =
            serde_json::from_str(shape.expected).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(ours, expected, "{}", shape.name);
        if let Some(map) = ours.as_object_mut() {
            drop(map.shift_remove("overrides"));
        }
        assert_eq!(ours, theirs, "{} differs from prettier", shape.name);
    }
}

fn node_on_path() -> bool {
    let found = std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(
        found || std::env::var_os("CI").is_none(),
        "node must be on PATH in CI"
    );
    found
}

#[test]
fn a_config_that_never_finishes_loading_is_stopped() {
    if !node_on_path() {
        return;
    }
    let project = Project::new(&[(".prettierrc.cjs", "while (true) {}\nmodule.exports = {};\n")]);
    let started = std::time::Instant::now();
    let result = super::node_config::run(
        &project.root().join(".prettierrc.cjs"),
        None,
        std::time::Duration::from_secs(1),
    );
    assert!(
        matches!(result, Err(super::node_config::NodeError::TimedOut(_))),
        "{result:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "node was stopped at the limit"
    );
}

#[test]
fn a_config_that_leaves_a_timer_running_still_loads() {
    if !node_on_path() {
        return;
    }
    let project = Project::new(&[(
        ".prettierrc.cjs",
        "setInterval(() => {}, 1000);\nmodule.exports = { semi: false };\n",
    )]);
    let result = super::node_config::run(
        &project.root().join(".prettierrc.cjs"),
        None,
        std::time::Duration::from_secs(20),
    );
    assert_eq!(
        result.ok(),
        Some(serde_json::json!({ "semi": false })),
        "node exits once the config is printed"
    );
}
