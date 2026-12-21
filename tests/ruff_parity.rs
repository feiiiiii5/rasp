#![cfg(feature = "python")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[path = "support/tool_paths.rs"]
mod tool_paths;

fn ruff() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_RUFF") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) { "ruff.exe" } else { "ruff" };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(name))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("ruff must be installed to run the parity tests"))
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

const NOTEBOOK: &str = r##"{
 "cells": [
  {
   "cell_type": "code",
   "execution_count": null,
   "metadata": {},
   "outputs": [],
   "source": [
    "import os\n",
    "import sys\n",
    "x = {'a':1}\n",
    "print( sys.argv )"
   ]
  },
  {
   "cell_type": "markdown",
   "metadata": {},
   "source": ["# title"]
  },
  {
   "cell_type": "code",
   "execution_count": null,
   "metadata": {},
   "outputs": [],
   "source": [
    "def f( a ):\n",
    "    l = 1\n",
    "    return a==None"
   ]
  }
 ],
 "metadata": {
  "kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"},
  "language_info": {"name": "python"}
 },
 "nbformat": 4,
 "nbformat_minor": 5
}
"##;

const MESSY: &str = r#"import os, sys
import json
from typing import List, Optional
import collections


def compute( values : List[int] , flag = None ) :
    '''Compute things.

    Example:

    >>> compute( [1,2] )
    3
    '''
    unused = 1
    if flag == None:
        flag = False
    try:
        total = sum( values )
    except:
        pass
    l = lambda x: x*2
    result = dict([(k, v) for k, v in zip(values, values)])
    print("value: %s" % total)
    return total  # noqa: E501


class thing(object):
    def method(self, items=[]):
        assert type(items) == list
        return "{}".format(items)


def long_line():
    return "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"


x = [
    1,
    2,
]
y = 'single'  # noqa: F841
if x is not None and not x in [1]:
    pass
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(root, ".gitignore", "ignored/\n");
    write(
        root,
        "pyproject.toml",
        r#"[project]
name = "fixture"
requires-python = ">=3.9"

[tool.ruff]
line-length = 100
extend-exclude = ["generated"]

[tool.ruff.lint]
select = ["ALL"]
ignore = ["D203", "D213", "COM812", "ISC001"]
unfixable = ["F841"]
extend-safe-fixes = ["UP006"]
extend-unsafe-fixes = ["F401"]

[tool.ruff.lint.per-file-ignores]
"tests/*" = ["S101", "D"]
"pkg/__init__.py" = ["F401"]

[tool.ruff.lint.isort]
force-single-line = true
known-first-party = ["pkg"]

[tool.ruff.lint.pydocstyle]
convention = "google"

[tool.ruff.lint.mccabe]
max-complexity = 3

[tool.ruff.lint.pylint]
max-args = 2

[tool.ruff.lint.flake8-quotes]
inline-quotes = "single"

[tool.ruff.format]
quote-style = "single"
docstring-code-format = true
docstring-code-line-length = 40
skip-magic-trailing-comma = true
"#,
    );
    write(root, "pkg/__init__.py", "from pkg.core import compute\n");
    write(root, "pkg/core.py", MESSY);
    write(
        root,
        "pkg/stub.pyi",
        "from typing import Optional\ndef f(x: Optional[int] = ...) -> None: ...\nclass A:\n    x: int = 1\n",
    );
    write(
        root,
        "tests/test_core.py",
        "# ruff: noqa: ANN201\nimport pytest\nfrom pkg.core import compute\n\ndef test_compute():\n    assert compute([1]) == 1\n",
    );
    write(
        root,
        "scripts/legacy.py",
        "# ruff: noqa\nimport os\nprint( 'x' )\n",
    );
    write(
        root,
        "scripts/ruff.toml",
        "extend = \"../pyproject.toml\"\ntarget-version = \"py38\"\n\n[lint]\nextend-select = [\"RUF100\"]\nextend-ignore = [\"T201\", \"INP001\"]\n\n[format]\nindent-style = \"tab\"\nline-ending = \"cr-lf\"\n",
    );
    write(
        root,
        "scripts/tool.py",
        "import os  # noqa: F401\nimport sys  # noqa: E501\nfrom typing import List\ndef run(a: List[int]):\n    if True:\n        print(sys.argv, a)\n",
    );
    write(root, "notebooks/analysis.ipynb", NOTEBOOK);
    write(root, "generated/out.py", "import os\n");
    write(root, "ignored/skip.py", "import os\n");
    dir
}

fn command(program: &Path, dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    let _ = cmd
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("RUFF_OUTPUT_FORMAT")
        .env_remove("GITHUB_ACTIONS");
    cmd
}

fn run(program: &Path, dir: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut cmd = command(program, dir, args);
    let _ = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    if let Some(text) = stdin {
        pipe.write_all(text.as_bytes()).unwrap();
    }
    drop(pipe);
    child.wait_with_output().unwrap()
}

fn rasp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rasp"))
}

fn normalize(text: &[u8], root: &Path) -> String {
    let text = String::from_utf8_lossy(text).into_owned();
    let root = root.to_string_lossy().into_owned();
    let escaped = root.replace('\\', "\\\\");
    let forward = root.replace('\\', "/");
    text.replace(&escaped, "<root>")
        .replace(&root, "<root>")
        .replace(&forward, "<root>")
}

fn canonical(text: String, unordered: bool) -> String {
    if !unordered {
        return text;
    }
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    lines.join("\n")
}

fn in_ruff_format<'a>(rasp_args: &[&'a str]) -> Vec<&'a str> {
    let chooses_format = rasp_args
        .iter()
        .any(|arg| *arg == "--output-format" || arg.starts_with("--output-format="));
    match rasp_args.split_first() {
        Some((&"lint", rest)) if !chooses_format => ["lint", "--output-format", "full"]
            .into_iter()
            .chain(rest.iter().copied())
            .collect(),
        _ => rasp_args.to_vec(),
    }
}

const SCHEMA_FORMATS: [&str; 8] = [
    "json", "sarif", "junit", "gitlab", "github", "concise", "unix", "pylint",
];

const OWN_OUTPUT: [&str; 5] = [
    "--show-files",
    "--show-settings",
    "--statistics",
    "--watch",
    "--add-noqa",
];

fn as_json(args: &[&str]) -> Option<Vec<String>> {
    if args.iter().any(|arg| OWN_OUTPUT.contains(arg)) {
        return None;
    }
    let mut out = Vec::new();
    let mut schema = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if *arg == "--output-format" {
            let value = iter.next()?;
            schema |= SCHEMA_FORMATS.contains(value);
            out.extend(["--output-format".to_owned(), "json".to_owned()]);
        } else if let Some(value) = arg.strip_prefix("--output-format=") {
            schema |= SCHEMA_FORMATS.contains(&value);
            out.push("--output-format=json".to_owned());
        } else {
            out.push((*arg).to_owned());
        }
    }
    schema.then_some(out)
}

type Finding = (String, String, u64, u64);

fn relative(path: &str, root: &Path) -> String {
    let path = Path::new(path);
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    path.strip_prefix(root)
        .or_else(|_| path.strip_prefix(&canonical))
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn ruff_findings(stdout: &[u8], root: &Path) -> Vec<Finding> {
    let value: serde_json::Value = serde_json::from_slice(stdout).unwrap();
    let mut found: Vec<Finding> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                format!("ruff/{}", d["code"].as_str().unwrap_or("syntax")),
                relative(d["filename"].as_str().unwrap_or_default(), root),
                d["location"]["row"].as_u64().unwrap_or(1),
                d["location"]["column"].as_u64().unwrap_or(1),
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

fn compare_findings(root: &Path, ruff_json: &[String], rasp_args: &[&str], rasp_json: &[String]) {
    let ruff_json: Vec<&str> = ruff_json.iter().map(String::as_str).collect();
    let rasp_json: Vec<&str> = rasp_json.iter().map(String::as_str).collect();
    let expected = run(&ruff(), root, &ruff_json, None);
    let report = run(&rasp_bin(), root, &rasp_json, None);
    let actual = run(&rasp_bin(), root, rasp_args, None);
    assert_eq!(
        rasp_findings(&report.stdout),
        ruff_findings(&expected.stdout, root),
        "findings for {rasp_args:?}\nstderr: {}",
        String::from_utf8_lossy(&report.stderr)
    );
    assert_eq!(
        actual.status.code(),
        expected.status.code(),
        "exit code for {rasp_args:?}"
    );
    assert_eq!(
        report.status.code(),
        expected.status.code(),
        "exit code of the json report for {rasp_args:?}"
    );
}

fn compare(root: &Path, ruff_args: &[&str], rasp_args: &[&str], stdin: Option<&str>) {
    if stdin.is_none()
        && ruff_args.first() == Some(&"check")
        && let (Some(ruff_json), Some(rasp_json)) = (as_json(ruff_args), as_json(rasp_args))
    {
        compare_findings(root, &ruff_json, rasp_args, &rasp_json);
        return;
    }
    let expected = run(&ruff(), root, ruff_args, stdin);
    let actual = run(&rasp_bin(), root, &in_ruff_format(rasp_args), stdin);
    let unordered = stdin.is_none() && ruff_args.contains(&"--diff");
    assert_eq!(
        canonical(normalize(&actual.stdout, root), unordered),
        canonical(
            normalize(&tool_paths::forward(&expected.stdout), root),
            unordered
        ),
        "stdout for {rasp_args:?}\nstderr: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        actual.status.code(),
        expected.status.code(),
        "exit code for {rasp_args:?}"
    );
}

fn check(root: &Path, args: &[&str], stdin: Option<&str>) {
    let mut ruff_args = vec!["check", "--no-cache"];
    ruff_args.extend_from_slice(args);
    let mut rasp_args = vec!["lint", "--no-cache"];
    rasp_args.extend_from_slice(args);
    compare(root, &ruff_args, &rasp_args, stdin);
}

const FMT_PATHS: [&str; 5] = [
    "pkg",
    "tests",
    "notebooks",
    "scripts/tool.py",
    "scripts/legacy.py",
];

fn format(root: &Path, args: &[&str], stdin: Option<&str>) {
    let mut ruff_args = vec!["format", "--no-cache"];
    ruff_args.extend_from_slice(args);
    let mut rasp_args = vec!["fmt", "--no-cache"];
    rasp_args.extend_from_slice(args);
    if stdin.is_none() && !args.contains(&"pkg") {
        ruff_args.extend_from_slice(&FMT_PATHS);
        rasp_args.extend_from_slice(&FMT_PATHS);
    }
    compare(root, &ruff_args, &rasp_args, stdin);
}

const PYTHON_FILES: [&str; 7] = [
    "pkg/__init__.py",
    "pkg/core.py",
    "pkg/stub.pyi",
    "tests/test_core.py",
    "scripts/legacy.py",
    "scripts/tool.py",
    "notebooks/analysis.ipynb",
];

fn snapshot(root: &Path) -> Vec<(String, String)> {
    PYTHON_FILES
        .iter()
        .map(|rel| {
            (
                (*rel).to_owned(),
                std::fs::read_to_string(root.join(rel)).unwrap(),
            )
        })
        .collect()
}

fn mutate(ruff_args: &[&str], rasp_args: &[&str]) {
    let expected = project();
    let actual = project();
    let ruff_out = run(&ruff(), expected.path(), ruff_args, None);
    let rasp_out = run(&rasp_bin(), actual.path(), &in_ruff_format(rasp_args), None);
    assert_eq!(
        normalize(&rasp_out.stdout, actual.path()),
        normalize(&tool_paths::forward(&ruff_out.stdout), expected.path()),
        "stdout for {rasp_args:?}"
    );
    assert_eq!(rasp_out.status.code(), ruff_out.status.code(), "exit code");
    assert_eq!(
        snapshot(actual.path()),
        snapshot(expected.path()),
        "files after {rasp_args:?}"
    );
}

#[test]
fn json_diagnostics_match_across_configs() {
    let dir = project();
    check(dir.path(), &["--output-format", "json"], None);
    check(dir.path(), &["--output-format", "json", "--preview"], None);
    check(
        dir.path(),
        &[
            "--output-format",
            "json",
            "--isolated",
            "--select",
            "E,W,F,I,UP,B",
            "--ignore",
            "E501",
            "--extend-select",
            "PL",
            "--target-version",
            "py312",
        ],
        None,
    );
    check(
        dir.path(),
        &[
            "--output-format",
            "json",
            "--extend-ignore",
            "D",
            "--per-file-ignores",
            "pkg/core.py:ANN",
            "--fixable",
            "I",
            "--unfixable",
            "UP",
        ],
        None,
    );
    check(
        dir.path(),
        &["--output-format", "json", "--ignore-noqa"],
        None,
    );
    check(
        dir.path(),
        &[
            "--output-format",
            "json",
            "pkg",
            "--force-exclude",
            "generated/out.py",
        ],
        None,
    );
    check(
        dir.path(),
        &["--output-format", "json", "--unsafe-fixes"],
        None,
    );
}

#[test]
fn every_output_format_matches() {
    let dir = project();
    for format in [
        "concise",
        "full",
        "json-lines",
        "junit",
        "grouped",
        "github",
        "gitlab",
        "pylint",
        "sarif",
        "azure",
    ] {
        check(dir.path(), &["--output-format", format], None);
    }
    check(dir.path(), &["--statistics"], None);
    check(
        dir.path(),
        &["--statistics", "--output-format", "json"],
        None,
    );
    check(dir.path(), &["--exit-zero"], None);
    check(
        dir.path(),
        &["--show-fixes", "--output-format", "concise"],
        None,
    );
    check(dir.path(), &["--diff"], None);
    check(dir.path(), &["--diff", "--unsafe-fixes"], None);
    check(dir.path(), &["--show-files"], None);
    check(
        dir.path(),
        &[
            "--select",
            "PLR",
            "--output-format",
            "concise",
            "--config",
            "lint.pylint.max-args = 1",
        ],
        None,
    );
}

#[test]
fn fixes_and_noqa_rewrite_files_identically() {
    mutate(
        &["check", "--no-cache", "--fix"],
        &["lint", "--no-cache", "--fix"],
    );
    mutate(
        &[
            "check",
            "--no-cache",
            "--fix",
            "--unsafe-fixes",
            "--exit-non-zero-on-fix",
        ],
        &[
            "lint",
            "--no-cache",
            "--fix",
            "--unsafe-fixes",
            "--exit-non-zero-on-fix",
        ],
    );
    mutate(
        &["check", "--no-cache", "--fix-only"],
        &["lint", "--no-cache", "--fix-only"],
    );
    mutate(
        &["check", "--no-cache", "--add-noqa"],
        &["lint", "--no-cache", "--add-noqa"],
    );
    for extra in [&[][..], &["--preview", "--line-length", "60"][..]] {
        let tail: Vec<&str> = std::iter::once("--no-cache")
            .chain(extra.iter().copied())
            .chain(FMT_PATHS)
            .collect();
        let ruff_args: Vec<&str> = [&["format"][..], &tail].concat();
        let rasp_args: Vec<&str> = [&["fmt"][..], &tail].concat();
        mutate(&ruff_args, &rasp_args);
    }
}

#[test]
fn stdin_and_explain_match() {
    let dir = project();
    check(
        dir.path(),
        &["--stdin-filename", "pkg/new.py", "--output-format", "json"],
        Some(MESSY),
    );
    check(
        dir.path(),
        &["--stdin-filename", "pkg/new.py", "--fix", "-"],
        Some(MESSY),
    );
    format(dir.path(), &["--stdin-filename", "pkg/new.py"], Some(MESSY));
    format(
        dir.path(),
        &["--stdin-filename", "notebooks/new.ipynb"],
        Some(NOTEBOOK),
    );
    check(
        dir.path(),
        &["--stdin-filename", "notebooks/new.ipynb", "--fix"],
        Some(NOTEBOOK),
    );
    check(
        dir.path(),
        &[
            "--stdin-filename",
            "notebooks/new.ipynb",
            "--output-format",
            "json",
        ],
        Some(NOTEBOOK),
    );
    format(
        dir.path(),
        &["--stdin-filename", "scripts/new.py"],
        Some(MESSY),
    );
    format(
        dir.path(),
        &["--stdin-filename", "pkg/new.py", "--range", "7:1-9:1"],
        Some(MESSY),
    );
    let expected = run(&ruff(), dir.path(), &["rule", "F401"], None);
    let actual = run(
        &rasp_bin(),
        dir.path(),
        &["lint", "--explain", "F401"],
        None,
    );
    assert_eq!(
        actual.stdout,
        tool_paths::forward(&expected.stdout),
        "explain"
    );
    let expected = run(
        &ruff(),
        dir.path(),
        &["rule", "PLR0913", "--output-format", "json"],
        None,
    );
    let actual = run(
        &rasp_bin(),
        dir.path(),
        &["lint", "--explain", "PLR0913", "--output-format", "json"],
        None,
    );
    assert_eq!(
        actual.stdout,
        tool_paths::forward(&expected.stdout),
        "explain json"
    );
}

#[test]
fn format_check_and_diff_match() {
    let dir = project();
    format(dir.path(), &["--check"], None);
    format(dir.path(), &["--diff"], None);
    format(dir.path(), &["--diff", "--preview"], None);
    format(
        dir.path(),
        &["--check", "--exit-non-zero-on-format", "pkg"],
        None,
    );
    format(
        dir.path(),
        &[
            "--diff",
            "--isolated",
            "--config",
            "format.quote-style = 'preserve'",
            "--config",
            "format.indent-style = 'tab'",
            "--config",
            "format.line-ending = 'lf'",
        ],
        None,
    );
}

#[test]
fn rasp_toml_linter_keys_work_without_the_lint_prefix() {
    let dir = project();
    write(
        dir.path(),
        "rasp.toml",
        "[lint.python]\nline-length = 60\nselect = [\"E501\", \"F\"]\n\n[lint.python.per-file-ignores]\n\"pkg/core.py\" = [\"F401\"]\n\n[lint.python.lint]\nignore = [\"F841\"]\n",
    );
    let rasp_args = ["lint", "--no-cache", "--output-format", "json", "pkg"];
    compare(
        dir.path(),
        &[
            "check",
            "--no-cache",
            "--output-format",
            "json",
            "--config",
            "line-length = 60",
            "--config",
            "lint = { select = ['E501', 'F'], per-file-ignores = { 'pkg/core.py' = ['F401'] }, ignore = ['F841'] }",
            "pkg",
        ],
        &rasp_args,
        None,
    );
    let out = run(&rasp_bin(), dir.path(), &rasp_args, None);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("deprecated"), "{stderr}");
}

#[test]
fn rasp_toml_overrides_python_settings() {
    let dir = project();
    write(
        dir.path(),
        "rasp.toml",
        "[lint.python]\nline-length = 60\n\n[lint.python.lint]\nselect = [\"E501\", \"F\"]\n",
    );
    compare(
        dir.path(),
        &[
            "check",
            "--no-cache",
            "--output-format",
            "json",
            "--config",
            "line-length = 60",
            "--config",
            "lint.select = ['E501', 'F']",
            "pkg",
        ],
        &["lint", "--no-cache", "--output-format", "json", "pkg"],
        None,
    );
}
