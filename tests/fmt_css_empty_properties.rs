#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

fn format(name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
        .current_dir(dir.path())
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
    child.wait_with_output().unwrap()
}

fn formatted(name: &str, text: &str) -> String {
    let output = format(name, text);
    assert!(
        output.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_empty_custom_property_keeps_its_space() {
    let source = "a{--a: }
b{--b: ;--c: \n}
c{--d:\n;--e:\t!important}
d{--f:}
e{--g:;color: }
@supports (--h: ){f{g:h}}
";
    let expected = "a {
  --a: ;
}
b {
  --b: ;
  --c: ;
}
c {
  --d: ;
  --e:\t!important;
}
d {
  --f:;
}
e {
  --g:;
  color:;
}
@supports (--h: ) {
  f {
    g: h;
  }
}
";
    for name in ["input.css", "input.scss", "input.less"] {
        assert_eq!(formatted(name, source), expected, "{name}");
        assert_eq!(formatted(name, expected), expected, "{name}");
    }
}
