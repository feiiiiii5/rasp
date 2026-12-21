#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"<div class="posts">
@if (postsQuery.isPending()) {
Loading...
} @else if (postsQuery.isError()) {
<span>Error: {{ postsQuery.error().message }}</span>
} @else {
<ul>
@for (post of postsQuery.data(); track post.id) {
<li><a (click)="setPostId.emit(post.id)" [class.active]="post.id === activeId">{{ post.title | titlecase }}</a></li>
} @empty {
<li>No posts</li>
}
</ul>
}
@switch (mode) {
@case ('compact') {
<post-compact [post]="current"/>
}
@default {
<post [post]="current"></post>
}
}
</div>
"#;

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn format_stdin(program: &Path, prefix: &[&str], filepath: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", filepath])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

fn assert_matches_prettier(filepath: &str) -> String {
    let expected = format_stdin(&prettier(), &[], filepath, SOURCE);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused {filepath}: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let actual = format_stdin(&rasp, &["fmt"], filepath, SOURCE);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused {filepath}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    let expected = String::from_utf8_lossy(&expected.stdout).into_owned();
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        expected,
        "{filepath}"
    );
    expected
}

#[test]
fn component_html_files_format_as_angular_templates() {
    let angular = assert_matches_prettier("src/app/posts.component.html");
    let html = assert_matches_prettier("src/app/posts.html");
    assert_ne!(angular, html, "the source formats the same as plain HTML");
}
