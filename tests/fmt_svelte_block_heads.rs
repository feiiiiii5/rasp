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
fn block_heads_stay_on_one_line() {
    check(
        r#"{#if first.some.nested.property === second.some.nested.property && first.other === second.other}
  <p>{text}</p>
{:else if first.some.nested.property===second.some.nested.property || first.others === second.other}
  <p>a</p>
{/if}
{#each items.filter((item) => item.visible && item.enabled && item.name.includes(label)) as { id, name: { first, last = 'x' } }, index (id)}
  <p>{index}{first}{last}</p>
{/each}
{#each source.getEntries({ columns: 4, format: "short", first: 1, second: 2, third: 3, fourth: 4 }) as entry, id (id)}
  <p>{entry}</p>
{/each}
{#each [1,2] as [a,b,...rest] (a+b)}<p>{a}</p>{/each}
{#key first.some.nested.property.name + second.some.nested.property.name + third.nested.property}
  <p>a</p>
{/key}
{#await loadTheValues(first.some.nested.property.name, second.some.nested.property.name) then { data: [one], two }}
  <p>{one}</p>
{/await}
{#await one}
  <p>a</p>
{:then { data: [first], second }}
  <p>b</p>
{:catch { message }}
  <p>c</p>
{/await}
"#,
        r#"{#if first.some.nested.property === second.some.nested.property && first.other === second.other}
  <p>{text}</p>
{:else if first.some.nested.property === second.some.nested.property || first.others === second.other}
  <p>a</p>
{/if}
{#each items.filter((item) => item.visible && item.enabled && item.name.includes(label)) as { id, name: { first, last = 'x' } }, index (id)}
  <p>{index}{first}{last}</p>
{/each}
{#each source.getEntries( { columns: 4, format: "short", first: 1, second: 2, third: 3, fourth: 4 } ) as entry, id (id)}
  <p>{entry}</p>
{/each}
{#each [1, 2] as [a, b, ...rest] (a + b)}<p>{a}</p>{/each}
{#key first.some.nested.property.name + second.some.nested.property.name + third.nested.property}
  <p>a</p>
{/key}
{#await loadTheValues(first.some.nested.property.name, second.some.nested.property.name) then { data: [one], two }}
  <p>{one}</p>
{/await}
{#await one}
  <p>a</p>
{:then { data: [first], second }}
  <p>b</p>
{:catch { message }}
  <p>c</p>
{/await}
"#,
    );
}

#[test]
fn a_comment_in_a_block_head_stays_a_comment() {
    let source = "{#if a // one\n&& b}\n  <p>x</p>\n{/if}\n";
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let formatted = rasp(dir.path(), source);
    assert!(formatted.contains("// one\n"), "{formatted}");
    assert_eq!(rasp(dir.path(), &formatted), formatted, "second run");
}

#[test]
fn a_deeply_nested_head_takes_no_more_time_for_each_level() {
    for (open, close) in [
        ("f({ a: ", " })"),
        ("f(x, () => ", ")"),
        ("f([() => ", "])"),
    ] {
        let head = format!("{}c{}", open.repeat(40), close.repeat(40));
        let dir = tempfile::tempdir().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(
            rasp(dir.path(), &format!("{{#if {head}}}x{{/if}}\n"))
                .matches("f(")
                .count(),
            40
        );
        assert!(start.elapsed().as_secs() < 20, "{open}");
    }
}
