#![cfg(feature = "js")]

use std::process::Command;

const SOURCE: &str = r#"<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line">Some more words<b></b></a>
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line">Some more words<i><b></b></i></a>
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line">Some more words<br /></a>
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line">Some more words<my-icon></my-icon></a>
</div>
"#;

const FORMATTED: &str = r#"<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line"
    >Some more words<b></b></a
  >
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line"
    >Some more words<i><b></b></i></a
  >
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line"
    >Some more words<br
  /></a>
</div>
<div>
  <a href="https://example.com/a/rather/long/path/that/fills/the/line"
    >Some more words<my-icon></my-icon></a
  >
</div>
"#;

#[test]
fn an_end_tag_glues_to_an_empty_last_child() {
    for mode in ["html", "none"] {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("a.astro");
        std::fs::write(&path, SOURCE).unwrap();
        std::fs::write(
            project.path().join(".prettierrc"),
            format!("{{ \"astroCompressHTML\": \"{mode}\" }}\n"),
        )
        .unwrap();
        for _ in 0..2 {
            let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
                .args(["fmt", "--no-cache", "a.astro"])
                .current_dir(project.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), FORMATTED);
        }
    }
}
