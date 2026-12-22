use std::fs;
use std::path::Path;
use std::process::Command;

struct Case {
    args: &'static [&'static str],
    name: &'static str,
    line: &'static str,
}

#[cfg(unix)]
const SIGXFSZ: i32 = 25;

const CASES: &[Case] = &[
    Case {
        args: &["fmt", "--no-cache"],
        name: "a.js",
        line: "const  value = [1,2,  3]",
    },
    Case {
        args: &["check", "--fix"],
        name: "a.txt",
        line: "trailing space   ",
    },
    Case {
        args: &["lint", "--fix"],
        name: "a.js",
        line: "export const value = 0XFF;",
    },
    Case {
        args: &["spell", "--fix"],
        name: "a.txt",
        line: concat!("recie", "ve it"),
    },
    Case {
        args: &["fmt"],
        name: "a.py",
        line: "value=[1,2,  3]",
    },
    Case {
        args: &["lint", "--fix"],
        name: "a.py",
        line: "value = f\"text\"",
    },
    Case {
        args: &["lint", "--fix"],
        name: "a.sql",
        line: "SELECT 1   ;",
    },
];

fn project(case: &Case, lines: usize) -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    fs::create_dir_all(project.path().join(".git")).unwrap();
    fs::write(
        project.path().join(".oxlintrc.json"),
        r#"{ "rules": { "unicorn/number-literal-case": "error" } }"#,
    )
    .unwrap();
    let text: Vec<String> = (0..lines)
        .map(|n| case.line.replace("value", &format!("value{n}")))
        .collect();
    fs::write(project.path().join(case.name), text.join("\n") + "\n").unwrap();
    project
}

fn rasp(project: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rasp"));
    _ = command.current_dir(project);
    command
}

fn strays(project: &Path) -> Vec<String> {
    fs::read_dir(project)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with(".rasp-"))
        .collect()
}

#[test]
fn a_file_is_never_seen_half_written() {
    for case in CASES {
        let shown = format!("{:?} {}", case.args, case.name);
        let project = project(case, 3);
        let path = project.path().join(case.name);
        let before = fs::read_to_string(&path).unwrap();
        let open = fs::File::open(&path).unwrap();
        let output = rasp(project.path())
            .args(case.args)
            .arg(case.name)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert_ne!(
            fs::read_to_string(&path).unwrap(),
            before,
            "{shown} changed nothing: {log}"
        );
        let seen = std::io::read_to_string(open).unwrap();
        assert_eq!(seen, before, "{shown} wrote into the original file");
        assert_eq!(strays(project.path()), [""; 0], "{shown}");
    }
}

#[cfg(unix)]
#[test]
fn a_kill_in_the_middle_of_a_write_keeps_the_original() {
    use std::os::unix::process::ExitStatusExt as _;

    for case in CASES.iter().filter(|case| case.name != "a.sql") {
        let shown = format!("{:?} {}", case.args, case.name);
        let project = project(case, 6000);
        let path = project.path().join(case.name);
        let before = fs::read_to_string(&path).unwrap();
        let status = Command::new("sh")
            .args(["-c", "ulimit -c 0; ulimit -f 32; exec \"$0\" \"$@\""])
            .arg(env!("CARGO_BIN_EXE_rasp"))
            .args(case.args)
            .arg(case.name)
            .current_dir(project.path())
            .output()
            .unwrap()
            .status;
        assert_eq!(status.signal(), Some(SIGXFSZ), "{shown}: {status}");
        assert!(
            fs::read_to_string(&path).unwrap() == before,
            "{shown} lost the original content"
        );
    }
}

#[test]
fn a_file_with_a_second_name_is_left_alone() {
    for case in CASES {
        let shown = format!("{:?} {}", case.args, case.name);
        let project = project(case, 3);
        let path = project.path().join(case.name);
        let link = project.path().join("link");
        let before = fs::read_to_string(&path).unwrap();
        fs::hard_link(&path, &link).unwrap();
        let output = rasp(project.path())
            .args(case.args)
            .arg(case.name)
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
        assert_eq!(fs::read_to_string(&path).unwrap(), before, "{shown}");
        assert_eq!(fs::read_to_string(&link).unwrap(), before, "{shown}");
        assert!(!output.status.success(), "{shown}: {log}");
        assert!(log.contains("more than one hard link"), "{shown}: {log}");
    }
}

#[cfg(unix)]
#[test]
fn an_interrupt_leaves_no_temporary_files() {
    use std::time::{Duration, Instant};

    let case = &CASES[1];
    let project = project(case, 20);
    let files: Vec<_> = (0..3000)
        .map(|n| project.path().join(format!("{n}.txt")))
        .collect();
    let before = fs::read_to_string(project.path().join(case.name)).unwrap();
    for file in &files {
        fs::write(file, &before).unwrap();
    }
    let mut child = rasp(project.path())
        .args(case.args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none()
        && started.elapsed() < Duration::from_secs(60)
        && files
            .iter()
            .step_by(100)
            .all(|file| fs::read_to_string(file).unwrap() == before)
    {}
    _ = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    _ = child.wait().unwrap();
    let after = before.replace("   \n", "\n");
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        assert!(text == before || text == after, "{}", file.display());
    }
    assert_eq!(strays(project.path()), [""; 0]);
}
