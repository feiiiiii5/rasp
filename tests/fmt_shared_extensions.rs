use std::path::Path;
use std::process::{Command, Output};

const FILES: &[(&str, &str)] = &[
    (
        "src/ops.inc",
        "// Opcode table, included with a different OP each time.\n#ifndef OP\n#define OP(name, width)\n#endif\nOP(ADD, 1)\nstatic bool less(int a, int b) { return a<b && b>a; }\n#undef OP\n",
    ),
    ("src/table.inc", "0x00, 0x01,\n0x02, 0x03,\n"),
    (
        "man/tool.1.scd",
        "tool(1)\n\n# NAME\n\ntool - prints *bold* and _underlined_ text\n\n*-h, --help*\n\tShow help.\n",
    ),
    (
        "src/grammar.yy",
        "%token NUM\n%%\nexpr: expr '+' NUM { $$ = $1 + $3; } | NUM ;\n%%\n",
    ),
    (
        "slice/Hello.ice",
        "module Demo { interface Hello { void sayHello(); } }\n",
    ),
    (
        "share/ini.syntax",
        "context default\n    keyword \"=\" yellow\n    spellcheck\n",
    ),
    (
        "share/sh.syntax",
        "context default\n    keyword whole if yellow\n\ncontext exclusive \" \" green\n",
    ),
];

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn files_whose_extension_belongs_to_another_language_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(root.join("page.html"), "<p>hello</p>\n").unwrap();
    let output = rasp(&root, &["fmt", "."]);
    for (rel, text) in FILES {
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            *text,
            "{rel} changed"
        );
    }
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
