use std::path::Path;
use std::process::Command;

use regex::Regex;

const FILES: &[(&str, &str)] = &[
    ("deploy.sh", "#!/bin/sh\nif [ -f x ];then\necho  hi\nfi\n"),
    ("scripts/ok.sh", "#!/bin/sh\necho ok\n"),
    (
        "scripts/build.sh",
        "#!/bin/bash\nbuild() {\n  echo building\n}\n",
    ),
    ("src/main.c", "int main( ){return 0;}\n"),
    (
        "src/util.c",
        "int add(int a, int b) {\n  return a + b;\n}\n",
    ),
];

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    dir
}

fn project() -> tempfile::TempDir {
    let dir = repo();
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

fn fmt(root: &Path, cache: Option<&Path>, args: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .arg("fmt")
        .args(args)
        .arg(".")
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("RASP_SHFMT")
        .env_remove("RASP_CLANG_FORMAT");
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

fn contents(root: &Path) -> Vec<String> {
    FILES
        .iter()
        .map(|(rel, _)| std::fs::read_to_string(root.join(rel)).unwrap())
        .collect()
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
fn cached_external_fmt_matches_an_uncached_run() {
    let dir = project();
    let root = dir.path();
    let cache = tempfile::tempdir().unwrap();
    let check = ["--check"];
    let uncached = fmt(root, None, &check);
    assert!(uncached.contains("deploy.sh"), "shfmt ran: {uncached}");
    assert!(uncached.contains("main.c"), "clang-format ran: {uncached}");
    assert!(
        !uncached.contains("ok.sh"),
        "clean file not listed: {uncached}"
    );
    assert_eq!(fmt(root, Some(cache.path()), &check), uncached, "cold");
    assert_eq!(fmt(root, Some(cache.path()), &check), uncached, "warm");
    let listed = stats(root, cache.path());
    for tool in ["fmt-shfmt", "fmt-clangformat"] {
        assert!(listed.contains(tool), "{tool} cached: {listed}");
    }

    write(
        root,
        ".editorconfig",
        "[*.sh]\nindent_style = space\nindent_size = 4\n",
    );
    let configured = fmt(root, None, &check);
    assert!(
        configured.contains("build.sh"),
        "editorconfig applies: {configured}"
    );
    assert_eq!(
        fmt(root, Some(cache.path()), &check),
        configured,
        "editorconfig"
    );

    write(
        root,
        "src/.clang-format",
        "BasedOnStyle: Google\nIndentWidth: 4\n",
    );
    let styled = fmt(root, None, &check);
    assert!(
        styled.contains("util.c"),
        "clang-format config applies: {styled}"
    );
    assert_eq!(
        fmt(root, Some(cache.path()), &check),
        styled,
        "clang-format config"
    );

    write(root, "scripts/ok.sh", "#!/bin/sh\necho   ok\n");
    let edited = fmt(root, None, &check);
    assert!(edited.contains("ok.sh"), "edit shows: {edited}");
    assert_eq!(fmt(root, Some(cache.path()), &check), edited, "edited file");

    let copy = repo();
    for (rel, _) in FILES
        .iter()
        .chain(&[(".editorconfig", ""), ("src/.clang-format", "")])
    {
        write(
            copy.path(),
            rel,
            &std::fs::read_to_string(root.join(rel)).unwrap(),
        );
    }
    assert_eq!(
        fmt(root, Some(cache.path()), &[]),
        fmt(copy.path(), None, &[]),
        "write mode"
    );
    assert_eq!(contents(root), contents(copy.path()), "written files");
    assert_eq!(
        fmt(root, Some(cache.path()), &check),
        fmt(copy.path(), None, &check),
        "after writing"
    );
}
