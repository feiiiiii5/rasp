#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const SOURCE: &str = r##"<div>
  <span i18n>Updated
  {minutes, plural, =0 {just now} =1 {one minute ago} other {{{ minutes }} minutes ago}}</span>
  <a i18n class="link" href="#">Some  words
     over two lines</a>
  <ng-container i18n>{count, plural,
    =1 {one item}
    other {many items}
  }</ng-container>
  <span i18n> spaces at
    both ends </span>
  <b i18n>one  line</b>
</div>
"##;

const FORMATTED: &str = r##"<div>
  <span i18n
    >Updated
  {minutes, plural, =0 {just now} =1 {one minute ago} other {{{ minutes }} minutes ago}}</span
  >
  <a i18n class="link" href="#"
    >Some  words
     over two lines</a
  >
  <ng-container i18n>{count, plural,
    =1 {one item}
    other {many items}
  }</ng-container>
  <span i18n> spaces at
    both ends </span>
  <b i18n>one  line</b>
</div>
"##;

fn format(dir: &Path, text: &str) -> String {
    let path = dir.join("a.component.html");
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

#[test]
fn translated_text_over_several_lines_moves_only_the_brackets_of_its_element() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    assert_eq!(format(dir.path(), SOURCE), FORMATTED);
    assert_eq!(format(dir.path(), FORMATTED), FORMATTED, "second run");
}
