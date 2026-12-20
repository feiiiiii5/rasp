use std::path::Path;
use std::process::Command;

use regex::Regex;

const FILES: &[(&str, &str)] = &[
    (
        "deploy.sh",
        "#!/bin/sh\nfor f in $(ls *.txt); do\n  cat $f\ndone\n",
    ),
    ("scripts/build.sh", "#!/bin/bash\necho $1\nread name\n"),
    (
        "run.sh",
        "#!/bin/bash\nsource ./lib/env.sh\necho \"$greeting\"\n",
    ),
    ("lib/env.sh", "#!/bin/bash\nexport greeting=hi\n"),
    (
        "README.md",
        "# Project\n\nRead [the guide](docs/guide.md#setup), [usage](docs/guide.md#usage) and [notes](docs/notes.md).\n",
    ),
    ("docs/guide.md", "# Guide\n\n## Setup\n\nInstall it.\n"),
    (
        "Dockerfile",
        "FROM ubuntu\nRUN apt-get install -y curl\nRUN cd /tmp && ls\n",
    ),
    (
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./.github/actions/setup\n        with:\n          level: 2\n      - run: echo $GREETING\n",
    ),
    (
        ".github/actions/setup/action.yml",
        "name: setup\ndescription: setup\ninputs:\n  level:\n    description: how much\nruns:\n  using: composite\n  steps:\n    - run: echo ready\n      shell: bash\n",
    ),
];

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    for (rel, text) in FILES {
        write(dir.path(), rel, text);
    }
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn lint(root: &Path, cache: Option<&Path>) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(["lint", "."])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RASP_SHELLCHECK")
        .env_remove("RASP_HADOLINT")
        .env_remove("RASP_ACTIONLINT");
    _ = match cache {
        Some(dir) => command
            .env("RASP_CACHE_DIR", dir)
            .env_remove("RASP_NO_CACHE"),
        None => command.env("RASP_NO_CACHE", "1"),
    };
    let output = command.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let time = Regex::new(r"\b\d+(?:\.\d+)?(?:ns|µs|us|ms|s)\b").unwrap();
    format!(
        "exit {:?}\n{}",
        output.status.code(),
        time.replace_all(&text, "<time>")
    )
}

fn stats(root: &Path, cache: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["cache", "stats"])
        .current_dir(root)
        .env("RASP_CACHE_DIR", cache)
        .env_remove("RASP_NO_CACHE")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn cached_external_lint_matches_an_uncached_run() {
    let dir = project();
    let root = dir.path();
    let cache = tempfile::tempdir().unwrap();
    let uncached = lint(root, None);
    assert!(uncached.contains("SC2045"), "shellcheck ran: {uncached}");
    assert!(uncached.contains("DL3008"), "hadolint ran: {uncached}");
    assert!(
        uncached.contains("SC2086"),
        "actionlint ran shellcheck: {uncached}"
    );
    assert!(
        uncached.contains("links/missing-file"),
        "lychee ran: {uncached}"
    );
    assert!(
        uncached.contains("docs/guide.md#usage"),
        "lychee checked fragments: {uncached}"
    );
    assert_eq!(lint(root, Some(cache.path())), uncached, "cold cached run");
    assert_eq!(lint(root, Some(cache.path())), uncached, "warm cached run");
    let listed = stats(root, cache.path());
    for tool in [
        "lint-shellcheck",
        "lint-hadolint",
        "lint-actionlint",
        "lint-lychee",
    ] {
        assert!(listed.contains(tool), "{tool} cached: {listed}");
    }

    write(root, "scripts/build.sh", "#!/bin/bash\necho \"$1\"\n");
    write(
        root,
        ".github/actions/setup/action.yml",
        "name: setup\ndescription: setup\nruns:\n  using: composite\n  steps:\n    - run: echo ready\n      shell: bash\n",
    );
    write(root, "Dockerfile", "FROM ubuntu:24.04\nRUN cd /tmp && ls\n");
    write(root, "docs/notes.md", "# Notes\n");
    write(root, "lib/env.sh", "#!/bin/bash\nexport other=hi\n");
    write(root, "docs/guide.md", "# Guide\n\n## Usage\n\nRun it.\n");
    let changed = lint(root, None);
    assert_ne!(changed, uncached, "the edits change the findings");
    assert!(
        !uncached.contains("SC2154"),
        "sourced file read: {uncached}"
    );
    assert!(
        changed.contains("SC2154"),
        "sourced file changed: {changed}"
    );
    assert!(
        !changed.contains("links/missing-file"),
        "notes exist now: {changed}"
    );
    assert!(
        changed.contains("docs/guide.md#setup"),
        "setup heading is gone: {changed}"
    );
    assert_eq!(lint(root, Some(cache.path())), changed, "after edits");

    write(root, ".shellcheckrc", "disable=SC2045\n");
    let configured = lint(root, None);
    assert!(
        !configured.contains("SC2045"),
        "rc file applies: {configured}"
    );
    assert_eq!(
        lint(root, Some(cache.path())),
        configured,
        "after a config change"
    );
}
