#![cfg(feature = "js")]

#[path = "support/knip.rs"]
mod knip;

use std::process::Command;

use knip::knip_parity;

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn deadcode(root: &std::path::Path, args: &[&str]) -> (String, String, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("deadcode")
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code(),
    )
}

#[test]
fn a_script_beside_its_declaration_is_used_when_the_pair_is_imported() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            (
                "package.json",
                "{\"name\":\"twins\",\"main\":\"src/index.ts\"}\n",
            ),
            (
                "src/index.ts",
                "import { twin } from './twin';\nexport const all = twin;\n",
            ),
            ("src/twin.d.ts", "export const twin: number;\n"),
            (
                "src/twin.js",
                "import { inner } from './inner';\nexport const twin = inner;\n",
            ),
            ("src/inner.js", "export const inner = 1;\n"),
            ("src/lost.js", "export const lost = 1;\n"),
        ],
    );
    let (out, err, _) = deadcode(dir.path(), &["--reporter", "json"]);
    for used in ["twin.js", "twin.d.ts", "inner.js"] {
        assert!(!out.contains(used), "{used}: {out}{err}");
    }
    assert!(out.contains("src/lost.js"), "{out}{err}");
}

#[test]
fn matches_knip_on_declaration_files_in_tsconfig() {
    knip_parity("js-types-entry");
}

#[test]
fn matches_knip_on_type_references() {
    knip_parity("js-type-references");
}
