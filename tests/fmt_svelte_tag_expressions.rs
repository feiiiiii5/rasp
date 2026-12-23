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
fn an_expression_in_text_breaks_from_its_column() {
    check(
        r#"<p>{open ? "The panel is open and shows its content" : "The panel is closed and shows only its label"}</p>
<p>{open?"yes":'no'} and some more text here {format(first.value.nested.property, second.value.nested.property)} end</p>
<div><p>Total of {items.length} entries, of which {items.filter((item) => item.done).length} are done and {items.filter((item) => !item.done).length} are not</p></div>
"#,
        r#"<p>
  {open
    ? "The panel is open and shows its content"
    : "The panel is closed and shows only its label"}
</p>
<p>
  {open ? "yes" : "no"} and some more text here {format(
    first.value.nested.property,
    second.value.nested.property,
  )} end
</p>
<div>
  <p>
    Total of {items.length} entries, of which {items.filter((item) => item.done)
      .length} are done and {items.filter((item) => !item.done).length} are not
  </p>
</div>
"#,
    );
}

#[test]
fn tags_and_signatures_break_from_their_column() {
    check(
        "{#if first}
  {@const total = items.filter((item) => item.visible).reduce((sum, item) => sum + item.count, 0)}
  {@const { a, b } = f(first.value.nested.property, second.value.nested.property, thirds)}
  {@render child({ first: first.value.nested.property, second: second.value.nested.property })}
  {@html DOMPurify.sanitize(first.value.nested.property.content, second.nested.options.html)}
  <p {@attach tooltip(first.value.nested.property.content, second.nested.options.html.first)}>x</p>
  {const area=width*height}
  {let one = 1, two = 'two'}
  <p>{area}{one}{two}</p>
  {first && second.value.nested.property.first && second.value.nested.property.second.third}
{/if}
{#snippet row(item, index = 0)}<p>{item}</p>{/snippet}
{#snippet wide(firstParameter, secondParameter, thirdParameter, fourthParameter, fifths)}
  <p>{firstParameter}</p>
{/snippet}
",
        r#"{#if first}
  {@const total = items
    .filter((item) => item.visible)
    .reduce((sum, item) => sum + item.count, 0)}
  {@const { a, b } = f(
    first.value.nested.property,
    second.value.nested.property,
    thirds,
  )}
  {@render child({
    first: first.value.nested.property,
    second: second.value.nested.property,
  })}
  {@html DOMPurify.sanitize(
    first.value.nested.property.content,
    second.nested.options.html,
  )}
  <p
    {@attach tooltip(
      first.value.nested.property.content,
      second.nested.options.html.first,
    )}
  >
    x
  </p>
  {const area = width * height}
  {let one = 1,
    two = "two"}
  <p>{area}{one}{two}</p>
  {first &&
    second.value.nested.property.first &&
    second.value.nested.property.second.third}
{/if}
{#snippet row(item, index = 0)}<p>{item}</p>{/snippet}
{#snippet wide(
  firstParameter,
  secondParameter,
  thirdParameter,
  fourthParameter,
  fifths,
)}
  <p>{firstParameter}</p>
{/snippet}
"#,
    );
}

#[test]
fn a_debug_tag_keeps_its_list_of_names() {
    check("{@debug a, b}\n", "{@debug a, b}\n");
}
