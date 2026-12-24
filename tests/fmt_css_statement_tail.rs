#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const JS: &str = "const a = () => css`
    ${fadeIn} 0.2s ease-out;
  `;
const b = css`
    color:red;
    ${fadeIn}ms  ease;
  a { ${fadeIn}   0.2s ease-out  ;
    ${x} b; }
  ${a} ${b} .5s;
  ${mixin}
  color: red;
  ${mixin};
  margin: ${a} 0 ${b} 1px;
`;
";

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

fn run(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
    let output = run(program, prefix, name, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {name}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn assert_matches_prettier(name: &str, text: &str) {
    let rasp = Path::new(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier(), &[], name, text);
    let actual = format_stdin(rasp, &["fmt"], name, text);
    assert_eq!(actual, expected, "{name}");
    let again = format_stdin(rasp, &["fmt"], name, &actual);
    assert_eq!(again, actual, "{name} changes on a second run");
}

#[test]
fn placeholder_statements_with_text_are_formatted() {
    assert_matches_prettier("styles.js", JS);
}

#[test]
fn placeholders_in_strings_comments_and_ignored_code_keep_their_spaces() {
    assert_matches_prettier(
        "styles.js",
        "const a = css`
  color:red;
  ${x}   a   b;
  /* x; */
  ${a}   b;
  // y;
  ${a}   c;
  content: \"a; ${x}   b;\";
  background: url(\"data:image/svg+xml;${x}   b;\");
  /* a; ${a}   b; */
  // z; ${a}   b;
  /* prettier-ignore */
  ${a}   b;
  ${a} ${b}   c;
  ${é} \"é;  é\"   b;
  .x { /* prettier-ignore */
    .y { ${a}   b; }
  }
  ${a}   f(a,  b) c;
  ${a}${b}   c   d;
`;
",
    );
}

#[test]
fn placeholders_with_text_keep_carriage_returns() {
    assert_matches_prettier("styles.js", &JS.replace('\n', "\r\n"));
}
