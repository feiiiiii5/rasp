#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

const SHUFFLING_TOOL: &str = "#!/bin/sh\necho \"Warning: ignoring {$$}\" >&2\necho 'error: the config is broken' >&2\necho ' --> tool.yaml:3:1' >&2\necho \"  | run $$\" >&2\nexit 1\n";

const CRASHING_TOOL: &str = "#!/bin/sh\ncase \"$*\" in *broken*)\n  printf 'hadolint: empty input\\nCallStack (from HasCallStack):\\n  error, called at Text.hs:1:1\\n' >&2\n  exit 1 ;;\nesac\necho '[{\"code\":\"DL3007\",\"column\":1,\"file\":\"fine/Dockerfile\",\"level\":\"warning\",\"line\":1,\"message\":\"pin the version\"}]'\n";

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    tool: PathBuf,
}

impl Project {
    fn new(tool: &str, dockerfiles: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
        for folder in dockerfiles {
            let folder = root.join(folder);
            std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
            std::fs::write(folder.join("Dockerfile"), "FROM alpine\n")
                .unwrap_or_else(|error| panic!("{error}"));
        }
        let path = dir.path().join("hadolint");
        std::fs::write(&path, tool).unwrap_or_else(|error| panic!("{error}"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("{error}"));
        Self {
            _dir: dir,
            root,
            tool: path,
        }
    }

    fn lint(&self, args: &[&str]) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["lint", "--output-format", "json"])
            .args(args)
            .arg(".")
            .current_dir(&self.root)
            .env("RASP_HADOLINT", &self.tool)
            .env("RASP_NO_CACHE", "1")
            .env_remove("GITHUB_ACTIONS")
            .output()
            .unwrap_or_else(|error| panic!("{error}"));
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}"))
    }
}

fn failures(report: &Value) -> Vec<&str> {
    report["failed"]
        .as_array()
        .unwrap_or_else(|| panic!("{report}"))
        .iter()
        .map(|failure| failure["message"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn a_failure_message_is_the_same_on_every_run_and_verbose_adds_the_rest() {
    let project = Project::new(SHUFFLING_TOOL, &["."]);
    for _ in 0..2 {
        assert_eq!(
            failures(&project.lint(&[])),
            ["hadolint failed: error: the config is broken at tool.yaml:3:1"]
        );
    }
    let report = project.lint(&["--verbose"]);
    let verbose = failures(&report).concat();
    assert!(verbose.contains("Warning: ignoring {"), "{verbose}");
    assert!(verbose.contains("  | run "), "{verbose}");
}

#[test]
fn a_crash_on_one_dockerfile_is_still_seen_when_its_message_is_shortened() {
    let project = Project::new(CRASHING_TOOL, &["broken", "fine"]);
    for args in [&[][..], &["--verbose"]] {
        let report = project.lint(args);
        assert_eq!(
            failures(&report),
            ["hadolint could not lint broken/Dockerfile: empty input"],
            "{report}"
        );
        assert!(report.to_string().contains("DL3007"), "{report}");
    }
}
