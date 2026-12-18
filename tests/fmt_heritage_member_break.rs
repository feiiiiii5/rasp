#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "export interface TypeMapCb<GlobalOmitOptions = {}> extends runtime.Types.Utils.Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string> {}
export interface TypeMapCb2 extends runtime.Types.Utils.Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string> {}
export interface TypeMapCb3<GlobalOmitOptions = {}> extends Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string, number> {}
export interface TypeMapCb4<GlobalOmitOptions = {}, Another = string, YetAnother = number> extends Base {}
export interface TypeMapCb5<GlobalOmitOptions = {}> extends runtime.Types.Utils.FnLongerName, Other<A> {}
export interface TypeMapCb6<GlobalOmitOptions = {}> extends runtime.Types.Utils.FnWithoutArgumentsButVeryLongName {}
export interface TypeMapCb7<GlobalOmitOptions = {}> extends runtimeTypes.FnWithoutArgumentsButVeryLongNameHere<A> {}
interface A<T> extends B.C<T> {}
export interface TypeMapCb8<GlobalOmitOptions = {}, Another = string, YetAnother = number> extends runtime.Types.Utils.Fn<{ a: 1 }> {}
export class TypeMapCb<GlobalOmitOptions = {}> implements runtime.Types.Utils.Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string> {}
export class TypeMapCb2<GlobalOmitOptions = {}> extends runtime.Types.Utils.Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string> {}
export interface TypeMapCb3<GlobalOmitOptions = {}> extends aaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbb.ccccccccccccccc.dddd.Fn<{ extArgs: X }, string> {}
export interface TypeMapCb4<G = {}> extends aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb<A, B> {}
let x: runtime.Types.Utils.Fn<{ extArgs: runtime.Types.Extensions.InternalArgs }, string, number> = y
interface A extends a /* c1 */ .b.c<T> {}
interface B extends a.b /* c2 */ .c<T> {}
interface C extends a.b.c /* c3 */ <T> {}
class D implements a.b.c /* c4 */, e.f {}
interface E extends /* c5 */ a.b.c<T> {}
interface F extends a.b /* c6 */ .c /* c7 */ .d<T> {}
interface G extends a /* c8 */ .b<T> {}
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

fn format_stdin(program: &Path, prefix: &[&str], text: &str) -> Output {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", "heritage.ts"])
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
fn qualified_heritage_names_break_like_prettiers_member_lookups() {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], SOURCE);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused the source: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], SOURCE);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused the source: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}
