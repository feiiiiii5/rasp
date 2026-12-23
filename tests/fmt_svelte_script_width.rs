#![cfg(all(feature = "markup", feature = "js"))]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.svelte"])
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

fn check(source: &str, expected: &str) {
    assert_eq!(rasp(source), expected);
    assert_eq!(rasp(expected), expected, "second run");
}

#[test]
fn scripts_and_styles_wrap_at_the_width_left_after_their_indentation() {
    check(
        "<script>
  const total = add(firstOperandValue, secondOperandValue, thirdOperandValue, a);
  const other = add(firstOperandValue, secondOperandValue, thirdOperandValue);
</script>

<style>
  .panel {
    mask-image: linear-gradient(to right, transparent, black 10%, black 90%, tan);
  }
</style>
",
        "<script>
  const total = add(
    firstOperandValue,
    secondOperandValue,
    thirdOperandValue,
    a,
  );
  const other = add(firstOperandValue, secondOperandValue, thirdOperandValue);
</script>

<style>
  .panel {
    mask-image: linear-gradient(
      to right,
      transparent,
      black 10%,
      black 90%,
      tan
    );
  }
</style>
",
    );
}

#[test]
fn an_argument_is_as_short_in_an_indented_script_as_in_a_file() {
    let source = "<script>
  $effect(() => {
    if (total) {
      const [startX, startY] =
        getCoordinatesForPercentage(cumulativePercentage);
    }
  });
</script>
";
    check(source, source);
}
