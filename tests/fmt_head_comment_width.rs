#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CASES: &[&str] = &[
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXX))\n  // t\n) {\n  go();\n}\n",
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXX)) // t\n) {\n  go();\n}\n",
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXX)) /* t */\n) {\n  go();\n}\n",
    "while (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXX))\n  // t\n) {\n  go();\n}\n",
    "do {\n  go();\n} while (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXX))\n  // t\n);\n",
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXXX))\n  // t\n) {\n  go();\n}\n",
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXXX)) // t\n) {\n  go();\n}\n",
    "if (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXXX)) /* t */\n) {\n  go();\n}\n",
    "while (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXXX))\n  // t\n) {\n  go();\n}\n",
    "do {\n  go();\n} while (\n  b &&\n  ((c && d) ||\n    (!scopeTrackerNode && importSourceResolved === resolvedFactorySourceXXXXXXX))\n  // t\n);\n",
    "if (a) // t\n{\n  go();\n}\n",
    "if (a /* t */) {\n  go();\n}\n",
    "if (a // t\n) {\n  go();\n}\n",
    "with (scope /* c */) {\n  go();\n}\n",
];

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn a_head_comment_does_not_count_toward_the_line_width_like_prettier() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for text in CASES {
        let expected = format_stdin(&prettier, &[], "case.ts", text);
        assert_eq!(
            expected.status.code(),
            Some(0),
            "prettier refused {text}: {}",
            String::from_utf8_lossy(&expected.stderr)
        );
        let expected = String::from_utf8_lossy(&expected.stdout).into_owned();
        let actual = format_stdin(&rasp, &["fmt"], "case.ts", text);
        assert_eq!(
            actual.status.code(),
            Some(0),
            "rasp refused {text}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&actual.stdout), expected, "{text}");
        let again = format_stdin(&rasp, &["fmt"], "case.ts", &expected);
        assert_eq!(
            String::from_utf8_lossy(&again.stdout),
            expected,
            "second pass of {text}"
        );
    }
}
