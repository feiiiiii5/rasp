use std::process::Command;

const FILES: &[(&str, &str)] = &[
    (
        "config/predicates.md",
        ";; Predicate definitions.\n\n;; Registers from r0 to r15.\n(define_predicate \"low_register_operand\"\n  (and (match_code \"reg\")\n       (match_test \"REGNO (op) <= 15\")))\n",
    ),
    (
        "config/tune.md",
        "(define_attr \"tune\"\n\t\"one,two\"\n\t(const (symbol_ref \"target_tune\")))\n",
    ),
    (
        "config/darwin.md",
        "/* Machine description patterns.\n\n   Shared by two targets.  */\n\n(define_insn \"high\"\n  [(set (match_operand:SI 0 \"\" \"=b\")\n\t(match_operand 1 \"\" \"\"))]\n  \"\"\n  \"lis %0,ha16(%1)\")\n",
    ),
];

#[test]
fn machine_descriptions_are_not_read_as_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("config")).unwrap();
    for (rel, text) in FILES {
        std::fs::write(root.join(rel), text).unwrap();
    }
    let guide = "The pattern:\n\n(define_insn \"high\")\n\n* one\n";
    std::fs::write(root.join("guide.md"), guide).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    for (rel, text) in FILES {
        assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), text);
    }
    assert_eq!(
        std::fs::read_to_string(root.join("guide.md")).unwrap(),
        guide.replace("* one", "- one")
    );
}
