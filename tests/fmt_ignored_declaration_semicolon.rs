#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"// prettier-ignore
type A  = B;
// prettier-ignore
type G  = H
// prettier-ignore
import  x = require('y');
// prettier-ignore
declare function  f(): void;
// prettier-ignore
declare module  "m";
// prettier-ignore
export =  x;
// prettier-ignore
export as namespace  X;
// prettier-ignore
export type  E = F;
// prettier-ignore
function  g(): void;
function g() {}
abstract class C {
  // prettier-ignore
  m(): void  ;
  m() {}
  // prettier-ignore
  abstract  n(): void;
  // prettier-ignore
  [k:  string]: any;
}
declare namespace N {
  // prettier-ignore
  type  T = 1;
}
// prettier-ignore
type  W = 1 // trailing
// prettier-ignore
type A  = B;
// prettier-ignore
const  x = 1;
// prettier-ignore
let  y = 2;
// prettier-ignore
foo(  1);
// prettier-ignore
export type E  = F;
// prettier-ignore
declare const  z: number;
// prettier-ignore
import  a from 'a';
// prettier-ignore
export  { a };
class K {
  // prettier-ignore
  p  = 1;
  q = 2;
}
interface I {
  // prettier-ignore
  a:  string;
  b: number;
}
// prettier-ignore
abstract class  M {}
// prettier-ignore
type G  = H
type Z = 1;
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

fn format_stdin(program: &Path, prefix: &[&str], semi: bool, text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join(".prettierrc"), format!("{{\"semi\":{semi}}}\n"))
        .unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", "ignored.ts"])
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

#[test]
fn ignored_typescript_declarations_keep_their_source_terminator_like_prettier() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for semi in [false, true] {
        let expected = format_stdin(&prettier, &[], semi, SOURCE);
        assert_eq!(
            expected.status.code(),
            Some(0),
            "prettier refused the source with semi {semi}: {}",
            String::from_utf8_lossy(&expected.stderr)
        );
        let actual = format_stdin(&rasp, &["fmt"], semi, SOURCE);
        assert_eq!(
            actual.status.code(),
            Some(0),
            "rasp refused the source with semi {semi}: {}",
            String::from_utf8_lossy(&actual.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout),
            String::from_utf8_lossy(&expected.stdout),
            "semi {semi}"
        );
    }
}
