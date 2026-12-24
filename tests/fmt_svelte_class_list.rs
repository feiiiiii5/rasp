#![cfg(all(feature = "markup", feature = "js"))]

#[path = "support/svelte.rs"]
mod svelte;

use std::path::PathBuf;
use std::process::Command;

use svelte::{check, check_with_prettier};

const MAY_BE_OBJECT: &str = r#"<script lang="ts">
  let { x, on, n, f, rest } = $props();
</script>

<div class="{x}"></div>
<div class='{x}'></div>
<p class="{x.y}">a</p>
<p class="{f()}">a</p>
<p class="{on && x}">a</p>
<p class="{x || 'b'}">a</p>
<p class="{x ?? 'b'}">a</p>
<p class="{on ? x : 'e'}">a</p>
<p class="{x as string}">a</p>
<p class="{(n, x)}">a</p>
<p class="{x}" {...rest}>a</p>
<p class="{x}" class:on>a</p>
<svelte:element this="p" class="{x}">a</svelte:element>
<p class="{on && 'a'}" {...rest}>a</p>
<p class="{on ? 'a' : undefined}" {...rest}>a</p>
<p class="{on && null}">a</p>
<p class="{void 0}">a</p>
<p class="{null}">a</p>
"#;

const NEVER_OBJECT: &str = r#"<script>
  let { x, on, n } = $props();
</script>

<p class="{'a b'}">a</p>
<p class="{`a ${x}`}">a</p>
<p class="{n + 1}">a</p>
<p class="{!x}">a</p>
<p class="{on ? 'a' : ''}">a</p>
<p class="{n > 1 && 'a'}" {...{}}>a</p>
<p class="{on ? 'a' : n > 1 && `b`}">a</p>
"#;

const NEVER_OBJECT_FORMATTED: &str = r#"<script>
  let { x, on, n } = $props();
</script>

<p class={"a b"}>a</p>
<p class={`a ${x}`}>a</p>
<p class={n + 1}>a</p>
<p class={!x}>a</p>
<p class={on ? "a" : ""}>a</p>
<p class={n > 1 && "a"} {...{}}>a</p>
<p class={on ? "a" : n > 1 && `b`}>a</p>
"#;

const RENDER: &str = r#"
const fs = require("fs");
const path = require("path");
const [root, ...files] = process.argv.slice(1);
const url = (file) => require("url").pathToFileURL(path.join(root, file)).href;
(async () => {
  const { compile } = await import(url("compiler/index.js"));
  const { render } = await import(url("server/index.js"));
  const values = [undefined, null, false, true, 0, 1, "", "s", ["a", { b: true }], { c: true }];
  const pages = [];
  for (const file of files) {
    const { js } = compile(fs.readFileSync(file, "utf8"), { generate: "server", filename: "A.svelte" });
    const code = js.code.replace("'svelte/internal/server'", JSON.stringify(url("internal/server/index.js")));
    fs.writeFileSync(file + ".mjs", code);
    pages.push((await import(require("url").pathToFileURL(file + ".mjs").href)).default);
  }
  const alike = values.every((x) =>
    values.every((on) => {
      const [before, after] = pages.map((page) => render(page, { props: { x, on, n: x } }).body);
      return before === after;
    }),
  );
  process.exit(alike ? 0 : 3);
})();
"#;

fn svelte_sources() -> Option<PathBuf> {
    let plugin = std::env::var_os("RASP_PARITY_PRETTIER_SVELTE").map(PathBuf::from);
    let sources = plugin.and_then(|plugin| {
        plugin
            .ancestors()
            .map(|dir| dir.join("svelte/src"))
            .find(|dir| dir.join("compiler/index.js").is_file())
    });
    assert!(
        sources.is_some() || std::env::var_os("CI").is_none(),
        "RASP_PARITY_PRETTIER_SVELTE must point into a node_modules with svelte in CI"
    );
    sources
}

fn renders_alike(before: &str, after: &str) -> Option<bool> {
    let sources = svelte_sources()?;
    let dir = tempfile::tempdir().unwrap();
    let paths = [("before.svelte", before), ("after.svelte", after)].map(|(name, text)| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    });
    let status = Command::new("node")
        .arg("-e")
        .arg(RENDER)
        .arg(sources)
        .args(paths)
        .status()
        .unwrap();
    assert!(matches!(status.code(), Some(0 | 3)), "{status}");
    Some(status.success())
}

#[test]
fn a_class_that_may_be_an_object_keeps_its_quotes() {
    let formatted = svelte::rasp("", MAY_BE_OBJECT);
    assert_eq!(formatted.matches("class=\"{").count(), 18, "{formatted}");
    assert!(!formatted.contains("class={"), "{formatted}");
    assert_eq!(svelte::rasp("", &formatted), formatted, "second run");
}

#[test]
fn a_class_that_is_never_an_object_loses_its_quotes_like_prettier() {
    check_with_prettier("", NEVER_OBJECT, NEVER_OBJECT_FORMATTED);
    assert_ne!(
        renders_alike(NEVER_OBJECT, NEVER_OBJECT_FORMATTED),
        Some(false)
    );
}

#[test]
fn a_class_of_a_component_is_a_plain_prop() {
    check_with_prettier("", "<Card class=\"{x}\" />\n", "<Card class={x} />\n");
}

#[test]
fn unquoting_an_object_class_changes_what_is_rendered() {
    let quoted = "<script>\n  let { x } = $props();\n</script>\n\n<div class=\"{x}\"></div>\n";
    assert_ne!(
        renders_alike(quoted, &quoted.replace("\"{x}\"", "{x}")),
        Some(true)
    );
    check("", quoted, quoted);
}
