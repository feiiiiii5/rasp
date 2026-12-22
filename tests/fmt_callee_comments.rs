#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const OWN_LINE: &str = "(function (m) {
  return m;
})
/****/
/***/ ([
  1,
]);
foo
/* a */
(1);
foo
/* a */ (1);
foo
// a
(1);
foo

/* a */

/* b */
// c
(1, 2);
foo
/**
 * a
 */
(1);
foo(1)
/* a */
(2);
foo
/* a */
(...a);
foo
// a
(() => {
  x;
}, 1);
foo
/* a */
({ a: 1 });
foo
/* a */
([1], [2]);
foo
/* a */
(bar
/* b */
(1));
foo
/* a */
?.(1);
(foo /* a */)
/* b */
(1);
it
// a
(\"x\", () => {
  x;
});
useEffect
/* a */
(() => {
  x;
}, [a]);
const a = foo
/* a */
(1);
class A extends B {
  constructor() {
    super
    /* a */
    (1);
  }
}
";

const CHAINS: &str = "foo.bar
/* a */
(1);
foo.bar
// a
(1).baz(2);
foo.bar(1)
/* a */
(2).baz(3).qux(4);
foo.bar.baz
/* a */
(1).then(function () {
  x;
}).catch(y);
foo.b[a]()
/* a */
(1).c(3);
foo.bar()?.baz
/* a */
?.(1).qux(2);
foo.bar /* a */ (1).baz(2).qux(3);
foo.bar // a
(1).baz(2).qux(3);
";

const SAME_LINE: &str = "foo /* a */ (1);
foo /* a */ /* b */ (1);
foo /* a */ ((1));
foo /* a */ (/* b */ 1);
foo /* ( */ (1);
foo /* a */ ?.(1);
foo /* a */
/* b */
(1);
foo /* a */ (
// b
1);
foo // a
(1);
foo // (
(1);
foo // a
// b
/* c */ (1);
foo
/* a */
();
foo /* a */ ();
";

const SETTLED_BY_PRETTIERS_SECOND_PASS: &str = "foo /* a */
(1);
foo /* a */ (/* b */
1);
(foo /* a */)(1);
(foo /* a */) /* b */ (1);
foo /* a */ /* b */
/* c */ (1, 2);
";

const BUNDLE: &str = "/******/ (function(modules) { // webpackBootstrap
/******/ \treturn 1;
/******/ })
/************************************************************************/
/******/ ([
/* 0 */
/***/ (function(module, exports) {

module.exports = 1;

/***/ }),
/* 1 */
/***/ (function(module, exports) {

/***/ })
/******/ ]);
";

const CASTS: &str = "foo /** @type {A} */((x));
foo.bar /** @type {A} */((x));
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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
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

fn assert_matches_prettier(name: &str, text: &str) {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], name, text);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused {name}: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], name, text);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused {name}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}

fn rasp(name: &str, text: &str) -> String {
    let output = format_stdin(Path::new(env!("CARGO_BIN_EXE_rasp")), &["fmt"], name, text);
    assert_eq!(
        output.status.code(),
        Some(0),
        "rasp refused {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn own_line_comments_after_a_callee_move_into_the_arguments() {
    assert_matches_prettier("own_line.js", OWN_LINE);
    assert_matches_prettier("own_line.ts", OWN_LINE);
}

#[test]
fn comments_after_a_member_chain_callee_move_into_the_arguments() {
    assert_matches_prettier("chains.js", CHAINS);
}

#[test]
fn same_line_comments_after_a_callee_move_only_when_they_reach_the_argument() {
    assert_matches_prettier("same_line.js", SAME_LINE);
}

#[test]
fn comments_prettier_moves_on_its_second_pass_move_at_once() {
    let source = SETTLED_BY_PRETTIERS_SECOND_PASS;
    let pass = |text: &str| {
        let output = format_stdin(&prettier(), &[], "settled.js", text);
        assert_eq!(output.status.code(), Some(0), "prettier refused the source");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let settled = pass(&pass(source));
    assert_eq!(pass(&settled), settled);
    assert_eq!(rasp("settled.js", source), settled);
}

#[test]
fn a_webpack_bundle_indents_its_modules_like_prettier() {
    assert_matches_prettier("bundle.js", BUNDLE);
}

#[test]
fn formatting_the_moved_comments_again_changes_nothing() {
    for source in [
        OWN_LINE,
        CHAINS,
        SAME_LINE,
        SETTLED_BY_PRETTIERS_SECOND_PASS,
        BUNDLE,
    ] {
        let once = rasp("stable.js", source);
        assert_eq!(rasp("stable.js", &once), once);
    }
}

#[test]
fn a_type_comment_before_the_parenthesis_does_not_become_a_cast() {
    assert_eq!(rasp("casts.js", CASTS), CASTS);
}
