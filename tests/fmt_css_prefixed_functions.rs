#![cfg(feature = "js")]

use std::process::Command;

fn formatted(name: &str, source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(name);
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", name])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

const EXPECTED: &str = "a {
  background-image:
    url(a.png),
    -webkit-gradient(
        linear,
        left top,
        from(rgba(255, 255, 255, 0.7)),
        to(rgba(255, 255, 255, 0.1))
      );
  background-image:
    -webkit-linear-gradient(
      top,
      rgba(255, 255, 255, 0.7),
      rgba(255, 255, 255, 0.1) 20px
    ),
    url(a.png);
  background-image: image-set(
    -webkit-linear-gradient(
        top,
        rgba(255, 255, 255, 0.7),
        rgba(255, 255, 255, 0.1) 20px
      ),
    url(a.png)
  );
  background-image:
    url(a.png),
    linear-gradient(
      top,
      rgba(255, 255, 255, 0.7),
      rgba(255, 255, 255, 0.1) 20px,
      rgba(255, 255, 255, 0)
    );
  background: #fff -webkit-linear-gradient(
      top,
      rgba(255, 255, 255, 0.7),
      rgba(255, 255, 255, 0.1) 20px
    );
}
";

#[test]
fn a_function_with_a_vendor_prefix_in_a_list_is_indented_once_more() {
    let source = EXPECTED
        .split(";\n")
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join(";\n");
    for name in ["a.css", "a.scss", "a.less"] {
        assert_eq!(formatted(name, &format!("{source}\n")), EXPECTED);
        assert_eq!(formatted(name, EXPECTED), EXPECTED, "second run");
    }
}
