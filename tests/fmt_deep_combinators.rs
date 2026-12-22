#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"/deep/.a {
  b: c;
}
/deep/ .a {
  b: c;
}
>>> .a {
  b: c;
}
.a >>> .b {
  c: d;
}
.a>>>.b {
  c: d;
}
.a /deep/ .b, .a   /deep/.c {
  c: d;
}
.a/deep/.b {
  c: d;
}
.a {
  // it's a /deep/ comment
  /* and >>> another */
  background: url(/deep/a.png);
  content: ">>> /deep/ { }";
  /deep/ .b {
    c: d;
  }
  /deep/.b {
    c: d;
  }
  /deep/ div,
  /deep/div {
    c: d;
  }
  &/deep/.b:hover {
    c: d;
  }
  .b /deep/ .c > .d {
    c: d;
  }
  .b >>> .c > .d {
    c: d;
  }
  >>> .c {
    c: d;
  }
  & >>> .c .d {
    c: d;
  }
  > .c {
    c: d;
  }
}
"#;

const COMPONENT: &str = r#"<template>
  <div class="a"></div>
</template>

<style scoped>
.a >>> .b {
  color: red
}
</style>

<style scoped lang="scss">
.a >>> .b {
  color: red
}
.a {
  /deep/ .b {
    color: red
  }
}
</style>

<style scoped lang="less">
/deep/.b {
  color: red
}
</style>
"#;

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

fn assert_matches_prettier(name: &str, text: &str) {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], name, text);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused {name}: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], name, text);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused {name}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}

#[test]
fn the_deep_combinators_of_vue_stay_as_written() {
    assert_matches_prettier("input.scss", SOURCE);
    assert_matches_prettier("input.less", SOURCE);
    assert_matches_prettier(
        "input.css",
        &SOURCE.replace("  // it's a /deep/ comment\n", ""),
    );
}

#[test]
fn selectors_with_empty_parentheses_are_formatted() {
    let names = [
        "deep", "global", "has", "host", "is", "local", "not", "slotted", "where",
    ];
    let rule = ".a {\n:NAME() {\nb:c}\n:NAME( ) .d,::NAME() {\nb:c}\n}\n";
    let source = names.map(|name| rule.replace("NAME", name)).concat();
    for extension in ["scss", "less", "css"] {
        assert_matches_prettier(&format!("input.{extension}"), &source);
    }
}

#[test]
fn the_deep_combinators_stay_as_written_in_vue_files() {
    assert_matches_prettier("input.vue", COMPONENT);
}
