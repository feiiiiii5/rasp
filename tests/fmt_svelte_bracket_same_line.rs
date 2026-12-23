#![cfg(all(feature = "markup", feature = "js"))]

use std::process::Command;

const SOURCE: &str = "\
<Card title=\"a rather long title for a card\" subtitle=\"another long text\" {open} />
<input type=\"text\" placeholder=\"a rather long placeholder text\" bind:value={name} />
<Card title=\"short\" />
<Card
  title=\"a rather long title for a card\"
  subtitle=\"another long text\" // why
/>
";

fn format(config: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
    let path = dir.path().join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.svelte"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_self_closing_tag_ends_on_the_line_of_its_last_attribute_with_bracket_same_line() {
    let expected = "\
<Card
  title=\"a rather long title for a card\"
  subtitle=\"another long text\"
  {open} />
<input
  type=\"text\"
  placeholder=\"a rather long placeholder text\"
  bind:value={name} />
<Card title=\"short\" />
<Card
  title=\"a rather long title for a card\"
  subtitle=\"another long text\" // why
/>
";
    let config = "{ \"bracketSameLine\": true }";
    assert_eq!(format(config, SOURCE), expected);
    assert_eq!(format(config, expected), expected);
}

#[test]
fn a_self_closing_tag_ends_on_its_own_line_by_default() {
    let expected = "\
<Card
  title=\"a rather long title for a card\"
  subtitle=\"another long text\"
  {open}
/>
<input
  type=\"text\"
  placeholder=\"a rather long placeholder text\"
  bind:value={name}
/>
<Card title=\"short\" />
<Card
  title=\"a rather long title for a card\"
  subtitle=\"another long text\" // why
/>
";
    assert_eq!(format("{}", SOURCE), expected);
}

#[test]
fn an_empty_block_element_ends_on_its_own_line_with_bracket_same_line() {
    let source = "\
<div class=\"a\"></div>
<div class=\"a rather long list of classes\" style=\"width: 10px\" title=\"a title\"></div>
<div
  class=\"a rather long list of classes\"
  style=\"width: 10px; height: 100px\"
  title=\"a title\"
></div>
<p
  onclick={() => {
    go();
  }}
></p>
";
    let expected = "\
<div class=\"a\"></div>
<div class=\"a rather long list of classes\" style=\"width: 10px\" title=\"a title\">
</div>
<div
  class=\"a rather long list of classes\"
  style=\"width: 10px; height: 100px\"
  title=\"a title\">
</div>
<p
  onclick={() => {
    go();
  }}>
</p>
";
    let config = "{ \"bracketSameLine\": true }";
    assert_eq!(format(config, source), expected);
    assert_eq!(format(config, expected), expected);
}

#[test]
fn an_empty_element_keeps_one_attribute_per_line() {
    let source = "<button class=\"a\" onclick={b}></button>\n\n<span c></span>\n";
    assert_eq!(
        format(r#"{"singleAttributePerLine": true}"#, source),
        "<button\n  class=\"a\"\n  onclick={b}\n></button>\n\n<span c></span>\n"
    );
    assert_eq!(
        format(
            r#"{"singleAttributePerLine": true, "bracketSameLine": true}"#,
            source
        ),
        "<button\n  class=\"a\"\n  onclick={b}></button>\n\n<span c></span>\n"
    );
}
