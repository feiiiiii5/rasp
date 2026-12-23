#![cfg(feature = "js")]

use std::fmt::Write;
use std::process::Command;

fn formatted(source: &str) -> String {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("a.ts");
    std::fs::write(&path, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.ts"])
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

#[test]
fn a_template_of_another_function_keeps_its_text() {
    let mut source = String::new();
    for tag in [
        "css.foo",
        "css.call(a)",
        "css(a)",
        "css!",
        "styled",
        "styled.call(a, \"b\")",
        "styled.a.b",
        "styled(A)(b)",
        "styled(A).withConfig({}).attrs({})",
        "a.extend",
    ] {
        writeln!(source, "{tag}` color :red;  display:flex;`;").unwrap();
    }
    for tag in ["gql.foo", "gql(a)", "graphql(a)", "graphql.persisted"] {
        writeln!(source, "{tag}` query  A{{ a }} `;").unwrap();
    }
    for tag in ["html.raw", "html(a)"] {
        writeln!(source, "{tag}` <div><b  >a</b></div> `;").unwrap();
    }
    for tag in ["md.a", "markdown(a)"] {
        writeln!(source, "{tag}`\n  *  a\n  *  b\n`;").unwrap();
    }
    assert_eq!(formatted(&source), source);
}

#[test]
fn the_tags_prettier_knows_are_formatted() {
    for tag in [
        "css",
        "css.global",
        "css.resolve",
        "styled.div",
        "styled[a]",
        "styled(A)",
        "styled.div.attrs({})",
        "styled(A).attrs({})",
        "styled.div<T>",
        "A.extend",
        "A.extend.attrs({})",
    ] {
        assert_eq!(
            formatted(&format!("{tag}` color :red;  display:flex;`;\n")),
            format!("{tag}`\n  color: red;\n  display: flex;\n`;\n")
        );
    }
    for tag in ["gql", "graphql", "graphql.experimental"] {
        assert_eq!(
            formatted(&format!("{tag}` query  A{{ a }} `;\n")),
            format!("{tag}`\n  query A {{\n    a\n  }}\n`;\n")
        );
    }
}
