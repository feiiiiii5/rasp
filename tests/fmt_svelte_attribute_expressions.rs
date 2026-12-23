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
fn attribute_expressions_break_where_they_print() {
    check(
        r#"<script lang="ts">
  let a = $state(1);
</script>

<Panel onclick={() => { open = !open; }} style={{ color: "red", background: "blue", border: "none", margin: 0 }} />
<Panel {...({ a: 1, b: rest } satisfies Record<string, unknown>)} {...rest} {...{ a, b }} />
<Panel on:click={open = !open} on:a={()=>(open=!open)} />
<Panel bind:value={() => first.value.nested.property, (next) => (first.value.nested.property = next)} />
<Panel bind:value={()=>a, (b)=>c=b} />
<Panel bind:this={refs[i]} style:color={a?b:c} use:action={{a:1}} />
<div class:active={first.some.nested.property === second.some.nested.property && first.others === second.other}></div>
<div data-x={a, b} x={`a
  b ${c+d}`} y={{
    a: 1 }} z={[1,2,
    3]} ></div>
<div><div><Foo options={{ first: first.value.nested.property, second: [first.value.nested, second.value.nested] }} /></div></div>
<Foo a={x as Foo} b={y!} c={fn<Foo>(a)} d={/* c */ v} e={async () => await x} f="{x}" g={'"'} h={"a\"b"} />
<Foo a={{...x}} b={({a:1}).b} c={function () { return 1 }} d={class {}} e={(a, b)} />
"#,
        r#"<script lang="ts">
  let a = $state(1);
</script>

<Panel
  onclick={() => {
    open = !open;
  }}
  style={{ color: "red", background: "blue", border: "none", margin: 0 }}
/>
<Panel
  {...{ a: 1, b: rest } satisfies Record<string, unknown>}
  {...rest}
  {...{ a, b }}
/>
<Panel on:click={(open = !open)} on:a={() => (open = !open)} />
<Panel
  bind:value={
    () => first.value.nested.property,
    (next) => (first.value.nested.property = next)
  }
/>
<Panel bind:value={() => a, (b) => (c = b)} />
<Panel bind:this={refs[i]} style:color={a ? b : c} use:action={{ a: 1 }} />
<div
  class:active={first.some.nested.property === second.some.nested.property &&
    first.others === second.other}
></div>
<div
  data-x={(a, b)}
  x={`a
  b ${c + d}`}
  y={{
    a: 1,
  }}
  z={[1, 2, 3]}
></div>
<div>
  <div>
    <Foo
      options={{
        first: first.value.nested.property,
        second: [first.value.nested, second.value.nested],
      }}
    />
  </div>
</div>
<Foo
  a={x as Foo}
  b={y!}
  c={fn<Foo>(a)}
  d={/* c */ v}
  e={async () => await x}
  f={x}
  g={'"'}
  h={'a"b'}
/>
<Foo
  a={{ ...x }}
  b={{ a: 1 }.b}
  c={function () {
    return 1;
  }}
  d={class {}}
  e={(a, b)}
/>
"#,
    );
}
