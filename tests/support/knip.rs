use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn tool(env: &str, names: &[&str]) -> PathBuf {
    if let Some(path) = std::env::var_os(env) {
        return PathBuf::from(path);
    }
    std::env::var_os("PATH")
        .map_or_default(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "{} must be installed to run the deadcode parity tests",
                names[0]
            )
        })
}

fn rasp() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rasp"))
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            _ = std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/deadcode")
        .join(name);
    copy(&source, dir.path());
    dir
}

fn run(program: &Path, args: &[&str], cwd: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn issues(value: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for row in value["issues"].as_array().unwrap() {
        let file = row["file"].as_str().unwrap();
        for (key, list) in row.as_object().unwrap() {
            let Some(list) = list.as_array() else {
                continue;
            };
            for item in list {
                _ = out.insert(format!("{file} {key} {item}"));
            }
        }
    }
    out
}

pub(crate) fn knip_parity(name: &str) {
    let knip = tool("RASP_PARITY_KNIP", &["knip", "knip.cmd"]);
    let dir = fixture(name);
    let theirs = run(&knip, &["--no-progress", "--reporter", "json"], dir.path());
    let ours = run(
        &rasp(),
        &["deadcode", "--lang", "js", "--reporter", "json"],
        dir.path(),
    );
    let theirs: Value = serde_json::from_slice(&theirs.stdout).unwrap();
    let ours: Value = serde_json::from_slice(&ours.stdout).unwrap();
    let theirs = issues(&theirs);
    let ours = issues(&ours["js"]);
    assert!(!theirs.is_empty(), "knip found nothing in {name}");
    assert_eq!(
        ours.difference(&theirs).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "reported by rasp only"
    );
    assert_eq!(
        theirs.difference(&ours).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "reported by knip only"
    );
}
