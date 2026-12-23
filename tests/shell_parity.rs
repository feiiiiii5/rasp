use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{env} must point at the official {name} binary in CI"
    );
    None
}

fn rasp(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env_remove("RASP_SHFMT")
        .env_remove("RASP_SHELLCHECK")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    dir
}

const SCRIPTS: &[(&str, &str)] = &[
    (
        "deploy.sh",
        "#!/bin/sh\nset -e\nif [ $1 = prod ];then\necho   deploying `date`\nfi\nfor f in *.txt ; do cat $f|wc -l; done\n",
    ),
    (
        "lib/util.bash",
        "#!/usr/bin/env bash\nfunction greet ( ) {\n  local name=$1\n    echo \"hi $name\"\n}\ncase \"$1\" in\nstart) greet world;;\n*) exit 1 ;;\nesac\narr=( a b   c )\necho ${arr[@]}\ncat <<EOF\n  keep   this\nEOF\n",
    ),
    (
        "scripts/check.ksh",
        "x=1\nwhile [[ $x -lt 3 ]]\ndo\nx=$((x+1))\ndone\nread line\necho $line >  out.txt 2>&1\n",
    ),
    (
        "test/run.bats",
        "#!/usr/bin/env bats\n@test \"adds\" {\n  result=\"$(echo 2+2 | bc)\"\n    [ \"$result\" -eq 4 ]\n}\n",
    ),
];

fn shfmt_output(shfmt: &Path, root: &Path, rel: &str, text: &str, flags: &[&str]) -> String {
    let mut child = Command::new(shfmt)
        .args(flags)
        .arg(format!("--filename={}", root.join(rel).display()))
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "shfmt failed on {rel}");
    String::from_utf8(output.stdout).unwrap()
}

fn check_fmt(config: &str, editorconfig: Option<&str>, flags: &[&str]) {
    let Some(shfmt) = official("RASP_PARITY_SHFMT", "shfmt") else {
        return;
    };
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("rasp.toml"), config).unwrap();
    if let Some(editorconfig) = editorconfig {
        std::fs::write(root.join(".editorconfig"), editorconfig).unwrap();
    }
    let mut expected = Vec::new();
    for (rel, text) in SCRIPTS {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        expected.push((rel, shfmt_output(&shfmt, &root, rel, text, flags)));
    }
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "unformatted scripts fail --check: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, want) in expected {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(got, want, "{rel} differs from shfmt");
    }
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert!(
        output.status.success(),
        "formatted scripts pass --check: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_matches_shfmt_defaults() {
    check_fmt("", None, &[]);
}

#[test]
fn fmt_matches_shfmt_with_rasp_options() {
    check_fmt(
        "[fmt.shell]\nindent = 2\nswitch_case_indent = true\nspace_redirects = true\nbinary_next_line = true\n",
        None,
        &["-i=2", "-ci", "-sr", "-bn"],
    );
}

#[test]
fn fmt_matches_shfmt_with_editorconfig() {
    check_fmt(
        "",
        Some(
            "root = true\n[*]\nindent_style = space\nindent_size = 4\n[*.bash]\nswitch_case_indent = true\n",
        ),
        &[],
    );
}

#[test]
fn fmt_leaves_files_editorconfig_tells_shfmt_to_ignore() {
    let Some(shfmt) = official("RASP_PARITY_SHFMT", "shfmt") else {
        return;
    };
    let text = "if true; then\n      echo a\nfi\n";
    for (config, flags) in [("", &[][..]), ("[fmt.shell]\nindent = 4\n", &["-i=4"][..])] {
        let dir = project();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("rasp.toml"), config).unwrap();
        std::fs::write(
            root.join(".editorconfig"),
            "root = true\n[*.sh]\nindent_style = space\nindent_size = 2\n[generated/**]\nignore = true\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("generated")).unwrap();
        for rel in ["run.sh", "generated/run.sh"] {
            std::fs::write(root.join(rel), text).unwrap();
        }
        let listed = Command::new(&shfmt)
            .args(flags)
            .args(["-l", "."])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&listed.stdout).trim(),
            "run.sh",
            "shfmt skips the ignored script"
        );
        for target in [".", "generated/run.sh"] {
            let output = rasp(&root, &["fmt", target]);
            assert!(
                output.status.success(),
                "rasp fmt failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                std::fs::read_to_string(root.join("generated/run.sh")).unwrap(),
                text,
                "the ignored script is left as it was"
            );
        }
        assert_eq!(
            std::fs::read_to_string(root.join("run.sh")).unwrap(),
            shfmt_output(&shfmt, &root, "run.sh", text, flags),
            "the other script is formatted"
        );
    }
}

#[test]
fn an_ignored_script_that_shfmt_cannot_parse_stays_as_it_is() {
    if official("RASP_PARITY_SHFMT", "shfmt").is_none() {
        return;
    }
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".editorconfig"),
        "root = true\n[generated/**]\nignore = true\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("generated")).unwrap();
    for rel in ["generated/half.sh", "half.sh"] {
        std::fs::write(root.join(rel), "if true; then\n").unwrap();
    }
    let ignored = rasp(&root, &["fmt", "generated"]);
    assert_eq!(
        ignored.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ignored.stdout)
    );
    let read = std::fs::read_to_string(root.join("generated/half.sh")).unwrap();
    assert_eq!(read, "if true; then\n");
    assert_eq!(rasp(&root, &["fmt", "half.sh"]).status.code(), Some(2));
}

#[cfg(unix)]
#[test]
fn a_shfmt_that_stops_on_the_second_try_is_a_failure() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let shfmt = dir.path().join("shfmt");
    for end in ["kill -SEGV $$", "echo boom >&2; exit 3", "printf '\\377'"] {
        std::fs::write(
            &shfmt,
            format!("#!/bin/sh\ncase \"$*\" in *--apply-ignore*) exit 0;; esac\n{end}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&shfmt, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("a.sh"), "echo   a\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.sh"])
            .current_dir(dir.path())
            .env("RASP_SHFMT", &shfmt)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{end}: {output:?}");
    }
}

type Key = (String, u64, u64, u64, u64, String);

fn shellcheck_findings(shellcheck: &Path, root: &Path) -> BTreeSet<Key> {
    let rels: Vec<&str> = SCRIPTS.iter().map(|(rel, _)| *rel).collect();
    let output = Command::new(shellcheck)
        .arg("--format=json1")
        .args(&rels)
        .current_dir(root)
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    value["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["file"].as_str().unwrap().to_owned(),
                c["line"].as_u64().unwrap(),
                c["column"].as_u64().unwrap(),
                c["endLine"].as_u64().unwrap(),
                c["endColumn"].as_u64().unwrap(),
                format!("shellcheck/SC{}", c["code"]),
            )
        })
        .collect()
}

fn rasp_findings(root: &Path) -> BTreeSet<Key> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
    assert!(
        output.status.code().is_some_and(|code| code < 2),
        "rasp lint failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["end_line"].as_u64().unwrap(),
                d["end_column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn lint_project() -> tempfile::TempDir {
    let dir = project();
    for (rel, text) in SCRIPTS {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    dir
}

#[test]
fn lint_matches_shellcheck() {
    let Some(shellcheck) = official("RASP_PARITY_SHELLCHECK", "shellcheck") else {
        return;
    };
    let dir = lint_project();
    let root = dir.path().canonicalize().unwrap();
    let want = shellcheck_findings(&shellcheck, &root);
    assert!(!want.is_empty(), "the corpus triggers shellcheck");
    assert_eq!(rasp_findings(&root), want);
}

#[test]
fn lint_respects_shellcheckrc_and_rasp_rules() {
    let Some(shellcheck) = official("RASP_PARITY_SHELLCHECK", "shellcheck") else {
        return;
    };
    let dir = lint_project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join(".shellcheckrc"), "disable=SC2086\n").unwrap();
    let want = shellcheck_findings(&shellcheck, &root);
    assert!(
        want.iter().all(|k| k.5 != "shellcheck/SC2086"),
        "rc applies"
    );
    assert_eq!(rasp_findings(&root), want);
    std::fs::write(
        root.join("rasp.toml"),
        "[rules]\n\"shellcheck/SC2006\" = \"off\"\n",
    )
    .unwrap();
    let filtered: BTreeSet<Key> = want
        .into_iter()
        .filter(|k| k.5 != "shellcheck/SC2006")
        .collect();
    assert_eq!(rasp_findings(&root), filtered);
}

fn lint_fix(script: &str) -> Option<String> {
    drop(official("RASP_PARITY_SHELLCHECK", "shellcheck")?);
    let dir = project();
    let path = dir.path().join("fixed.sh");
    std::fs::write(&path, script).unwrap();
    drop(rasp(dir.path(), &["lint", "--fix", "fixed.sh"]));
    Some(std::fs::read_to_string(path).unwrap())
}

#[test]
fn lint_fix_applies_shellcheck_fixes() {
    let Some(fixed) = lint_fix("#!/bin/sh\necho \"today: `date +%d`\"\n") else {
        return;
    };
    assert_eq!(fixed, "#!/bin/sh\necho \"today: $(date +%d)\"\n");
}

#[cfg(unix)]
#[test]
fn lint_fix_keeps_what_a_script_does() {
    let script = r#"#!/bin/sh
files="a b"
name="My File.xib"
printf '%s\n' $files
echo "`basename \"$name\" .xib`.nib"
echo `(echo one; echo two)`
echo `echo three # four
`
cd "$1"
echo five
"#;
    let Some(fixed) = lint_fix(script) else {
        return;
    };
    let run = |text: &str| {
        let output = Command::new("sh")
            .args(["-c", text, "sh", "/missing"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(script), "a\nb\nMy File.nib\none two\nthree\nfive\n");
    assert_eq!(run(&fixed), run(script), "{fixed}");
}

#[test]
fn a_script_named_like_a_flag_is_linted_with_the_rest() {
    if official("RASP_PARITY_SHELLCHECK", "shellcheck").is_none() {
        return;
    }
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    for rel in ["-x.sh", "run.sh"] {
        std::fs::write(root.join(rel), "#!/bin/sh\necho $1\n").unwrap();
    }
    let paths: BTreeSet<String> = rasp_findings(&root).into_iter().map(|key| key.0).collect();
    assert_eq!(paths, ["-x.sh", "run.sh"].map(str::to_owned).into());
}
