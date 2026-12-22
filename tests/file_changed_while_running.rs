#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

fn tool(directory: &Path, name: &str, script: &str) -> std::path::PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn rasp(directory: &Path, arguments: &[&str], variable: &str, tool: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(arguments)
        .current_dir(directory)
        .env(variable, tool)
        .env("RASP_NO_CACHE", "1")
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn fmt_leaves_a_file_saved_while_it_was_being_formatted() {
    let project = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let path = project.path().join("a.sh");
    std::fs::write(&path, "echo   a\n").unwrap();
    let shfmt = tool(
        tools.path(),
        "shfmt",
        "cat > /dev/null\nprintf 'echo   a\\necho saved\\n' > a.sh\nprintf 'echo a\\n'",
    );
    let output = rasp(project.path(), &["fmt"], "RASP_SHFMT", &shfmt);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "echo   a\necho saved\n"
    );
    assert_eq!(output.status.code(), Some(2), "{}", text(&output));
    assert!(
        text(&output).contains("the file changed while rasp was running"),
        "{}",
        text(&output)
    );
}

#[test]
fn lint_fix_leaves_a_file_saved_while_it_was_being_linted() {
    let project = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let path = project.path().join("a.sh");
    let source = "#!/bin/sh\necho $1\n";
    let report = r#"{"comments":[{"file":"a.sh","line":2,"endLine":2,"column":6,"endColumn":8,"level":"info","code":2086,"message":"quote","fix":{"replacements":[{"line":2,"column":6,"endLine":2,"endColumn":6,"replacement":"\""},{"line":2,"column":8,"endLine":2,"endColumn":8,"replacement":"\""}]}}]}"#;
    for (save, expected) in [
        ("", "#!/bin/sh\necho \"$1\"\n"),
        (
            "[ -e \"$0.ran\" ] || printf '#!/bin/sh\\nset -eu\\necho $1\\n' > a.sh\n: > \"$0.ran\"\n",
            "#!/bin/sh\nset -eu\necho $1\n",
        ),
    ] {
        std::fs::write(&path, source).unwrap();
        let shellcheck = tool(
            tools.path(),
            "shellcheck",
            &format!("{save}cat <<'REPORT'\n{report}\nREPORT\nexit 1"),
        );
        let output = rasp(
            project.path(),
            &["lint", "--fix"],
            "RASP_SHELLCHECK",
            &shellcheck,
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            expected,
            "{}",
            text(&output)
        );
    }
}
