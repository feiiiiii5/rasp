#![cfg(feature = "js")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "support/tool_paths.rs"]
mod tool_paths;

fn oxlint() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_OXLINT") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) {
        "oxlint.exe"
    } else {
        "oxlint"
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(name))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("oxlint must be installed to run the parity tests"))
}

fn rasp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rasp"))
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

const PLAIN: &str = r#"debugger;
var unused = 1;
let count = 0;
if (count == null) {}
if (count === count) {}
console.log(typeof count === "bool");
eval("1");
const list = new Array(3);
if (list.indexOf(1) !== -1) {}
for (let i = 0; i < 10; i--) {}
const re = /a  b/;
const re2 = new RegExp("[");
function dup(a, a2) { return a; }
switch (count) { case 1: case 1: break; }
exports = {};
const loaded = new require("x");
export { re, re2, dup, loaded };
"#;

const TYPED: &str = "// @ts-ignore
const value: any = 1;
const maybe = (value as string | undefined)!;
namespace Legacy { export const x = 1; }
interface Empty {}
export function f(a: Array<number>): void { if (maybe) { return; } }
export type { Empty };
export { Legacy };
";

const JSX: &str = r##"import React from "react";
export function List({ items }) {
  return (
    <div style={{ color: "red" }} onClick={() => {}}>
      {items.map((item) => <span>{item}</span>)}
      <img src="a.png" />
      <a href="#">x</a>
      <button onClick={function () {}}>go</button>
    </div>
  );
}
export class Old extends React.Component {
  componentWillMount() {}
  render() { return <div dangerouslySetInnerHTML={{ __html: "x" }}>child</div>; }
}
"##;

const TEST: &str = r#"describe("suite", () => {
  test.only("focused", () => {});
  it("no assertion", () => { const x = 1; });
  test.skip("skipped", () => { expect(1).toBe(1); });
  it("dup", () => { expect(true).toBeTruthy(); });
  it("dup", () => { expect(1).toEqual(1); });
});
"#;

const MODULE: &str = r#"import { a } from "./dep.mjs";
import { a as b } from "./dep.mjs";
import fs from "fs";
import * as path from "node:path";
new Promise(async (resolve) => { resolve(1); });
Promise.resolve().then(() => {});
const p = new Promise((resolve, reject) => reject("bad"));
/**
 * @param {string} x
 * @returns
 */
export function doc(y) { return y; }
export { a, b, fs, path, p };
export default doc;
"#;

const DEP: &str = "export const a = 1;
";

const DIRECTIVES: &str = "// eslint-disable-next-line no-debugger
debugger;
debugger; // oxlint-disable-line no-debugger
/* eslint-disable no-console */
console.log(1);
/* eslint-enable no-console */
// eslint-disable-next-line no-unused-vars
const fine = 1;
// oxlint-disable-next-line no-empty
if (fine) {}
/* oxlint-disable eqeqeq */
if (fine == 2) {}
";

const NEXT: &str = r#"import Head from "next/head";
export default function Page() {
  return (
    <>
      <Head><title>t</title></Head>
      <img src="/a.png" />
      <a href="/about">about</a>
      <script src="https://example.com/x.js"></script>
    </>
  );
}
"#;

const VUE: &str = r#"<template>
  <div>{{ msg }}</div>
</template>
<script>
import { ref } from "@vue/runtime-dom";
export default {
  setup() { return { count: ref(0) }; },
  data() { debugger; return { msg: "hi" }; },
};
</script>
"#;

const FIXABLE: &str = r#"const a = [1, 2, 3];
if (a.indexOf(2) !== -1) {}
const b = a.filter((x) => x > 1)[0];
const c = typeof a === "undefined";
let d = 1;
d = d;
const e = !!a ? 1 : 2;
export { b, c, e };
"#;

const CONFIG: &str = r#"{
  "$schema": "./node_modules/oxlint/configuration_schema.json",
  "extends": ["./base.json"],
  "plugins": ["eslint", "typescript", "unicorn", "react", "react-perf", "jsx-a11y", "import", "jest", "vitest", "jsdoc", "node", "promise", "nextjs", "oxc", "vue"],
  "categories": { "correctness": "error", "suspicious": "warn", "perf": "warn" },
  "env": { "browser": true, "node": true, "es2024": true },
  "globals": { "myGlobal": "readonly", "writable": "writable" },
  "settings": {
    "react": { "version": "18.2.0" },
    "jsdoc": { "tagNamePreference": { "returns": "return" } },
    "next": { "rootDir": "app" }
  },
  "rules": {
    "no-console": "warn",
    "eqeqeq": ["error", "always"],
    "no-var": "error",
    "unicorn/prefer-includes": "warn",
    "typescript/no-explicit-any": "error",
    "import/no-duplicates": "error",
    "jsdoc/require-param": "warn",
    "promise/no-promise-in-callback": "warn"
  },
  "ignorePatterns": ["vendor/**", "**/*.min.js"],
  "overrides": [
    {
      "files": ["**/*.test.js"],
      "env": { "jest": true },
      "rules": { "jest/no-focused-tests": "error", "jest/expect-expect": "warn", "no-console": "off" }
    },
    {
      "files": ["app/**"],
      "plugins": ["nextjs"],
      "rules": { "nextjs/no-img-element": "error" }
    }
  ]
}
"#;

const BASE: &str = r#"{
  "rules": { "no-empty": "warn", "no-self-compare": "error" }
}
"#;

const NESTED: &str = r#"{
  "rules": { "no-debugger": "off", "no-unused-vars": "error" }
}
"#;

const ALT: &str = r#"{
  "plugins": ["react", "jsx-a11y"],
  "rules": { "react/jsx-key": "error", "jsx-a11y/alt-text": "error", "no-debugger": "warn" }
}
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(root, ".gitignore", "ignored/\n");
    write(root, ".oxlintrc.json", CONFIG);
    write(root, "base.json", BASE);
    write(root, "alt.json", ALT);
    write(root, "src/plain.js", PLAIN);
    write(root, "src/typed.ts", TYPED);
    write(root, "src/list.jsx", JSX);
    write(root, "src/suite.test.js", TEST);
    write(root, "src/module.mjs", MODULE);
    write(root, "src/dep.mjs", DEP);
    write(root, "src/directives.js", DIRECTIVES);
    write(root, "src/fixable.js", FIXABLE);
    write(root, "src/view.vue", VUE);
    write(root, "app/page.jsx", NEXT);
    write(root, "nested/.oxlintrc.json", NESTED);
    write(root, "nested/inner.js", PLAIN);
    write(root, "vendor/lib.js", PLAIN);
    write(root, "rasp.toml", "[files]\nvendored = true\n");
    write(root, "ignored/skip.js", PLAIN);
    write(root, "dist/app.min.js", PLAIN);
    dir
}

fn normalize(text: &[u8], root: &Path) -> String {
    let text = String::from_utf8_lossy(text);
    let root_text = root.to_string_lossy().into_owned();
    let mut out = text
        .replace(&root_text, "<root>")
        .replace(&root_text.replace('\\', "/"), "<root>");
    let canonical = root
        .canonicalize()
        .map_or_default(|p| p.to_string_lossy().into_owned());
    if !canonical.is_empty() {
        out = out
            .replace(&canonical, "<root>")
            .replace(&canonical.replace('\\', "/"), "<root>");
    }
    out.lines()
        .map(|line| {
            if line.starts_with("Finished in ") {
                line.split(" on ").nth(1).map_or_else(
                    || "Finished".to_owned(),
                    |rest| {
                        format!(
                            "Finished on {}",
                            rest.split(" using ").next().unwrap_or(rest)
                        )
                    },
                )
            } else if let Some((head, _)) = line.split_once("\"start_time\":") {
                format!("{head}\"start_time\": <time>")
            } else {
                line.replace("oxlint", "<bin>")
                    .replace("rasp lint", "<bin>")
                    .replace("<bin>.exe", "<bin>")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn snapshot(root: &Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = walk(root)
        .into_iter()
        .filter(|p| !p.components().any(|c| c.as_os_str() == ".git"))
        .map(|p| {
            (
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                std::fs::read_to_string(&p).unwrap_or_default(),
            )
        })
        .collect();
    files.sort();
    files
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

const AGENT_ENV: &[&str] = &[
    "GITHUB_ACTIONS",
    "AI_AGENT",
    "CLAUDECODE",
    "CLAUDE_CODE",
    "REPL_ID",
    "GEMINI_CLI",
    "CODEX_SANDBOX",
    "CODEX_THREAD_ID",
    "COPILOT_CLI",
    "OPENCODE",
    "JUNIE_DATA",
    "JUNIE_SHIM_PATH",
    "CURSOR_AGENT",
    "TERM_PROGRAM",
    "EDITOR",
];

fn run(program: &Path, prefix: &[&str], args: &[&str], cwd: &Path) -> Output {
    let mut command = Command::new(program);
    for key in AGENT_ENV {
        _ = command.env_remove(key);
    }
    command
        .args(prefix)
        .args(args)
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .env("OXLINT_TSGOLINT_PATH", cwd.join("missing-tsgolint"))
        .output()
        .unwrap()
}

fn compare(args: &[&str]) {
    compare_in(args, project);
}

const SCHEMA_FORMATS: [&str; 8] = [
    "json", "sarif", "junit", "gitlab", "github", "concise", "unix", "pylint",
];

const OWN_OUTPUT: [&str; 7] = [
    "--rules",
    "--print-config",
    "--init",
    "--help",
    "-h",
    "--version",
    "--lsp",
];

fn as_json(args: &[&str]) -> Option<Vec<String>> {
    if args.iter().any(|arg| OWN_OUTPUT.contains(arg)) {
        return None;
    }
    let mut out = Vec::new();
    let mut schema = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if matches!(*arg, "-f" | "--format") {
            let value = iter.next()?;
            schema |= SCHEMA_FORMATS.contains(value);
            out.extend([(*arg).to_owned(), "json".to_owned()]);
        } else if let Some(value) = arg.strip_prefix("--format=") {
            schema |= SCHEMA_FORMATS.contains(&value);
            out.push("--format=json".to_owned());
        } else {
            out.push((*arg).to_owned());
        }
    }
    schema.then_some(out)
}

type Finding = (String, String, u64, u64);

fn oxlint_findings(stdout: &[u8]) -> Vec<Finding> {
    let value: serde_json::Value = serde_json::from_slice(stdout).unwrap();
    let mut found: Vec<Finding> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let code = d["code"].as_str().unwrap_or("oxlint");
            let rule = match code.split_once('(') {
                Some((plugin, rest)) => format!(
                    "oxlint/{}/{}",
                    plugin.trim_start_matches("eslint-plugin-"),
                    rest.trim_end_matches(')')
                ),
                None => format!("oxlint/{code}"),
            };
            let span = &d["labels"][0]["span"];
            (
                rule,
                d["filename"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('\\', "/"),
                span["line"].as_u64().unwrap_or(1),
                span["column"].as_u64().unwrap_or(1),
            )
        })
        .collect();
    found.sort();
    found
}

fn rasp_findings(stdout: &[u8]) -> Vec<Finding> {
    let value: serde_json::Value = serde_json::from_slice(stdout).unwrap_or_else(|error| {
        panic!(
            "rasp printed no JSON report ({error}):\n{}",
            String::from_utf8_lossy(stdout)
        )
    });
    let mut found: Vec<Finding> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["rule"].as_str().unwrap().to_owned(),
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
            )
        })
        .collect();
    found.sort();
    found
}

fn compare_findings_in(args: &[&str], json: &[String], build: fn() -> tempfile::TempDir) {
    let json: Vec<&str> = json.iter().map(String::as_str).collect();
    let expected_dir = build();
    let actual_dir = build();
    let prefix = ["lint", "--threads", "1"];
    let expected = run(&oxlint(), &["--threads", "1"], &json, expected_dir.path());
    let report = run(&rasp_bin(), &prefix, &json, actual_dir.path());
    let actual = run(&rasp_bin(), &prefix, args, actual_dir.path());
    let label = args.join(" ");
    assert_eq!(
        rasp_findings(&report.stdout),
        oxlint_findings(&expected.stdout),
        "findings differ for `{label}`"
    );
    assert_eq!(
        actual.status.code(),
        expected.status.code(),
        "exit code differs for `{label}`"
    );
    assert_eq!(
        report.status.code(),
        expected.status.code(),
        "exit code of the json report differs for `{label}`"
    );
}

fn compare_in(args: &[&str], build: fn() -> tempfile::TempDir) {
    if let Some(json) = as_json(args) {
        compare_findings_in(args, &json, build);
        return;
    }
    let expected_dir = build();
    let actual_dir = build();
    let expected = run(&oxlint(), &["--threads", "1"], args, expected_dir.path());
    let chooses_format = args
        .iter()
        .any(|arg| matches!(*arg, "-f" | "--format") || arg.starts_with("--format="));
    let prefix: &[&str] = if chooses_format {
        &["lint", "--threads", "1"]
    } else {
        &["lint", "--threads", "1", "--format", "default"]
    };
    let actual = run(&rasp_bin(), prefix, args, actual_dir.path());
    let label = args.join(" ");
    assert_eq!(
        normalize(&actual.stdout, actual_dir.path()),
        normalize(&tool_paths::forward(&expected.stdout), expected_dir.path()),
        "stdout differs for `{label}`"
    );
    assert_eq!(
        normalize(&actual.stderr, actual_dir.path()),
        normalize(&expected.stderr, expected_dir.path()),
        "stderr differs for `{label}`"
    );
    assert_eq!(
        actual.status.code(),
        expected.status.code(),
        "exit code differs for `{label}`"
    );
    assert_eq!(
        snapshot(actual_dir.path()),
        snapshot(expected_dir.path()),
        "files differ after `{label}`"
    );
}

macro_rules! parity {
    ($($name:ident => [$($arg:expr),*];)*) => {
        $(
            #[test]
            fn $name() {
                compare(&[$($arg),*]);
            }
        )*
    };
}

parity! {
    default_run => [];
    explicit_paths => ["src/plain.js", "src/typed.ts"];
    directory_path => ["src"];
    deny_all => ["-D", "all"];
    category_mix => ["-W", "correctness", "-D", "suspicious", "-A", "no-debugger"];
    rule_filters => ["-A", "all", "-D", "no-debugger", "-W", "eqeqeq"];
    pedantic_style => ["-W", "pedantic", "-W", "style", "-W", "restriction"];
    nursery => ["-W", "nursery"];
    plugin_flags => ["--import-plugin", "--react-plugin", "--jsdoc-plugin", "--jest-plugin", "--vitest-plugin", "--jsx-a11y-plugin", "--nextjs-plugin", "--react-perf-plugin", "--promise-plugin", "--node-plugin", "--vue-plugin", "-D", "all"];
    disable_default_plugins => ["--disable-unicorn-plugin", "--disable-oxc-plugin", "--disable-typescript-plugin", "-D", "all"];
    alternate_config => ["-c", "alt.json"];
    alternate_config_long => ["--config=alt.json", "src/list.jsx"];
    format_default => ["--format", "default"];
    format_json => ["--format", "json"];
    format_stylish => ["--format", "stylish"];
    format_checkstyle => ["--format", "checkstyle"];
    format_github => ["--format", "github"];
    format_gitlab => ["--format", "gitlab"];
    format_junit => ["--format", "junit"];
    format_unix => ["--format", "unix"];
    format_sarif => ["-f", "sarif"];
    format_agent => ["-f", "agent"];
    quiet => ["--quiet"];
    silent => ["--silent"];
    max_warnings_zero => ["--max-warnings", "0"];
    max_warnings_high => ["--max-warnings=10000"];
    deny_warnings => ["--deny-warnings"];
    fix => ["--fix"];
    fix_suggestions => ["--fix-suggestions"];
    fix_dangerously => ["--fix-dangerously"];
    fix_with_filters => ["--fix", "-D", "all"];
    unused_directives => ["--report-unused-disable-directives"];
    unused_directives_severity => ["--report-unused-disable-directives-severity", "error"];
    unused_directives_warn => ["--report-unused-disable-directives-severity=warn", "-f", "json"];
    ignore_pattern => ["--ignore-pattern", "src/typed.ts"];
    no_ignore => ["--no-ignore"];
    no_ignore_kinds => ["--no-ignore=vcs,config"];
    ignore_path => ["--ignore-path", "base.json"];
    disable_nested => ["--disable-nested-config"];
    unmatched => ["--ignore-pattern", "**", "--no-error-on-unmatched-pattern"];
    unmatched_error => ["--ignore-pattern", "**"];
    missing_path => ["does-not-exist.js"];
    debug_files => ["--debug", "files"];
    rules_listing => ["--rules"];
    rules_listing_json => ["--rules", "--format", "json"];
    rules_listing_alt => ["--rules", "-c", "alt.json"];
    print_config => ["--print-config"];
    print_config_alt => ["--print-config", "-c", "alt.json", "-D", "no-var"];
    help => ["--help"];
    help_short => ["-h"];
    version => ["--version"];
    bad_flag => ["--no-such-flag"];
    bad_format => ["--format", "nope"];
    bad_config => ["-c", "missing.json"];
    severity_without_filter => ["--report-unused-disable-directives-severity", "nope"];
    type_aware_without_tsgolint => ["--type-aware"];
    type_check_without_type_aware => ["--type-check"];
}

#[test]
fn init_writes_the_same_config() {
    compare_in(&["--init"], || {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.js", "debugger;\n");
        dir
    });
}

#[test]
fn no_config_project() {
    compare_in(&[], || {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.js", PLAIN);
        write(dir.path(), "b.tsx", JSX);
        dir
    });
}

#[test]
fn eslintignore_is_respected() {
    compare_in(&[], || {
        let dir = project();
        write(dir.path(), ".eslintignore", "src/plain.js\n");
        dir
    });
}

#[test]
fn mixed_python_and_scripts_run_both() {
    let dir = project();
    write(dir.path(), "tool.py", "import os\n");
    let output = run(&rasp_bin(), &["lint"], &["--no-cache"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("F401"), "ruff ran: {stdout}");
    let output = run(&rasp_bin(), &["lint"], &["--deny-warnings"], dir.path());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("no-debugger"), "oxlint ran: {stdout}");
    assert!(
        stdout.contains("F401"),
        "ruff still runs beside --deny-warnings: {stdout}"
    );
}

#[test]
fn fixtures_reach_every_plugin() {
    let dir = project();
    let output = run(
        &rasp_bin(),
        &["lint"],
        &[
            "--import-plugin",
            "--react-plugin",
            "--jsdoc-plugin",
            "--jest-plugin",
            "--vitest-plugin",
            "--jsx-a11y-plugin",
            "--nextjs-plugin",
            "--react-perf-plugin",
            "--promise-plugin",
            "--node-plugin",
            "--vue-plugin",
            "-D",
            "all",
            "-f",
            "json",
        ],
        dir.path(),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let found = rasp_findings(&output.stdout);
    let mut seen: Vec<&str> = found
        .iter()
        .filter_map(|(rule, ..)| rule.split('/').nth(1))
        .collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(
        seen,
        [
            "eslint",
            "import",
            "jest",
            "jsdoc",
            "jsx-a11y",
            "next",
            "node",
            "oxc",
            "promise",
            "react",
            "react-perf",
            "typescript",
            "unicorn",
            "vitest",
            "vue",
        ],
        "{stdout}"
    );
}

fn lsp_initialize(program: &Path, prefix: &[&str], cwd: &Path) -> String {
    use std::io::Write as _;
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{},"rootUri":null}}"#;
    let mut child = Command::new(program)
        .args(prefix)
        .arg("--lsp")
        .current_dir(cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn lsp_initialize_matches() {
    let dir = project();
    let expected = lsp_initialize(&oxlint(), &[], dir.path());
    let actual = lsp_initialize(&rasp_bin(), &["lint"], dir.path());
    assert!(expected.contains("capabilities"), "{expected}");
    assert_eq!(actual, expected);
}
