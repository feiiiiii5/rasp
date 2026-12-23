#![cfg(all(feature = "markup", feature = "js"))]

use std::process::Command;

const INPUT: &str = r#"<p>{{ name || "a default text that is long enough for a line" || another.default.text }}</p>
<p title="{{ name || 'a default text that is long enough for a line' || another.default }}"></p>
<p [a]="name || 'a default text that is long enough for a line' || another.default.text"></p>
<p [a]="name || 'a default text that is long enough for a line' || another.text | translate"></p>
<p *ngIf="name || 'a default text that is long enough for a line' || another.default.text"></p>
<p *ngIf="name || 'a default text that is long enough for a line' || another.text; else b"></p>
<p *ngFor="let a of names || defaultNamesThatAreLongEnoughForALine || another.default.text"></p>
<p (a)="name && saveTheTextThatIsLongEnoughForMoreThanALine(another.default.text.of.it)"></p>
<p (a)="name || saveTheTextThatIsLongEnoughForMoreThanALine(another.default.text.of.it); b()"></p>
@if (name || "a default text that is long enough for a line" || another.default.text.of.it) {}
@if (name || "a default text that is long enough for a line" || another.default.text; as a) {}
@for (a of names || defaultNamesThatAreLongEnoughForALine || another.default.texts; track a) {}
@let a = name || "a default text that is long enough for a line" || another.default.text.of.it;
"#;

const EXPECTED: &str = r#"<p>
  {{
    name ||
      "a default text that is long enough for a line" ||
      another.default.text
  }}
</p>
<p
  title="{{
    name || 'a default text that is long enough for a line' || another.default
  }}"
></p>
<p
  [a]="
    name ||
    'a default text that is long enough for a line' ||
    another.default.text
  "
></p>
<p
  [a]="
    name || 'a default text that is long enough for a line' || another.text
      | translate
  "
></p>
<p
  *ngIf="
    name ||
    'a default text that is long enough for a line' ||
    another.default.text
  "
></p>
<p
  *ngIf="
    name || 'a default text that is long enough for a line' || another.text;
    else b
  "
></p>
<p
  *ngFor="
    let a of names ||
      defaultNamesThatAreLongEnoughForALine ||
      another.default.text
  "
></p>
<p
  (a)="
    name &&
      saveTheTextThatIsLongEnoughForMoreThanALine(another.default.text.of.it)
  "
></p>
<p
  (a)="
    name ||
      saveTheTextThatIsLongEnoughForMoreThanALine(another.default.text.of.it);
    b()
  "
></p>
@if (
  name ||
  "a default text that is long enough for a line" ||
  another.default.text.of.it
) {}
@if (
  name ||
    "a default text that is long enough for a line" ||
    another.default.text;
  as a
) {}
@for (
  a of names || defaultNamesThatAreLongEnoughForALine || another.default.texts;
  track a
) {}
@let a =
  name ||
  "a default text that is long enough for a line" ||
  another.default.text.of.it;
"#;

#[test]
fn operators_indent_where_prettier_indents_them() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.component.html");
    std::fs::write(&path, INPUT).unwrap();
    for run in ["first", "second"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache", "a.component.html"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            EXPECTED,
            "{run} run"
        );
    }
}
