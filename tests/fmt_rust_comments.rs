use std::path::Path;
use std::process::{Command, Output};

const LOST: &[&str] = &[
    "trait A<T>\nwhere\n    T: Copy, // one\n    // two\n{\n}\nfn  b( ) {}\n",
    "trait A<T>\nwhere\n    T: Copy, /* one */\n{\n}\nfn  b( ) {}\n",
    "trait A<T>\nwhere\n    T: Copy, // one\n{\n    fn  a( );\n}\n",
];

const KEPT: &[(&str, &str)] = &[
    (
        "fn  a( ) {} // one\n\n/* two */\nconst B:&str=\"// three\";\n",
        "fn a() {} // one\n\n/* two */\nconst B: &str = \"// three\";\n",
    ),
    (
        "struct A<T>\nwhere\n    T: Copy, // one\n{\n    a:T,\n}\n",
        "struct A<T>\nwhere\n    T: Copy, // one\n{\n    a: T,\n}\n",
    ),
];

fn fmt(root: &Path, text: &str) -> (Output, String) {
    let path = root.join("a.rs");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "a.rs"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    (output, std::fs::read_to_string(&path).unwrap())
}

#[test]
fn a_file_rustfmt_would_drop_a_comment_from_is_left_as_it_was() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for source in LOST {
        let (output, text) = fmt(root, source);
        let printed = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(text, *source, "{printed}");
        assert_eq!(output.status.code(), Some(2), "{printed}");
        assert!(
            printed.contains("a.rs  rustfmt drops a comment from this file"),
            "{printed}"
        );
    }
    for (source, want) in KEPT {
        let (output, text) = fmt(root, source);
        assert_eq!(text, *want);
        assert_eq!(output.status.code(), Some(0));
    }
}
