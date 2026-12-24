#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

fn rasp(dir: &Path, text: &str) -> String {
    let path = dir.join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn check(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    assert_eq!(rasp(dir.path(), source), expected);
    assert_eq!(rasp(dir.path(), expected), expected, "second run");
}

#[test]
fn a_script_with_types_and_no_lang_is_formatted() {
    check(
        r#"<script context="module">
export type A = { b:string }
</script>

<script>
interface A { b:string }
let a:A = $state({ b:'c' })
let c = a as A;
</script>

<p>{a.b}</p>
"#,
        r#"<script context="module">
  export type A = { b: string };
</script>

<script>
  interface A {
    b: string;
  }
  let a: A = $state({ b: "c" });
  let c = a as A;
</script>

<p>{a.b}</p>
"#,
    );
}

#[test]
fn a_script_in_plain_js_or_with_an_error_prints_as_before() {
    check(
        "<script>\nlet a = b < c > (d)\n</script>\n\n<p>{a}</p>\n",
        "<script>\n  let a = (b < c) > d;\n</script>\n\n<p>{a}</p>\n",
    );
    let broken = "<script>\n  let a = ;\n  const   b = 1\n</script>\n\n<p>a</p>\n";
    check(broken, broken);
}
