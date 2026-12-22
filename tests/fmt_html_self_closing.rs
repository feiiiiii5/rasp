#![cfg(feature = "js")]

use std::process::Command;

fn fmt(text: &str) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let file = dir.path().join("page.html");
    std::fs::write(&file, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .env("RASP_NO_CACHE", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    (
        std::fs::read_to_string(&file).unwrap(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

#[test]
fn a_self_closing_element_inside_one_of_the_same_name_is_closed() {
    let page = "<!DOCTYPE html>
<html>
  <head>
    <th:block th:if=\"${head != null}\">
        <th:block th:replace=\"${head}\" />
    </th:block>
  </head>
  <body>
    <c-box>
      <c-box />
      <p>one</p>
    </c-box>
  </body>
</html>
";
    let formatted = "<!doctype html>
<html>
  <head>
    <th:block th:if=\"${head != null}\">
      <th:block th:replace=\"${head}\" />
    </th:block>
  </head>
  <body>
    <c-box>
      <c-box />
      <p>one</p>
    </c-box>
  </body>
</html>
";
    for text in [page, formatted] {
        let (text, shown) = fmt(text);
        assert_eq!(text, formatted, "{shown}");
    }
}

#[test]
fn a_page_with_a_missing_end_tag_is_left_alone() {
    let page = "<main>\n<c-box>\n<c-box>\n<c-box />\n</c-box>\n</main>\n";
    let (text, shown) = fmt(page);
    assert_eq!(text, page);
    assert!(
        shown.contains("unexpected end tag at 42..49 at 6:1"),
        "{shown}"
    );
}
