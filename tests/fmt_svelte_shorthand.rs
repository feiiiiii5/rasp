#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn rasp(text: &str, config: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(dir.path().join(".prettierrc"), config).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "a.svelte"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

const SOURCE: &str = r#"<img src={src} alt="a" />
<Comp a={a} b="{b}" c={d} e={e.e} {f} />
<input bind:value={value} bind:checked={open} />
<div class:open={open} class:shut={!open} style:color={color}></div>
<p style:width|important={width}></p>
<button on:click={click} use:focus={focus} transition:fade={fade} let:item={item}>x</button>
{#each items as item}
  <li animate:flip={flip} in:fly={fly} out:slide={slide} bind:this={el}>{item}</li>
{/each}
<input bind:value class:open style:color on:click use:focus />
"#;

const SHORT: &str = r#"<img {src} alt="a" />
<Comp {a} {b} c={d} e={e.e} {f} />
<input bind:value bind:checked={open} />
<div class:open class:shut={!open} style:color></div>
<p style:width|important></p>
<button on:click={click} use:focus={focus} transition:fade={fade} let:item>
  x
</button>
{#each items as item}
  <li animate:flip={flip} in:fly={fly} out:slide={slide} bind:this={el}>
    {item}
  </li>
{/each}
<input bind:value class:open style:color on:click use:focus />
"#;

const LONG: &str = r#"<img src={src} alt="a" />
<Comp a={a} b={b} c={d} e={e.e} f={f} />
<input bind:value={value} bind:checked={open} />
<div class:open={open} class:shut={!open} style:color={color}></div>
<p style:width|important={width}></p>
<button on:click={click} use:focus={focus} transition:fade={fade}>x</button>
{#each items as item}
  <li animate:flip={flip} in:fly={fly} out:slide={slide} bind:this={el}>
    {item}
  </li>
{/each}
<input
  bind:value={value}
  class:open={open}
  style:color={color}
  on:click
  use:focus
/>
"#;

#[test]
fn attributes_named_like_their_value_use_the_shorthand() {
    assert_eq!(rasp(SOURCE, "{}"), SHORT);
    assert_eq!(rasp(SHORT, "{}"), SHORT, "second run");
}

#[test]
fn svelte_allow_shorthand_false_writes_the_value() {
    let config = r#"{"svelteAllowShorthand": false}"#;
    let source = SOURCE.replace(" let:item={item}", "");
    assert_eq!(rasp(&source, config), LONG);
    assert_eq!(rasp(LONG, config), LONG, "second run");
}

#[test]
fn svelte_allow_shorthand_false_keeps_spreads() {
    let config = r#"{"svelteAllowShorthand": false}"#;
    let source = "<A {...x} b={c} {...rest()} d={d} {@attach e} />\n";
    assert_eq!(rasp(source, config), source);
}
