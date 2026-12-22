#![cfg(feature = "sql")]

use std::process::{Command, Output};

const MIGRATION: &str = r#"ALTER TABLE "groups" ADD COLUMN "externalId" varchar(255);--> statement-breakpoint
ALTER TABLE "groups" ADD COLUMN "isProvisioned" boolean DEFAULT false NOT NULL; --> statement-breakpoint
CREATE UNIQUE INDEX "groups_externalId_idx" ON "groups" ("externalId");--> statement-breakpoint
CREATE UNIQUE INDEX "users_externalId_idx" ON "users" ("externalId");
"#;

fn run(root: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn a_comment_after_a_long_statement_stays_behind_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("migration.sql");
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".sqruff"),
        "[sqruff]\ndialect = postgres\nrules = LT05\n",
    )
    .unwrap();
    for args in [&["fmt", "--no-cache"][..], &["lint", "--fix"][..]] {
        std::fs::write(&path, MIGRATION).unwrap();
        drop(run(dir.path(), args));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            MIGRATION,
            "{args:?}"
        );
    }
    let output = run(dir.path(), &["lint", "--output-format", "json"]);
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let long = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["rule"] == "sqruff/LT05")
        .count();
    assert_eq!(long, 3);
}

#[test]
fn a_comment_inside_a_long_statement_goes_above_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("query.sql");
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        &path,
        "SELECT\n    some_long_name_of_a_column_in_the_table AS another_name, -- the first column of the table\n    b\nFROM c;\n",
    )
    .unwrap();
    assert!(run(dir.path(), &["fmt", "--no-cache"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "SELECT\n    -- the first column of the table\n    some_long_name_of_a_column_in_the_table AS another_name,\n    b\nFROM c;\n"
    );
}
