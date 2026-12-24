#![cfg(unix)]

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn official() -> Option<PathBuf> {
    let tool = std::env::var_os("RASP_PARITY_CLANG_FORMAT").map(PathBuf::from)?;
    Command::new(&tool)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
        .then_some(tool)
}

fn alone(tool: &Path, path: &Path) -> Vec<u8> {
    let output = Command::new(tool)
        .arg(format!("--assume-filename={}", path.display()))
        .stdin(std::fs::File::open(path).unwrap())
        .output()
        .unwrap();
    if output.status.success() {
        output.stdout
    } else {
        std::fs::read(path).unwrap()
    }
}

fn fmt(root: &Path, tool: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(root)
        .env("RASP_CLANG_FORMAT", tool)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap()
}

fn counting(folder: &Path, tool: &Path) -> (PathBuf, PathBuf) {
    let log = folder.join("runs");
    let script = folder.join("clang-format");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            tool.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, log)
}

fn sources() -> BTreeMap<String, String> {
    let mut files: BTreeMap<String, String> = (0..400)
        .map(|n| (format!("src/part{n}.c"), format!("int  part{n} ;\n")))
        .collect();
    let special = [
        (
            "src/crlf.c",
            "#include <b.h>\r\n#include <a.h>\r\nint  a;\r\n",
        ),
        ("src/mark.cpp", "\u{feff}int  a;\n"),
        (
            "src/text.cpp",
            "auto  s = \"<&\u{e9}'>\" ;\n// a  <b>\nint x = a<b&&c>d;\n",
        ),
        ("src/clean.h", "int a;\n"),
        ("src/empty.h", ""),
        ("src/with space.c", "int  a;"),
        ("src/ignored.c", "int  a;\n"),
        ("deep/wide.c", "int main() { return  1; }\n"),
    ];
    files.extend(special.map(|(name, text)| (name.to_owned(), text.to_owned())));
    files
}

#[test]
fn small_c_files_share_clang_format_runs_and_format_as_alone() {
    let Some(tool) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let files = sources();
    for folder in [".git", "src", "deep"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join(".clang-format-ignore"), "src/ignored.c\n").unwrap();
    std::fs::write(
        root.join("deep/.clang-format"),
        "BasedOnStyle: GNU\nColumnLimit: 20\n",
    )
    .unwrap();
    for (name, text) in &files {
        std::fs::write(root.join(name), text).unwrap();
    }
    let expected: BTreeMap<&String, Vec<u8>> = files
        .keys()
        .map(|name| (name, alone(&tool, &root.join(name))))
        .collect();
    let (script, log) = counting(dir.path(), &tool);
    let output = fmt(&root, &script);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    for (name, want) in expected {
        let got = std::fs::read(root.join(name)).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(&want),
            "{name}"
        );
    }
    let runs = || std::fs::read_to_string(&log).unwrap().lines().count();
    let shared_an_empty_file = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .any(|run| run.contains("--output-replacements-xml") && run.contains("empty.h"));
    assert!(!shared_an_empty_file);
    let first = runs();
    assert!(first * 2 <= files.len() * 3, "{first} runs");
    std::fs::remove_file(&log).unwrap();
    let output = fmt(&root, &script);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let again = runs();
    assert!(again * 2 <= files.len(), "{again} runs");
}

#[test]
fn a_file_clang_format_rejects_does_not_stop_the_files_beside_it() {
    let Some(tool) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join(".clang-format"), "Language: Cpp\n").unwrap();
    std::fs::write(root.join("view.mm"), "@interface  A\n@end\n").unwrap();
    for n in 0..200 {
        std::fs::write(root.join(format!("part{n}.c")), "int  a;\n").unwrap();
    }
    let output = fmt(root, &tool);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("failed ").count(), 1, "{stdout}");
    assert!(stdout.contains("failed view.mm"), "{stdout}");
    for n in 0..200 {
        let text = std::fs::read_to_string(root.join(format!("part{n}.c"))).unwrap();
        assert_eq!(text, "int a;\n", "part{n}.c");
    }
}

#[test]
fn a_clang_format_that_prints_nothing_for_a_shared_run_leaves_no_file_unformatted() {
    let Some(tool) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for n in 0..200 {
        std::fs::write(root.join(format!("part{n}.c")), "int  a;\n").unwrap();
    }
    let script = dir.path().join("clang-format");
    std::fs::write(&script, format!("#!/bin/sh\nexec '{}'\n", tool.display())).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = fmt(&root, &script);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    for n in 0..200 {
        let text = std::fs::read_to_string(root.join(format!("part{n}.c"))).unwrap();
        assert_eq!(text, "int a;\n", "part{n}.c");
    }
}

#[test]
fn a_newline_in_a_file_name_does_not_move_edits_to_another_file() {
    let Some(tool) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let ignored = (100..300).fold(String::new(), |all, n| all + &format!("x{n}.c\n"));
    std::fs::write(root.join(".clang-format-ignore"), ignored).unwrap();
    let kept = "int  table[] = {1,2};\nint  important_value = 12345;\n";
    for n in 100..300 {
        std::fs::write(root.join(format!("x{n}.c")), kept).unwrap();
        std::fs::write(
            root.join(format!("x{n}.c\ny.c")),
            "int  a ;int  bbbbbbbbbbbbbbbbbbbbbbbb ;\n",
        )
        .unwrap();
    }
    let output = fmt(root, &tool);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    for n in 100..300 {
        let text = std::fs::read_to_string(root.join(format!("x{n}.c"))).unwrap();
        assert_eq!(text, kept, "x{n}.c");
    }
}

fn wrapped(folder: &Path, body: &str) -> PathBuf {
    let script = folder.join("clang-format");
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
fn a_shared_run_that_does_not_name_every_file_moves_no_edits_to_another_file() {
    let Some(tool) = official() else {
        return;
    };
    let texts = [
        "int  a ;int  bbbbbbbbbbbbbbbbbbbbbbbb ;\n",
        "int  table[] = {1,2};\nint  important_value = 12345;\n",
    ];
    let wanted = [
        "int a;\nint bbbbbbbbbbbbbbbbbbbbbbbb;\n",
        "int table[] = {1, 2};\nint important_value = 12345;\n",
    ];
    for filter in ["1d", "s/^Formatting [^ ]* /Formatting /"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        for n in 0..400 {
            std::fs::write(root.join(format!("part{n:03}.c")), texts[n % 2]).unwrap();
        }
        let script = wrapped(
            dir.path(),
            &format!(
                "case \"$1\" in --output-replacements-xml) ;; *) exec '{tool}' \"$@\" ;; esac\n\
                 '{tool}' \"$@\" 2> '{notes}'.$$\ncode=$?\nsed '{filter}' '{notes}'.$$ >&2\nexit $code",
                tool = tool.display(),
                notes = dir.path().join("notes").display(),
            ),
        );
        let output = fmt(&root, &script);
        assert_eq!(output.status.code(), Some(0), "{filter}: {output:?}");
        for n in 0..400 {
            let text = std::fs::read_to_string(root.join(format!("part{n:03}.c"))).unwrap();
            assert_eq!(text, wanted[n % 2], "{filter}: part{n:03}.c");
        }
    }
}

#[test]
fn a_file_that_changes_during_a_shared_run_is_checked_as_it_was_read() {
    let Some(tool) = official() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for n in 0..400 {
        std::fs::write(root.join(format!("part{n}.c")), "int  a;\n").unwrap();
    }
    let script = wrapped(
        dir.path(),
        &format!(
            "case \"$1\" in --output-replacements-xml)\n\
             for file in \"$@\"; do case \"$file\" in *.c) echo 'int a;' > \"$file\" ;; esac; done ;;\n\
             esac\nexec '{}' \"$@\"",
            tool.display()
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--check", "."])
        .current_dir(&root)
        .env("RASP_CLANG_FORMAT", &script)
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stdout.contains("400 files"), "{stdout}");
}
