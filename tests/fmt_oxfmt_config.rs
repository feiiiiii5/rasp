#![cfg(all(feature = "js", feature = "markup"))]

use std::path::Path;
use std::process::Command;

const SOURCE: &str = "const value = { first: \"one\", second: \"two\", third: \"three\", fourth: \"four\", fifth: 5 };
if (value) {
  run(value);
}
";

const TABS: &str =
    "const value = { first: 'one', second: 'two', third: 'three', fourth: 'four', fifth: 5 }
if (value) {
\trun(value)
}
";

const NARROW: &str = "const value = {
  first: \"one\",
  second: \"two\",
  third: \"three\",
  fourth: \"four\",
  fifth: 5,
};
if (value) {
  run(value);
}
";

const SVELTE: &str = "<script>\nlet a = \"b\";\n</script>\n<p>{ a }</p>\n";

fn format(root: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(root)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    text
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = project.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    project
}

fn expect(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let found = std::fs::read_to_string(root.join(name)).unwrap();
        assert_eq!(found, *text, "{name}");
    }
}

#[test]
fn options_overrides_and_ignored_files_apply() {
    let config = r#"{
  // the style of the project
  "semi": false,
  "singleQuote": true,
  "useTabs": true,
  "ignorePatterns": ["gen/**", "!gen/kept.ts"],
  "overrides": [
    { "files": ["lib/**"], "options": { "semi": true, "singleQuote": false, "useTabs": false, "printWidth": 60 } },
  ],
}
"#;
    for name in [".oxfmtrc.json", ".oxfmtrc.jsonc"] {
        let project = project(&[
            (name, config),
            ("a.ts", SOURCE),
            ("gen/b.ts", SOURCE),
            ("gen/kept.ts", SOURCE),
            ("lib/c.ts", SOURCE),
        ]);
        for _ in 0..2 {
            let text = format(project.path());
            assert!(!text.contains("not supported"), "{text}");
            expect(
                project.path(),
                &[
                    ("a.ts", TABS),
                    ("gen/b.ts", SOURCE),
                    ("gen/kept.ts", TABS),
                    ("lib/c.ts", NARROW),
                ],
            );
        }
    }
}

#[test]
fn a_config_module_is_read_without_its_package() {
    for name in ["oxfmt.config.ts", "oxfmt.config.mts"] {
        let config = "import { defineConfig } from 'oxfmt'\n\nconst quotes = { singleQuote: true }\n\nexport default defineConfig({\n\t...quotes,\n\tsemi: false,\n\tuseTabs: true,\n})\n";
        let project = project(&[(name, config), ("a.ts", SOURCE)]);
        drop(format(project.path()));
        expect(project.path(), &[("a.ts", TABS), (name, config)]);
    }
}

#[test]
fn the_width_is_100_unless_a_config_says_otherwise() {
    let project = project(&[
        (".oxfmtrc.json", "{}\n"),
        ("a.ts", SOURCE),
        ("b/.editorconfig", "[*]\nmax_line_length = 60\n"),
        ("b/a.ts", SOURCE),
        ("c/.oxfmtrc.json", "{ \"printWidth\": 60 }\n"),
        ("c/a.ts", SOURCE),
        ("d/.prettierrc", "{}\n"),
        ("d/a.ts", SOURCE),
    ]);
    drop(format(project.path()));
    expect(
        project.path(),
        &[
            ("a.ts", SOURCE),
            ("b/a.ts", SOURCE),
            ("c/a.ts", NARROW),
            ("d/a.ts", NARROW),
        ],
    );
}

#[test]
fn only_the_editorconfig_above_the_oxfmt_config_applies_and_its_width_is_a_number() {
    for (setting, expected) in [("60", NARROW), ("off", SOURCE)] {
        let editorconfig = format!("[*]\nmax_line_length = {setting}\n");
        let project = project(&[
            (".editorconfig", editorconfig.as_str()),
            (".oxfmtrc.json", "{}\n"),
            ("a.ts", SOURCE),
            ("b/.editorconfig", "[*]\nindent_style = tab\n"),
            ("b/a.ts", SOURCE),
            (
                "long.ts",
                "const names = [\"aaaaaaaaaaaaaaaaaaaa\", \"bbbbbbbbbbbbbbbbbbbbbbbbb\", \"cccccccccccccccccccccccc\", \"ddddddd\"];\n",
            ),
        ]);
        drop(format(project.path()));
        expect(
            project.path(),
            &[
                ("a.ts", expected),
                ("b/a.ts", expected),
                (
                    "long.ts",
                    "const names = [\n  \"aaaaaaaaaaaaaaaaaaaa\",\n  \"bbbbbbbbbbbbbbbbbbbbbbbbb\",\n  \"cccccccccccccccccccccccc\",\n  \"ddddddd\",\n];\n",
                ),
            ],
        );
    }
}

#[test]
fn svelte_files_are_formatted_only_when_the_config_asks_for_it() {
    let indented = "<script>\n  let a = \"b\";\n</script>\n\n<p>{a}</p>\n";
    let flush = "<script>\nlet a = \"b\";\n</script>\n\n<p>{a}</p>\n";
    for (config, expected) in [
        ("{}", SVELTE),
        ("{ \"svelte\": false }", SVELTE),
        ("{ \"svelte\": true }", indented),
        ("{ \"svelte\": { \"indentScriptAndStyle\": false } }", flush),
        (
            "{ \"overrides\": [{ \"files\": [\"*.svelte\"], \"options\": { \"svelte\": {} } }] }",
            indented,
        ),
    ] {
        let project = project(&[(".oxfmtrc.json", config), ("A.svelte", SVELTE)]);
        drop(format(project.path()));
        expect(project.path(), &[("A.svelte", expected)]);
    }
}

#[test]
fn an_option_without_support_is_reported() {
    let project = project(&[
        (
            ".oxfmtrc.json",
            "{ \"sortImports\": {}, \"jsdoc\": false, \"requirePragma\": true, \"parser\": \"babel\", \"svelte\": { \"sortOrder\": \"none\" } }\n",
        ),
        ("a.ts", NARROW),
        ("a.css", "a { b:c }\n"),
    ]);
    let text = format(project.path());
    expect(
        project.path(),
        &[("a.ts", NARROW), ("a.css", "a {\n  b: c;\n}\n")],
    );
    for (option, reported) in [
        ("`sortImports`", true),
        ("`requirePragma`", true),
        ("`parser`", true),
        ("`svelte.sortOrder`", true),
        ("`jsdoc`", false),
    ] {
        assert_eq!(text.contains(option), reported, "{option}\n{text}");
    }
}

#[test]
fn each_member_of_a_broken_union_has_its_line() {
    let source = "type Kind = 'aaaaaaaaaaaaaaaaaaa' | 'bbbbbbbbbbbbbbbbbbbbbbbbbb' | 'ccccccccccccccccc' | 'ddddddddddd';\n";
    let oxfmt = "type Kind =\n  | 'aaaaaaaaaaaaaaaaaaa'\n  | 'bbbbbbbbbbbbbbbbbbbbbbbbbb'\n  | 'ccccccccccccccccc'\n  | 'ddddddddddd';\n";
    let prettier = "type Kind =\n  'aaaaaaaaaaaaaaaaaaa' | 'bbbbbbbbbbbbbbbbbbbbbbbbbb' | 'ccccccccccccccccc' | 'ddddddddddd';\n";
    for (name, expected) in [(".oxfmtrc.json", oxfmt), (".prettierrc", prettier)] {
        let project = project(&[
            (name, "{ \"singleQuote\": true, \"printWidth\": 95 }\n"),
            ("a.ts", source),
        ]);
        drop(format(project.path()));
        expect(project.path(), &[("a.ts", expected)]);
    }
}

#[test]
fn a_union_after_a_comment_stays_on_one_line() {
    let source = "type A =\n  // own\n  B | C;\ntype D = [\n  // own\n  B | C,\n  D,\n];\n";
    let project = project(&[(".oxfmtrc.json", "{}\n"), ("a.ts", source)]);
    drop(format(project.path()));
    expect(project.path(), &[("a.ts", source)]);
}

#[test]
fn an_oxfmt_config_wins_over_a_prettier_config_beside_it() {
    let project = project(&[
        (".oxfmtrc.json", "{ \"singleQuote\": true }\n"),
        (".prettierrc", "{ \"semi\": false }\n"),
        ("a.ts", "let a = \"b\";\n"),
        ("b/.prettierrc", "{ \"semi\": false }\n"),
        ("b/a.ts", "let a = \"b\";\n"),
    ]);
    drop(format(project.path()));
    expect(
        project.path(),
        &[("a.ts", "let a = 'b';\n"), ("b/a.ts", "let a = \"b\"\n")],
    );
}
