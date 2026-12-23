use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap()
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn messages(out: &Output) -> Vec<String> {
    let report: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}{}", text(&out.stdout), text(&out.stderr)));
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            format!(
                "{} {}:{} {}",
                d["rule"].as_str().unwrap(),
                d["path"].as_str().unwrap(),
                d["line"],
                d["message"].as_str().unwrap()
            )
        })
        .collect()
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (path, content) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    dir
}

fn assert_clean(dir: &Path, file: &str, origin: &str) {
    let out = rasp(dir, &["schema", "validate", file, "--format", "json"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{origin}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    let found = messages(&out);
    assert!(found.is_empty(), "{origin}: {found:#?}");
}

fn site_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            site_files(&path, found);
        } else if path
            .extension()
            .is_some_and(|ext| ext == "astro" || ext == "ts")
        {
            found.push(path);
        }
    }
}

fn unescape_html(block: &str) -> String {
    block
        .replace("{\"{\"}", "{")
        .replace("{\"}\"}", "}")
        .replace("&lbrace;", "{")
        .replace("&rbrace;", "}")
        .replace("&#123;", "{")
        .replace("&#125;", "}")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn hex_char(digits: &str) -> char {
    char::from_u32(u32::from_str_radix(digits, 16).unwrap()).unwrap()
}

fn js_string(source: &str) -> Option<String> {
    let mut chars = source.chars();
    let quote = chars.next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == quote {
            return Some(out);
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            '\n' => {}
            'x' => out.push(hex_char(&chars.by_ref().take(2).collect::<String>())),
            'u' => {
                let rest = chars.as_str();
                if let Some(braced) = rest.strip_prefix('{') {
                    let (digits, after) = braced.split_once('}')?;
                    out.push(hex_char(digits));
                    chars = after.chars();
                } else {
                    out.push(hex_char(&chars.by_ref().take(4).collect::<String>()));
                }
            }
            other => out.push(other),
        }
    }
    None
}

fn string_fields(page: &str, field: &str) -> Vec<String> {
    page.split(field)
        .skip(1)
        .filter_map(|chunk| js_string(chunk.trim_start()))
        .collect()
}

fn object_title<'a>(head: &'a str, tail: &'a str) -> Option<String> {
    let object = head
        .rfind('{')
        .and_then(|start| head.get(start..))
        .unwrap_or(head);
    let tail = tail.split_once('}').map_or(tail, |(inside, _)| inside);
    [object, tail].iter().find_map(|part| {
        let (_, rest) = part.split_once("title:")?;
        js_string(rest.trim_start())
    })
}

fn code_fields(page: &str) -> Vec<String> {
    page.match_indices("code:")
        .filter_map(|(index, field)| {
            let rest = page.get(index + field.len()..)?.trim_start();
            let text = js_string(rest)?;
            let title = object_title(page.get(..index)?, literal_tail(rest).unwrap_or_default());
            Some(match title {
                Some(title) => format!("# {title}\n{text}"),
                None => text,
            })
        })
        .collect()
}

fn literal_tail(source: &str) -> Option<&str> {
    let mut chars = source.char_indices();
    let (_, quote) = chars.next()?;
    let mut escaped = false;
    for (index, c) in chars {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return source.get(index + c.len_utf8()..);
        }
    }
    None
}

fn pre_title(attributes: &str) -> Option<&str> {
    let (_, rest) = attributes.split_once("data-title=\"")?;
    rest.split_once('"').map(|(title, _)| title)
}

fn pre_blocks(page: &str) -> Vec<String> {
    page.split("<pre")
        .skip(1)
        .filter_map(|chunk| {
            let (attributes, rest) = chunk.split_once("><code>")?;
            if attributes.contains('>') {
                return None;
            }
            let (block, _) = rest.split_once("</code></pre>")?;
            let text = match block.strip_prefix('{') {
                Some(literal) if literal.starts_with('`') => js_string(literal)?,
                Some(_) => return None,
                None => unescape_html(block),
            };
            Some(match pre_title(attributes) {
                Some(title) => format!("# {title}\n{text}"),
                None => text,
            })
        })
        .collect()
}

fn code_blocks(relative: &str, page: &str) -> Vec<String> {
    let mut blocks = string_fields(page, "optionExample:");
    if relative != "site/src/data/rules.ts" {
        blocks.extend(code_fields(page));
    }
    if Path::new(relative)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("astro"))
    {
        blocks.extend(pre_blocks(page));
    }
    blocks
        .into_iter()
        .map(|block| block.replace("${rule.id}", "no-em-dash"))
        .collect()
}

const OTHER_FILES: &[&str] = &["[tool.", "[package.", "[mcp_servers.", "[sqruff]"];

fn first_line(block: &str) -> Option<&str> {
    block
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
}

fn looks_like_toml(block: &str) -> bool {
    let Some(line) = first_line(block) else {
        return false;
    };
    let is_header = line.starts_with('[')
        && line.ends_with(']')
        && line
            .chars()
            .nth(1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '[' | '"' | '\'' | '_'));
    let is_key = line.split_once(" = ").is_some_and(|(key, _)| {
        !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '"' | '\''))
    });
    is_header || is_key
}

fn file_parts(block: &str) -> Vec<(Option<String>, String)> {
    let mut parts: Vec<(Option<String>, String)> = vec![(None, String::new())];
    for line in block.lines() {
        let named = line
            .strip_prefix("# ")
            .and_then(|rest| rest.split_whitespace().next())
            .filter(|word| {
                Path::new(word)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            });
        if let Some(name) = named {
            parts.push((Some(name.to_owned()), String::new()));
            continue;
        }
        if let Some((_, text)) = parts.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    parts
        .into_iter()
        .filter(|(name, text)| name.is_some() || !text.trim().is_empty())
        .collect()
}

fn is_rasp_toml(name: Option<&str>, text: &str) -> bool {
    name.map_or_else(
        || {
            looks_like_toml(text)
                && !first_line(text)
                    .is_some_and(|line| OTHER_FILES.iter().any(|other| line.starts_with(other)))
        },
        |path| {
            let file = path.rsplit('/').next().unwrap_or(path);
            file == "rasp.toml" || file == ".rasp.toml"
        },
    )
}

fn doc_examples() -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    site_files(&repo().join("site/src"), &mut files);
    files.sort();
    let mut examples = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(repo())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let page = std::fs::read_to_string(&file).unwrap();
        for (index, block) in code_blocks(&relative, &page).into_iter().enumerate() {
            for (name, text) in file_parts(&block) {
                if is_rasp_toml(name.as_deref(), &text) {
                    let origin = format!("{relative} block {}", index + 1);
                    examples.push((relative.clone(), origin, text));
                }
            }
        }
    }
    examples
}

const EXAMPLES_PER_PAGE: &[(&str, usize)] = &[
    ("site/src/data/guides/audit.ts", 1),
    ("site/src/data/guides/check.ts", 2),
    ("site/src/data/guides/deadcode.ts", 1),
    ("site/src/data/guides/env.ts", 3),
    ("site/src/data/guides/fmt.ts", 2),
    ("site/src/data/guides/hook.ts", 1),
    ("site/src/data/guides/hooks.ts", 1),
    ("site/src/data/guides/i18n.ts", 1),
    ("site/src/data/guides/lint.ts", 2),
    ("site/src/data/guides/loc.ts", 1),
    ("site/src/data/guides/run.ts", 1),
    ("site/src/data/guides/schema.ts", 2),
    ("site/src/data/guides/spell.ts", 3),
    ("site/src/data/rules.ts", 4),
    ("site/src/pages/docs/agents.astro", 2),
    ("site/src/pages/docs/ci.astro", 1),
    ("site/src/pages/docs/configuration.astro", 10),
    ("site/src/pages/docs/env.astro", 3),
    ("site/src/pages/docs/hooks.astro", 6),
    ("site/src/pages/docs/index.astro", 1),
    ("site/src/pages/docs/languages.astro", 8),
    ("site/src/pages/docs/maintaining-config.astro", 10),
    ("site/src/pages/docs/monorepos.astro", 3),
    ("site/src/pages/docs/rules/[id].astro", 2),
    ("site/src/pages/docs/rules/index.astro", 1),
    ("site/src/pages/docs/schemas.astro", 5),
];

#[test]
fn committed_schema_matches_the_generated_one() {
    let out = rasp(&repo(), &["schema"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let committed = std::fs::read_to_string(repo().join("schema/rasp.schema.json")).unwrap();
    assert!(
        text(&out.stdout) == committed,
        "schema/rasp.schema.json is stale; regenerate it with `cargo run -- schema > schema/rasp.schema.json`"
    );
    let schema: Value = serde_json::from_str(&committed).unwrap();
    assert_eq!(schema["title"], "rasp.toml", "title");
    assert_eq!(schema["additionalProperties"], false, "unknown keys");
}

#[test]
fn committed_page_list_schema_matches_the_generated_one() {
    let out = rasp(&repo(), &["schema", "audit-urls"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let committed = std::fs::read_to_string(repo().join("schema/audit-urls-v1.json")).unwrap();
    assert!(
        text(&out.stdout) == committed,
        "schema/audit-urls-v1.json is stale; regenerate it with `cargo run -- schema audit-urls > schema/audit-urls-v1.json`"
    );
}

#[test]
fn page_lists_are_checked_against_their_schema() {
    let dir = project(&[
        (
            "good.json",
            r#"["/a/", {"url": "/b/", "name": "B", "form-factors": ["mobile"], "budgets": {"seo": 1, "mobile": {"lcp": 2500}}}]"#,
        ),
        ("bad.json", r#"[{"link": "/b/"}]"#),
    ]);
    let schema = repo().join("schema/audit-urls-v1.json");
    let check = |file: &str| {
        rasp(
            dir.path(),
            &[
                "schema",
                "validate",
                "--schema",
                schema.to_str().unwrap(),
                file,
            ],
        )
    };
    let good = check("good.json");
    assert_eq!(good.status.code(), Some(0), "{}", text(&good.stdout));
    let bad = check("bad.json");
    assert_eq!(bad.status.code(), Some(1), "{}", text(&bad.stdout));
}

#[test]
fn repository_configs_validate_cleanly() {
    for file in ["rasp.toml", "tests/fixtures/action/rasp.toml"] {
        assert_clean(&repo(), file, file);
    }
}

#[test]
fn every_documented_rasp_toml_example_validates() {
    let examples = doc_examples();
    let mut counts = std::collections::BTreeMap::new();
    for (page, _, _) in &examples {
        *counts.entry(page.as_str()).or_insert(0_usize) += 1;
    }
    let expected: std::collections::BTreeMap<&str, usize> =
        EXAMPLES_PER_PAGE.iter().copied().collect();
    assert_eq!(counts, expected, "rasp.toml examples per page");
    for (_, origin, example) in &examples {
        let dir = project(&[("rasp.toml", example)]);
        assert_clean(dir.path(), "rasp.toml", origin);
    }
}

#[test]
fn misspelled_keys_and_wrong_types_are_reported_with_their_path() {
    let dir = project(&[("rasp.toml", "preset = \"recommended\"\n")]);
    let package = dir.path().join("pkg");
    std::fs::create_dir_all(&package).unwrap();
    let cases = [
        (
            "prest = \"strict\"\n",
            "schema pkg/rasp.toml:1 /: Additional properties are not allowed ('prest' was unexpected) (rasp schema)",
        ),
        (
            "[agents]\nautofx = true\n",
            "schema pkg/rasp.toml:2 /agents: Additional properties are not allowed ('autofx' was unexpected)",
        ),
        (
            "[rules]\nno-em-dash = \"fatal\"\n",
            "schema pkg/rasp.toml:2 /rules/no-em-dash:",
        ),
        (
            "[audit.web]\nruns = \"three\"\n",
            "schema pkg/rasp.toml:2 /audit/web/runs: \"three\" is not of type \"integer\"",
        ),
        (
            "[[hooks.pre-commit.commands]]\nrun = \"make\"\nglob = 3\n",
            "schema pkg/rasp.toml:3 /hooks/pre-commit/commands/0/glob:",
        ),
        (
            "[audit.web.budgets.resources]\nscript = { size = \"2 parsecs\" }\n",
            "schema pkg/rasp.toml:2 /audit/web/budgets/resources/script/size:",
        ),
        (
            "[loc]\nsort = \"size\"\n",
            "schema pkg/rasp.toml:2 /loc/sort:",
        ),
        (
            "[loc]\ntypes = [\"Rust\", \"Klingon\"]\n",
            "schema pkg/rasp.toml:2 /loc/types/1:",
        ),
        (
            "[i18n]\nkey-separator = 3\n",
            "schema pkg/rasp.toml:2 /i18n/key-separator: *** is not of type",
        ),
        ("[loc]\ncolumns = 80.0\n", "/loc/columns:"),
        (
            "[pipelines.ci]\ntasks = []\nparallel = 4.0\n",
            "/pipelines/ci/parallel:",
        ),
        (
            "[audit.web.budgets.resources]\ntotal = { size = 1024.0 }\n",
            "/audit/web/budgets/resources/total/size:",
        ),
        (
            "[lint.cpp]\ncompile_comands = \"build\"\n",
            "/lint/cpp: Additional properties are not allowed",
        ),
        ("[lint.java]\nengine = \"spotbugs\"\n", "/lint/java/engine:"),
        ("[lint.links]\nonline = \"yes\"\n", "/lint/links/online:"),
        (
            "[lint.terraform]\nconfg = \".tflint.hcl\"\n",
            "/lint/terraform: Additional properties are not allowed",
        ),
        (
            "[fmt.shell]\nlanguage_dialect = \"klingon\"\n",
            "/fmt/shell/language_dialect:",
        ),
        (
            "[fmt.shell]\nindnt = 4\n",
            "/fmt/shell: Additional properties are not allowed",
        ),
        (
            "[fmt.go]\nsimplfy = true\n",
            "/fmt/go: Additional properties are not allowed",
        ),
        ("[fmt.java]\nstyle = \"gnu\"\n", "/fmt/java/style:"),
        (
            "[fmt]\nline_width = 80\n",
            "/fmt: Additional properties are not allowed",
        ),
        ("[fmt.javascript]\nsemi = \"no\"\n", "/fmt/javascript/semi:"),
        (
            "[[fmt.overrides]]\nfiles = [\"legacy/**\"]\noptions = { tab_size = 2 }\n",
            "/fmt/overrides/0/options: Additional properties are not allowed",
        ),
    ];
    for (config, expected) in cases {
        std::fs::write(package.join("rasp.toml"), config).unwrap();
        let rejected = rasp(&package, &["check", "--format", "json"]);
        assert_eq!(
            rejected.status.code(),
            Some(2),
            "the config parser must reject {config:?} too: {}",
            text(&rejected.stdout)
        );
        let out = rasp(
            dir.path(),
            &["schema", "validate", "pkg/rasp.toml", "--format", "json"],
        );
        assert_eq!(out.status.code(), Some(1), "{config:?}");
        let found = messages(&out);
        assert!(
            found.iter().any(|m| m.contains(expected)),
            "missing `{expected}` for {config:?} in {found:#?}"
        );
    }
}

#[test]
fn accepted_spellings_validate_like_the_config_parser() {
    let dir = project(&[(
        "rasp.toml",
        "[rules]\nno-em-dash = \"warning\"\nmax-lines = { level = \"warning\", max = 500 }\n[loc]\nsort = \"Lines\"\ntypes = [\"Rust\", \"Python\"]\n[audit.web.budgets.resources]\ntotal = { size = \"1.5mb\", count = 3 }\nscript = { size = 300 }\n[hooks.commit-msg]\nconventional = { types = [\"feat\"] }\n[[hooks.pre-commit.commands]]\nrun = \"make\"\nglob = \"*.rs\"\nskip = [\"merge\"]\n[tasks.build]\nrun = \"make\"\ninputs = \"src/**\"\nworkspaces = [\"web\"]\n[fmt]\nprint_width = 100\ntrailing_comma = \"es5\"\n[fmt.python]\nprint_width = 88\n[fmt.shell]\nindent = 4\nswitch_case_indent = true\nlanguage_dialect = \"bash\"\n[fmt.go]\nsimplify = true\n[fmt.java]\nstyle = \"aosp\"\nruntime = \"jvm\"\nsort_imports = false\n[[fmt.overrides]]\nfiles = [\"legacy/**\"]\noptions = { tab_width = 4 }\n[lint.python]\nselect = [\"E\"]\nline-length = 100\n[lint.cpp]\nchecks = \"-*,bugprone-*\"\n[lint.java]\nengine = \"pmd\"\n[lint.terraform]\nconfig = \".tflint.hcl\"\n[lint.links]\nmax_cache_age = \"2d\"\nmax_retries = 3\n",
    )]);
    let accepted = rasp(dir.path(), &["tasks"]);
    assert_eq!(
        accepted.status.code(),
        Some(0),
        "{}",
        text(&accepted.stderr)
    );
    assert_clean(dir.path(), "rasp.toml", "accepted spellings");
}

#[test]
fn child_configs_may_leave_out_keys_they_inherit() {
    let root = "[tasks.build]\nrun = \"true\"\n[tasks.publish]\nrun = \"true\"\n[pipelines.release]\ntasks = [\"build\", \"publish\"]\n[i18n.translate.agents.mine]\ncommand = [\"translate\"]\n";
    let child =
        "[pipelines.release]\nfail_fast = false\n[i18n.translate.agents.mine]\nstdin = true\n";
    let dir = project(&[("rasp.toml", root), ("pkg/rasp.toml", child)]);
    let loaded = rasp(&dir.path().join("pkg"), &["tasks"]);
    assert_eq!(loaded.status.code(), Some(0), "{}", text(&loaded.stderr));
    assert_clean(dir.path(), "pkg/rasp.toml", "child config");

    let alone = project(&[("rasp.toml", child)]);
    let rejected = rasp(alone.path(), &["tasks"]);
    assert_eq!(
        rejected.status.code(),
        Some(2),
        "{}",
        text(&rejected.stdout)
    );
    assert!(
        text(&rejected.stderr).contains("missing field"),
        "{}",
        text(&rejected.stderr)
    );
}

#[test]
fn rasp_schema_applies_alongside_user_mappings() {
    let dir = project(&[
        (
            "rasp.toml",
            "[[schema.mappings]]\nfiles = \"**/*.toml\"\nschema = \"schemas/any.json\"\n",
        ),
        ("schemas/any.json", "{}"),
        ("pkg/rasp.toml", "prest = \"strict\"\n"),
    ]);
    let out = rasp(
        dir.path(),
        &["schema", "validate", "pkg/rasp.toml", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let found = messages(&out);
    assert!(
        found
            .iter()
            .any(|m| m.contains("'prest' was unexpected") && m.ends_with("(rasp schema)")),
        "{found:#?}"
    );
}

#[test]
fn a_broken_project_config_is_reported_with_every_error() {
    let dir = project(&[
        (
            "rasp.toml",
            "[pipelines.ci]\ntasks = \"check\"\nparallel = 0\n",
        ),
        (
            "s.json",
            "{\"type\":\"object\",\"properties\":{\"port\":{\"type\":\"integer\"}}}",
        ),
        ("app.json", "{\"$schema\":\"./s.json\",\"port\":\"x\"}"),
    ]);
    let out = rasp(
        dir.path(),
        &["schema", "validate", "rasp.toml", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let found = messages(&out);
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("schema rasp.toml:2 /pipelines/ci/tasks:")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|m| m.starts_with("schema rasp.toml:3 /pipelines/ci/parallel:")),
        "{found:#?}"
    );
    let other = rasp(
        dir.path(),
        &["schema", "validate", "app.json", "--format", "json"],
    );
    assert_eq!(other.status.code(), Some(1), "{}", text(&other.stderr));
    assert!(
        messages(&other)
            .iter()
            .any(|m| m.starts_with("schema app.json:1 /port:")),
        "{:#?}",
        messages(&other)
    );
}

#[test]
fn the_schema_rejects_names_and_limits_the_config_parser_rejects() {
    let dir = project(&[]);
    let cases = [
        (
            "[hooks.pre-commit]\nparallel = true\n\n[[hooks.pre_commit.commands]]\nrun = \"make\"\n",
            "schema rasp.toml:4 /hooks: \"pre_commit\" is not one of",
            "is not a git hook",
        ),
        (
            "[pipelines.ci]\ntasks = [\"check\"]\nparallel = 0\n",
            "schema rasp.toml:3 /pipelines/ci/parallel:",
            "use 1 or more",
        ),
        (
            "[pipelines.ci]\ntasks = []\n",
            "schema rasp.toml:2 /pipelines/ci/tasks:",
            "has no tasks",
        ),
        (
            "[tasks.ok]\nrun = \"true\"\n\n[tasks.\"a#b\"]\nrun = \"true\"\n",
            "schema rasp.toml:4 /tasks: \"a#b\" does not match",
            "may not be empty",
        ),
        (
            "[tasks.\"^x\"]\nrun = \"true\"\n",
            "schema rasp.toml:1 /tasks: \"^x\" does not match",
            "may not be empty",
        ),
        (
            "[tasks.\"\"]\nrun = \"true\"\n",
            "schema rasp.toml:1 /tasks: \"\" does not match",
            "may not be empty",
        ),
    ];
    for (config, expected, parser) in cases {
        std::fs::write(dir.path().join("rasp.toml"), config).unwrap();
        let rejected = rasp(dir.path(), &["check", "--format", "json"]);
        assert_eq!(rejected.status.code(), Some(2), "{config:?}");
        assert!(
            text(&rejected.stderr).contains(parser),
            "{config:?}: {}",
            text(&rejected.stderr)
        );
        let out = rasp(
            dir.path(),
            &["schema", "validate", "rasp.toml", "--format", "json"],
        );
        assert_eq!(out.status.code(), Some(1), "{config:?}");
        let found = messages(&out);
        assert!(
            found.iter().any(|m| m.starts_with(expected)),
            "missing `{expected}` for {config:?} in {found:#?}"
        );
    }
}

#[test]
fn a_root_schema_key_does_not_trip_closed_schemas() {
    let dir = project(&[
        (
            "app.schema.json",
            "{\"type\":\"object\",\"properties\":{\"port\":{\"type\":\"integer\"},\"nested\":{\"type\":\"object\",\"additionalProperties\":false}},\"additionalProperties\":false}",
        ),
        ("a.json", "{\"$schema\":\"./app.schema.json\",\"port\":2}\n"),
        (
            "b.jsonc",
            "{\n  // linked for the editor\n  \"$schema\": \"./app.schema.json\",\n  \"port\": 2,\n}\n",
        ),
        (
            "c.json",
            "{\"$schema\":\"./app.schema.json\",\"port\":2,\"nested\":{\"$schema\":\"x\"}}\n",
        ),
    ]);
    assert_clean(dir.path(), "a.json", "json");
    assert_clean(dir.path(), "b.jsonc", "jsonc");
    let out = rasp(
        dir.path(),
        &["schema", "validate", "c.json", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let found = messages(&out);
    assert!(
        found.iter().any(|m| m
            .contains("/nested: Additional properties are not allowed ('$schema' was unexpected)")),
        "{found:#?}"
    );
}
