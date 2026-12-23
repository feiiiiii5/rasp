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
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read_to_string(&path).unwrap()
}

fn check(semi: bool, source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".prettierrc"),
        format!(r#"{{ "semi": {semi} }}"#),
    )
    .unwrap();
    assert_eq!(rasp(dir.path(), source), expected, "semi {semi}");
    assert_eq!(
        rasp(dir.path(), expected),
        expected,
        "second run, semi {semi}"
    );
}

#[test]
fn a_comment_at_the_end_of_an_expression_stays_inside_the_braces() {
    for semi in [true, false] {
        check(
            semi,
            "<p  class={a /* why */}>{b /* why */}</p>
<p  {...c /* why */}></p>
{#if d /* why */}
  <p  >x</p>
{:else if e /* why */}
  {@const f = g /* why */}
{/if}
{#each h /* why */ as i}{i}{/each}
{#await j /* why */ then k}{k}{/await}
{@html l /* why */}
{@html (m  /* why */)}
",
            "<p class={a /* why */}>{b /* why */}</p>
<p {...c /* why */}></p>
{#if d /* why */}
  <p>x</p>
{:else if e /* why */}
  {@const f = g /* why */}
{/if}
{#each h /* why */ as i}{i}{/each}
{#await j /* why */ then k}{k}{/await}
{@html l /* why */}
{@html (m  /* why */)}
",
        );
    }
}

#[test]
fn a_line_comment_at_the_end_of_an_expression_does_not_swallow_the_brace() {
    for semi in [true, false] {
        check(
            semi,
            "<p  class={a // why
}>{b // why
}</p>
<div>
  <p  {...c // why
  }></p>
  {#if d // why
  }
    <p  >x</p>
  {:else if e // why
  }
    {@const f = g // why
    }
  {/if}
</div>
{#each h // why
  as i}{i}{/each}
{#await j // why
  then k}{k}{/await}
{@html l // why
}
{@html (m  // why
)}
",
            "<p
  class={a // why
  }
>
  {b // why
  }
</p>
<div>
  <p
    {...c // why
    }
  ></p>
  {#if d // why
}
    <p>x</p>
  {:else if e // why
}
    {@const f = g // why
      }
  {/if}
</div>
{#each h // why
 as i}{i}{/each}
{#await j // why
 then k}{k}{/await}
{@html l // why
  }
{@html (m  // why
)}
",
        );
    }
}

#[test]
fn two_slashes_in_a_string_are_no_comment() {
    check(
        true,
        "<a  href={ base+'//a' }>{ base+`//b` }</a>
{#if a}{@const url = 'https://'+base}{/if}
",
        "<a href={base + \"//a\"}>{base + `//b`}</a>
{#if a}{@const url = \"https://\" + base}{/if}
",
    );
}
