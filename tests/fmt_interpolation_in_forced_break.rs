#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", name])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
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
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn check(name: &str, source: &str, expected: &str) {
    assert_eq!(rasp(name, source), expected);
    assert_eq!(rasp(name, expected), expected, "second run");
}

#[test]
fn a_vue_interpolation_breaks_with_a_parent_that_always_breaks() {
    check(
        "input.vue",
        "<template>
  <table>
    <caption>{{ caption }}</caption>
    <tr>{{ first }} and {{ second }}</tr>
    <tr><td>{{ cell }}</td></tr>
  </table>
  <ul>
    {{ items }}
    <li>{{ one }}</li>
  </ul>
</template>
",
        "<template>
  <table>
    <caption>
      {{
        caption
      }}
    </caption>
    <tr>
      {{
        first
      }}
      and
      {{
        second
      }}
    </tr>
    <tr>
      <td>{{ cell }}</td>
    </tr>
  </table>
  <ul>
    {{
      items
    }}
    <li>{{ one }}</li>
  </ul>
</template>
",
    );
}

#[test]
fn an_angular_interpolation_breaks_with_a_parent_that_always_breaks() {
    check(
        "input.component.html",
        r#"<table>
  <caption>{{ "some.words" | translate }}</caption>
  <tr>
    <td>{{ cell }}</td>
  </tr>
</table>
"#,
        r#"<table>
  <caption>
    {{
      "some.words" | translate
    }}
  </caption>
  <tr>
    <td>{{ cell }}</td>
  </tr>
</table>
"#,
    );
}
