#![cfg(unix)]

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

const CYCLE: &str = r#"case "$text" in
  start) echo ccc ;;
  ccc) echo bb ;;
  bb) echo aa ;;
  aa) echo ccc ;;
  late) echo later ;;
  later) echo settled ;;
  *) echo "$text" ;;
esac"#;
const GROWING: &str = r#"echo "${text}x""#;

struct Project {
    dir: tempfile::TempDir,
    cached: bool,
}

impl Project {
    fn new(body: &str, cached: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("repo/.git")).unwrap();
        let tool = root.join("shfmt");
        std::fs::write(
            &tool,
            format!(
                "#!/bin/sh\necho run >> '{}'\ntext=$(cat)\n{body}\n",
                root.join("runs").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, cached }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
        _ = command
            .arg("fmt")
            .args(args)
            .current_dir(self.dir.path().join("repo"))
            .env("NO_COLOR", "1")
            .env("RASP_SHFMT", self.dir.path().join("shfmt"))
            .env("RASP_CACHE_DIR", self.dir.path().join("cache"))
            .env_remove("RASP_NO_CACHE")
            .env_remove("GITHUB_ACTIONS");
        if !self.cached {
            _ = command.env("RASP_NO_CACHE", "1");
        }
        command
    }

    fn fmt(&self, args: &[&str]) -> (Option<i32>, String) {
        let output = self.command(args).output().unwrap();
        let mut text = String::from_utf8(output.stdout).unwrap();
        text.push_str(&String::from_utf8(output.stderr).unwrap());
        (output.status.code(), text)
    }

    fn stdin(&self, text: &str) -> (String, String) {
        let mut child = self
            .command(&["--stdin-filepath", "a.sh"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn write(&self, text: &str) {
        std::fs::write(self.file(), text).unwrap();
    }

    fn read(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    fn file(&self) -> std::path::PathBuf {
        Path::new(self.dir.path()).join("repo/a.sh")
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(self.dir.path().join("runs")).map_or(0, |text| text.lines().count())
    }
}

#[test]
fn a_second_run_changes_nothing() {
    for cached in [false, true] {
        for (from, to) in [
            ("start\n", "aa\n"),
            ("ccc\n", "aa\n"),
            ("bb\n", "aa\n"),
            ("aa\n", "aa\n"),
            ("late\n", "settled\n"),
            ("later\n", "settled\n"),
            ("settled\n", "settled\n"),
        ] {
            let project = Project::new(CYCLE, cached);
            project.write(from);
            let (code, text) = project.fmt(&["--check", "."]);
            assert_eq!(
                code,
                Some(i32::from(from != to)),
                "{from:?} cached {cached}: {text}"
            );
            assert_eq!(project.stdin(from).0, to, "stdin {from:?}");
            assert_eq!(project.read(), from, "--check wrote {from:?}");
            assert_eq!(project.fmt(&["."]).0, Some(0));
            assert_eq!(project.read(), to, "{from:?} cached {cached}");
            let (code, text) = project.fmt(&["--check", "."]);
            assert_eq!(code, Some(0), "{from:?} cached {cached}: {text}");
            assert_eq!(project.fmt(&["."]).0, Some(0));
            assert_eq!(project.read(), to, "second run on {from:?}");
            assert_eq!(project.stdin(to).0, to, "stdin on the result of {from:?}");
        }
    }
}

#[test]
fn a_clean_file_takes_one_pass() {
    let project = Project::new(CYCLE, false);
    project.write("settled\n");
    assert_eq!(project.fmt(&["--check", "."]).0, Some(0));
    assert_eq!(project.runs(), 1);
}

#[test]
fn every_pass_is_cached() {
    let project = Project::new(CYCLE, true);
    project.write("start\n");
    assert_eq!(project.fmt(&["--check", "."]).0, Some(1));
    let runs = project.runs();
    assert_eq!(runs, 4);
    assert_eq!(project.fmt(&["."]).0, Some(0));
    assert_eq!(project.fmt(&["--check", "."]).0, Some(0));
    for text in ["ccc\n", "bb\n", "aa\n"] {
        project.write(text);
        assert_eq!(project.fmt(&["."]).0, Some(0));
        assert_eq!(project.read(), "aa\n", "from {text:?}");
    }
    assert_eq!(project.runs(), runs);
}

#[test]
fn a_file_that_never_settles_is_left_alone_with_a_warning() {
    for cached in [false, true] {
        let project = Project::new(GROWING, cached);
        project.write("x\n");
        for args in [&["--check", "."][..], &["."], &["."]] {
            let (code, text) = project.fmt(args);
            assert_eq!(code, Some(0), "{args:?}: {text}");
            assert!(text.contains("a.sh was left as it was"), "{args:?}: {text}");
            assert_eq!(project.read(), "x\n");
        }
        let (out, err) = project.stdin("x\n");
        assert_eq!(out, "x\n");
        assert!(err.contains("a.sh was left as it was"), "{err}");
    }
}
