#![cfg(windows)]

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use regex::Regex;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    write(
        root,
        "package.json",
        "{\"name\":\"shop\",\"private\":true,\"dependencies\":{\"left-pad\":\"1.0.0\"}}\n",
    );
    write(
        root,
        "pnpm-workspace.yaml",
        "packages:\n  - \"packages/*\"\n",
    );
    write(
        root,
        "packages/ui/package.json",
        "{\"name\":\"@shop/ui\",\"version\":\"1.0.0\"}\n",
    );
    write(
        root,
        "src/index.ts",
        "export const used = 1;\nconsole.log(used);\ndebugger;\n",
    );
    write(root, "src/orphan.ts", "export const unused = 2;\n");
    write(root, "src/app.py", "import os\nbreakpoint()\n");
    write(
        root,
        "src/cart.py",
        "def total( items ):\n    return sum( items )\n",
    );
    let article = ["t", "eh"].concat();
    write(
        root,
        "docs/guide.md",
        &format!("This is {article} order service.\n"),
    );
    dir
}

fn output(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn backslashed(text: &str) -> Vec<String> {
    let pattern = Regex::new(
        r"(?i)(?:src|docs|packages|ui|temp|local|appdata|users|runneradmin|runner|\.)\\{1,2}[a-z0-9._~@-]",
    )
    .unwrap();
    pattern
        .find_iter(text)
        .map(|found| found.as_str().to_owned())
        .collect()
}

fn assert_forward(commands: &[(&str, &str)]) {
    let dir = project();
    let mut failures = String::new();
    for (expected, line) in commands {
        let args: Vec<&str> = line.split_whitespace().collect();
        let text = output(dir.path(), &args);
        let found = backslashed(&text);
        if !found.is_empty() || !text.contains(expected) {
            _ = writeln!(
                failures,
                "=== rasp {line}: expected {expected}, backslashed {found:?}\n{text}"
            );
        }
    }
    assert!(failures.is_empty(), "{failures}");
}

#[test]
fn fmt_prints_forward_slashes() {
    assert_forward(&[
        ("src/cart.py", "fmt --check"),
        ("src/cart.py", "fmt --diff src/cart.py"),
        ("src/cart.py", "fmt -l"),
        ("src/cart.py", "fmt --check --output-format concise"),
        ("src/cart.py", "fmt --check --output-format json"),
    ]);
}

#[test]
fn lint_prints_forward_slashes() {
    assert_forward(&[
        ("src/index.ts", "lint"),
        ("src/app.py", "lint"),
        ("src/app.py", "lint --output-format concise"),
        ("src/app.py", "lint --output-format full"),
        ("src/app.py", "lint --output-format grouped"),
        ("src/app.py", "lint --output-format json"),
        ("src/app.py", "lint --output-format sarif"),
        ("src/app.py", "lint --output-format github"),
        ("src/app.py", "lint --output-format junit"),
        ("src/app.py", "lint --output-format gitlab"),
        ("src/app.py", "lint --show-files"),
    ]);
}

#[test]
fn check_prints_forward_slashes() {
    assert_forward(&[
        ("src/index.ts", "check"),
        ("src/index.ts", "check --format compact"),
        ("src/index.ts", "check --format json"),
        ("src/index.ts", "check --format sarif"),
        ("src/index.ts", "check --format github"),
        ("src/index.ts", "check --format junit"),
        ("src/index.ts", "check --format gitlab"),
    ]);
}

#[test]
fn spell_prints_forward_slashes() {
    assert_forward(&[
        ("docs/guide.md", "spell"),
        ("docs/guide.md", "spell --format compact"),
        ("docs/guide.md", "spell --format json"),
        ("docs/guide.md", "spell --format sarif"),
    ]);
}

#[test]
fn deadcode_prints_forward_slashes() {
    assert_forward(&[
        ("src/orphan.ts", "deadcode"),
        ("src/orphan.ts", "deadcode --reporter compact"),
        ("src/orphan.ts", "deadcode --reporter json"),
        ("src/orphan.ts", "deadcode --reporter codeclimate"),
        ("src/orphan.ts", "deadcode --reporter markdown"),
    ]);
}

#[test]
fn grep_prints_forward_slashes() {
    assert_forward(&[
        ("src/index.ts", "grep used"),
        ("src/index.ts", "grep -l used"),
        ("src/index.ts", "grep --vimgrep used"),
        ("src/index.ts", "grep --files"),
    ]);
}

#[test]
fn files_prints_forward_slashes() {
    assert_forward(&[
        ("src/index.ts", "files .ts"),
        ("src/app.py", "files -e py"),
        ("packages/ui", "files -t d"),
    ]);
}

#[test]
fn loc_prints_forward_slashes() {
    assert_forward(&[
        ("src/index.ts", "loc --files"),
        ("src/index.ts", "loc --files -o json"),
        ("src/index.ts", "loc --streaming simple"),
    ]);
}

#[test]
fn workspaces_prints_forward_slashes() {
    assert_forward(&[
        ("packages/ui", "workspaces"),
        ("packages/ui", "workspaces --json"),
    ]);
}
