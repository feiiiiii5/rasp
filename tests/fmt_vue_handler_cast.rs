#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn formatted(text: &str) -> String {
    let project = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.vue"])
        .current_dir(project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{error}"));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    let output = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(output.status.success(), "{text}");
    String::from_utf8(output.stdout).unwrap_or_else(|error| panic!("{error}"))
}

fn page(attribute: &str) -> String {
    format!(
        "<script setup lang=\"ts\">\nconst save = () => {{}};\n</script>\n\n<template>\n  <b {attribute}>x</b>\n</template>\n"
    )
}

#[test]
fn a_cast_that_vue_calls_keeps_its_parentheses() {
    for (attribute, expected) in [
        ("@click=\"(save as any)\"", "@click=\"(save as any)\""),
        ("@click=\"( a.b   as any )\"", "@click=\"(a.b as any)\""),
        (
            "v-on:click=\"(a[0] satisfies F)\"",
            "v-on:click=\"(a[0] satisfies F)\"",
        ),
        ("@click=\"(a?.b as any)\"", "@click=\"(a?.b as any)\""),
        (
            "@click=\"((a! as any) as F)\"",
            "@click=\"(a! as any as F)\"",
        ),
        ("@click=\"(save() as any)\"", "@click=\"save() as any\""),
        ("@click=\"(a?.b() as any)\"", "@click=\"a?.b() as any\""),
        ("@click=\"save as any\"", "@click=\"(save as any)\""),
        ("@click=\"() => (a as any)\"", "@click=\"() => a as any\""),
        ("@click=\"(a as any).b\"", "@click=\"(a as any).b\""),
        (":title=\"(a as any)\"", ":title=\"a as any\""),
        ("v-if=\"(a as any)\"", "v-if=\"a as any\""),
    ] {
        assert_eq!(formatted(&page(attribute)), page(expected));
        assert_eq!(formatted(&page(expected)), page(expected));
    }
}
