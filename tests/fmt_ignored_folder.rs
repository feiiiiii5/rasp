use std::process::Command;

fn formatted(ignore: &str) -> Vec<&'static str> {
    let files = ["a.ts", "a.tsx", "src/b.ts", "src/b.tsx", "src/deep/c.tsx"];
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir_all(root.join("src/deep")).unwrap();
    std::fs::write(root.join(".prettierignore"), ignore).unwrap();
    for file in files {
        std::fs::write(root.join(file), "a  =  1\n").unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", "."])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    files
        .into_iter()
        .filter(|file| std::fs::read_to_string(root.join(file)).unwrap() == "a = 1;\n")
        .collect()
}

#[test]
fn a_pattern_cannot_bring_back_a_file_of_an_ignored_folder() {
    assert_eq!(formatted("*\n!**/*.tsx\n"), ["a.tsx"]);
    assert_eq!(formatted("src/\n!src/b.tsx\n"), ["a.ts", "a.tsx"]);
}

#[test]
fn a_pattern_brings_back_files_when_their_folder_is_not_ignored() {
    assert_eq!(
        formatted("*\n!*/\n!**/*.tsx\n"),
        ["a.tsx", "src/b.tsx", "src/deep/c.tsx"]
    );
    assert_eq!(
        formatted("src/*\n!src/b.tsx\n"),
        ["a.ts", "a.tsx", "src/b.tsx"]
    );
}
