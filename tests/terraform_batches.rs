#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

const FAKE_TERRAFORM: &str = r#"#!/bin/sh
echo start >> "$TERRAFORM_STARTS"
if [ "$3" = - ]; then
  text=$(cat)
  case "$text" in *broken*) echo "Error: bad block

  on <stdin> line 1:" >&2; exit 2 ;; esac
  printf '%s\n' "$text" | tr -s ' '
  exit 0
fi
code=0
for file in *.tf; do
  if grep -q broken "$file"; then
    printf 'Error: bad block\n\n  on %s line 1:\n' "$file" >&2
    code=2
  else
    text=$(cat "$file"); printf '%s\n' "$text" | tr -s ' ' > "$file"
  fi
done
exit $code
"#;

fn rasp(root: &Path, terraform: Option<&Path>, starts: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(["fmt", "--no-cache"])
        .current_dir(root)
        .env("TERRAFORM_STARTS", starts);
    if let Some(terraform) = terraform {
        _ = command.env("RASP_TERRAFORM", terraform);
    }
    command.output().unwrap()
}

#[test]
fn one_terraform_formats_many_files() {
    let tools = tempfile::tempdir().unwrap();
    let terraform = tools.path().join("terraform");
    std::fs::write(&terraform, FAKE_TERRAFORM).unwrap();
    std::fs::set_permissions(&terraform, std::fs::Permissions::from_mode(0o755)).unwrap();
    let starts = tools.path().join("starts");
    let project = tempfile::tempdir().unwrap();
    for name in 0..40 {
        std::fs::write(project.path().join(format!("{name}.tf")), "a =   1\n").unwrap();
    }
    std::fs::write(project.path().join("7.tf"), "broken\n").unwrap();
    let output = rasp(project.path(), Some(&terraform), &starts);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{shown}");
    assert_eq!(
        shown.matches("could not be formatted").count(),
        1,
        "{shown}"
    );
    for name in 0..40 {
        let text = std::fs::read_to_string(project.path().join(format!("{name}.tf"))).unwrap();
        let expected = if name == 7 { "broken\n" } else { "a = 1\n" };
        assert_eq!(text, expected, "{name}");
    }
    let count = std::fs::read_to_string(&starts).unwrap().lines().count();
    assert!(count <= 5, "terraform was started {count} times");
}

#[test]
fn files_formatted_together_come_out_as_they_do_alone() {
    let sources = [
        ("main.tf", "locals {\na=1\n  b   = \"${var.x}\"\n}\n"),
        ("b/main.tf", "locals {\r\na=1\r\n}\r\n"),
        ("b/-d e.tfvars", "\u{feff}a=1\nbcd=2\n"),
        (
            "x.tftest.hcl",
            "run \"a\" {\ncommand=plan\nvariables {\nab=1\nc=2\n}\n}\n",
        ),
        ("broken.tf", "locals {\n"),
        ("clean.tf", "a = 1\n"),
        ("no_end.tf", "a=1"),
        ("empty.tf", ""),
    ];
    let starts = tempfile::tempdir().unwrap();
    let starts = starts.path().join("starts");
    let write = |root: &Path, name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let together = tempfile::tempdir().unwrap();
    for (name, text) in sources {
        write(together.path(), name, text);
    }
    let shown = rasp(together.path(), None, &starts);
    let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
    assert!(shown.contains("Unclosed configuration block"), "{shown}");
    assert!(!shown.contains("4.tf line"), "{shown}");
    for (name, text) in sources {
        let alone = tempfile::tempdir().unwrap();
        write(alone.path(), name, text);
        drop(rasp(alone.path(), None, &starts));
        let read = |root: &Path| std::fs::read_to_string(root.join(name)).unwrap();
        assert_eq!(read(together.path()), read(alone.path()), "{name}");
        if !matches!(name, "broken.tf" | "clean.tf" | "empty.tf") {
            assert_ne!(read(together.path()), text, "{name}");
        }
    }
}

#[test]
fn an_error_without_a_file_makes_terraform_check_each_file_alone() {
    let tools = tempfile::tempdir().unwrap();
    let terraform = tools.path().join("terraform");
    let vague = FAKE_TERRAFORM.replace(
        "printf 'Error: bad block\\n\\n  on %s line 1:\\n' \"$file\" >&2",
        "[ \"$file\" = 0.tf ] && printf 'Error: bad block\\n\\n  on 0.tf line 1:\\n' >&2 || echo 'Error: bad block' >&2",
    );
    assert_ne!(vague, FAKE_TERRAFORM);
    std::fs::write(&terraform, vague).unwrap();
    std::fs::set_permissions(&terraform, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = tempfile::tempdir().unwrap();
    for (name, text) in [
        ("a.tf", "broken\n"),
        ("b.tf", "broken\n"),
        ("c.tf", "a =   1\n"),
    ] {
        std::fs::write(project.path().join(name), text).unwrap();
    }
    let output = rasp(
        project.path(),
        Some(&terraform),
        &tools.path().join("starts"),
    );
    let shown = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{shown}");
    assert!(shown.contains("2 files could not be formatted"), "{shown}");
    assert_eq!(
        std::fs::read_to_string(project.path().join("c.tf")).unwrap(),
        "a = 1\n"
    );
}

#[test]
fn arguments_for_terraform_in_the_environment_do_not_hide_changes() {
    if std::env::var_os("RASP_PARITY_TERRAFORM").is_none() {
        assert!(
            std::env::var_os("CI").is_none(),
            "RASP_PARITY_TERRAFORM must point at the official terraform binary in CI"
        );
        return;
    }
    let project = tempfile::tempdir().unwrap();
    for (variable, name) in [("TF_CLI_ARGS", "a"), ("TF_CLI_ARGS_fmt", "b")] {
        for number in 0..3 {
            let file = project.path().join(format!("{name}{number}.tf"));
            std::fs::write(file, "a =   1\n").unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache"])
            .current_dir(project.path())
            .env(variable, "-write=false")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        for number in 0..3 {
            let file = project.path().join(format!("{name}{number}.tf"));
            assert_eq!(std::fs::read_to_string(file).unwrap(), "a = 1\n");
        }
    }
}
