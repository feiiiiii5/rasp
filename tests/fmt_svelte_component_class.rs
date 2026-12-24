#![cfg(all(feature = "markup", feature = "js"))]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str) -> String {
    rasp_with("{}", text)
}

fn rasp_with(config: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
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
fn a_component_receives_its_class_as_written() {
    check(
        r#"<Card class="  a   b " rel="a   b" accept="a,b" />
<ui.Card class="  a   b " />
<svelte:component this={Item} class="  a   b " />
<svelte:self class="  a   b " />
<svelte:element this={tag} class="  a   b "></svelte:element>
<slot class="  a   b " />
<Card class="{open ? 'a  b' : ''}  c " />
<Card
  class="a
    b"
/>
"#,
        r#"<Card class="  a   b " rel="a   b" accept="a,b" />
<ui.Card class="  a   b " />
<svelte:component this={Item} class="  a   b " />
<svelte:self class="  a   b " />
<svelte:element this={tag} class="  a   b "></svelte:element>
<slot class="  a   b " />
<Card class="{open ? 'a  b' : ''}  c " />
<Card
  class="a
    b"
/>
"#,
    );
}

#[test]
fn a_component_receives_its_style_as_written() {
    check(
        r#"<Card style="  not   css " />
<Card style="color:red;  top:{y}px" />
"#,
        r#"<Card style="  not   css " />
<Card style="color:red;  top:{y}px" />
"#,
    );
}

#[test]
fn the_class_of_an_element_collapses_outside_its_expressions() {
    check(
        r#"<div class="  a   b "></div>
<my-card class="  a   b "></my-card>
<div class="{open ? 'a  b' : ''}  c   "></div>
<div class="a   {b}   {c}"></div>
<div
  class="
    a   b
    c
  "
  id="d">text</div>
"#,
        r#"<div class="  a b"></div>
<my-card class="  a b"></my-card>
<div class="{open ? 'a  b' : ''}  c"></div>
<div class="a {b}   {c}"></div>
<div
  class="
    a b
    c
  "
  id="d"
>
  text
</div>
"#,
    );
}

#[test]
fn attributes_with_lists_stay_as_written() {
    check(
        r#"<a rel="noopener   noreferrer" href="/">link</a>
<input accept=".png,.jpg" />
<p aria-describedby=" one   two "></p>
"#,
        r#"<a rel="noopener   noreferrer" href="/">link</a>
<input accept=".png,.jpg" />
<p aria-describedby=" one   two "></p>
"#,
    );
}

#[test]
fn a_class_loses_the_same_spaces_with_windows_line_endings() {
    let source = r#"<div
  class="a \
   b  c   \

  d {x}  \
  e  {y}  f  \
"
></div>
<p class="  one   two  \
    three   \
  four  ">t</p>
"#
    .replace('\\', "");
    let expected = r#"<div
  class="a
   b c

  d {x}  \
  e {y}  f
"
></div>
<p
  class="  one two
    three
  four"
>
  t
</p>
"#
    .replace('\\', "");
    check(&source, &expected);
    let [source, expected] = [source, expected].map(|text| text.replace('\n', "\r\n"));
    let config = r#"{ "endOfLine": "crlf" }"#;
    assert_eq!(rasp_with(config, &source), expected);
    assert_eq!(rasp_with(config, &expected), expected, "second run");
}
