#![cfg(feature = "js")]

use std::process::Command;

const SCRIPT: &str = "<script lang=\"ts\">
  let a;
</script>

";

fn format(head: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.svelte");
    std::fs::write(&path, format!("{SCRIPT}{head}\n  <p>x</p>\n{{/each}}\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "a.svelte"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{head}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(path).unwrap();
    text.strip_prefix(SCRIPT)
        .and_then(|text| text.strip_suffix("\n  <p>x</p>\n{/each}\n"))
        .unwrap_or_else(|| panic!("{text}"))
        .to_owned()
}

#[test]
fn a_type_cast_in_an_each_block_is_not_its_binding() {
    for head in [
        "{#each fn(a as B)}",
        "{#each fn(a as B), i}",
        "{#each [a as B, c]}",
        "{#each [a as B, c], i}",
        "{#each { length: a as B }, i}",
        "{#each { length: a as B } as _, i}",
        "{#each fn(a as unknown as B, c) as item (item.id)}",
    ] {
        assert_eq!(format(head), head);
    }
}

#[test]
fn the_list_of_an_each_block_may_be_a_type_cast() {
    for head in [
        "{#each a.b as (string | (typeof c)[number])[] as d (typeof d === \"e\" ? d : d.e)}",
        "{#each a as unknown as B[] as { id, name }, i (id)}",
        "{#each a as const as item, index}",
        "{#each a as B as item}",
        "{#each a satisfies B[] as item}",
    ] {
        assert_eq!(format(head), head);
    }
}

#[test]
fn text_in_the_list_of_an_each_block_is_not_its_binding() {
    for head in [
        "{#each a.split(\"(\") as b}",
        "{#each a.split(/\\(/) as b}",
        "{#each a.split(\" as b, c\") as b}",
        "{#each a.split('\" as b') as b}",
        "{#each { length: 3 }, i}",
        "{#each a as [b, c], i (b.d)}",
    ] {
        assert_eq!(format(head), head);
    }
}
