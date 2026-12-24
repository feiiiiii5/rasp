#![cfg(all(feature = "markup", feature = "js"))]

use std::path::Path;
use std::process::Command;

fn rasp(dir: &Path, text: &str) -> String {
    let path = dir.join("a.svelte");
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn check(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    assert_eq!(rasp(dir.path(), source), expected);
    assert_eq!(rasp(dir.path(), expected), expected, "second run");
}

#[test]
fn await_blocks_drop_their_empty_parts() {
    check(
        "{#await promise}{:then value}{value}{/await}
{#await promise} loading {:then { data: [first] }} <b>{first}</b> {:catch e} {e.message} {/await}
{#await promise}
  <p>loading</p>
{:then value}
{/await}
{#await promise catch error}{error}{/await}
{#await promise}{:catch}{/await}
{#await promise}<!-- a -->{:then}b{/await}
{#await promise}{/await}
",
        "{#await promise then value}{value}{/await}
{#await promise}
  loading
{:then { data: [first] }}
  <b>{first}</b>
{:catch e}
  {e.message}
{/await}
{#await promise}
  <p>loading</p>
{/await}
{#await promise catch error}{error}{/await}
{#await promise catch}{/await}
{#await promise}<!-- a -->{:then}b{/await}
{#await promise}{/await}
",
    );
}

#[test]
fn a_debug_tag_prints_its_names() {
    check(
        "{@debug}
{@debug a,b}
",
        "{@debug}
{@debug a, b}
",
    );
}

#[test]
fn a_comment_in_a_debug_tag_stays_as_written() {
    for source in ["{@debug a,b /* c */}\n", "{@debug a,b // c\n}\n"] {
        check(source, source);
    }
}
