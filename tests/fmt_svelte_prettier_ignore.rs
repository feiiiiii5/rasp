#![cfg(feature = "js")]

use std::process::Command;

const SETTLED: &[&str] = &[
    "<script>\n  // prettier-ignore\n  const a = [\n    1,0,\n    0,1,\n  ];\n  const b = 1;\n</script>\n",
    "<script>\n  const a = {\n    // prettier-ignore\n    m: [\n      1,0,\n      0,1,\n    ],\n  };\n</script>\n",
    "<script lang=\"ts\">\n  // prettier-ignore\n  type A = {\n    a:1,\n\n      b:2 };\n</script>\n",
    "<script>\n  // prettier-ignore\n  const a = [\n1,0,\n      0,1,\n];\n</script>\n",
    "<script>\n  // prettier-ignore\n  const a = b(1,0,`\n  c\nd\n`,\n    0);\n  const e = `\nf\n  g`;\n</script>\n",
    "<script>\n  function a() {\n    /* prettier-ignore */\n    if (b) {\n      c( );\n    }\n    return 1;\n  }\n</script>\n",
    "<p\n  class={a({\n    // prettier-ignore\n    b: [\n      1,0,\n    ],\n  })}\n>\n  c\n</p>\n",
];

fn fmt(root: &std::path::Path, text: &str) -> String {
    let path = root.join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "a.svelte"])
        .current_dir(root)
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
fn ignored_code_in_a_svelte_file_keeps_its_lines() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let mut wrong = Vec::new();
    for source in SETTLED {
        let formatted = fmt(root, source);
        if formatted != *source {
            wrong.push(format!("{source}rasp:\n{formatted}"));
        }
        let crlf = source.replace('\n', "\r\n");
        std::fs::write(root.join(".prettierrc"), "{ \"endOfLine\": \"crlf\" }\n").unwrap();
        let formatted = fmt(root, &crlf);
        std::fs::remove_file(root.join(".prettierrc")).unwrap();
        if formatted != crlf {
            wrong.push(format!("crlf {source:?}\nrasp:\n{formatted:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
