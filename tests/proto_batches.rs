#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

const HEAD: &str = "syntax = \"proto3\";\n\n";
const FAKE_BUF: &str = r#"#!/bin/sh
echo start >> "$BUF_STARTS"
case "$*" in
*--stdin-filepath*)
  text=$(cat)
  case "$text" in *broken*) echo "Failure: a.proto:1:1:broken" >&2; exit 1 ;; esac
  printf '%s\n' "$text" | tr -s ' '
  exit 0
  ;;
esac
bad=$(grep -l broken *.proto)
if [ -n "$bad" ]; then
  for file in $bad; do echo "$file:1:1:broken" >&2; done
  exit 1
fi
for file in *.proto; do text=$(cat "$file"); printf '%s\n' "$text" | tr -s ' ' > "$file"; done
"#;

fn rasp(root: &Path, buf: Option<&Path>, starts: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command
        .args(["fmt", "--no-cache"])
        .current_dir(root)
        .env("BUF_STARTS", starts);
    if let Some(buf) = buf {
        _ = command.env("RASP_BUF", buf);
    }
    command.output().unwrap()
}

#[test]
fn one_buf_formats_many_files() {
    let tools = tempfile::tempdir().unwrap();
    let buf = tools.path().join("buf");
    std::fs::write(&buf, FAKE_BUF).unwrap();
    std::fs::set_permissions(&buf, std::fs::Permissions::from_mode(0o755)).unwrap();
    let starts = tools.path().join("starts");
    let project = tempfile::tempdir().unwrap();
    for name in 0..40 {
        std::fs::write(
            project.path().join(format!("{name}.proto")),
            "message   A {}\n",
        )
        .unwrap();
    }
    std::fs::write(project.path().join("7.proto"), "broken\n").unwrap();
    let output = rasp(project.path(), Some(&buf), &starts);
    let shown = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{shown}");
    assert_eq!(
        shown.matches("could not be formatted").count(),
        1,
        "{shown}"
    );
    for name in 0..40 {
        let text = std::fs::read_to_string(project.path().join(format!("{name}.proto"))).unwrap();
        let expected = if name == 7 {
            "broken\n"
        } else {
            "message A {}\n"
        };
        assert_eq!(text, expected, "{name}");
    }
    let count = std::fs::read_to_string(&starts).unwrap().lines().count();
    assert!(count <= 5, "buf was started {count} times");
}

#[test]
fn files_formatted_together_come_out_as_they_do_alone() {
    let sources = [
        ("a.proto", "message A{string a=1;}\n"),
        (
            "b/a.proto",
            "import \"no/such.proto\";\nmessage A{no.Such a=1;}\n",
        ),
        (".c/-d e.proto", "message A{\r\nstring a=1;}\r\n"),
        ("broken.proto", "message {\n"),
        ("lost.proto", "message A {\n    string b = 1 [d];\n}\n"),
        ("empty.proto", ""),
    ];
    let starts = tempfile::tempdir().unwrap();
    let starts = starts.path().join("starts");
    let write = |root: &Path, name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let head = if text.is_empty() { "" } else { HEAD };
        std::fs::write(path, format!("{head}{text}")).unwrap();
    };
    let together = tempfile::tempdir().unwrap();
    for (name, text) in sources {
        write(together.path(), name, text);
    }
    let shown = rasp(together.path(), None, &starts);
    let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
    assert!(shown.contains("missing name after `message`"), "{shown}");
    assert!(shown.contains("buf format would drop `d`"), "{shown}");
    for (name, text) in sources {
        let alone = tempfile::tempdir().unwrap();
        write(alone.path(), name, text);
        drop(rasp(alone.path(), None, &starts));
        assert_eq!(
            std::fs::read_to_string(together.path().join(name)).unwrap(),
            std::fs::read_to_string(alone.path().join(name)).unwrap(),
            "{name}"
        );
    }
}
