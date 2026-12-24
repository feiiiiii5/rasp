#![cfg(all(feature = "markup", feature = "js"))]

#[path = "support/svelte.rs"]
mod svelte;

use std::process::Command;

use svelte::{check as keeps, check_with_prettier as check, rasp};

#[test]
fn a_script_body_fits_the_width_left_after_its_indent() {
    check(
        "{}",
        "<script>
const value = someFunction(argumentNumberOne, argumentNumberTwo, argumentNumber);
</script>
<svelte:head><script>
const value = someFunction(argumentNumberOne, argumentNumberTwo, argumentNum);
</script></svelte:head>
",
        "<script>
  const value = someFunction(
    argumentNumberOne,
    argumentNumberTwo,
    argumentNumber,
  );
</script>

<svelte:head>
  <script>
    const value = someFunction(
      argumentNumberOne,
      argumentNumberTwo,
      argumentNum,
    );
  </script>
</svelte:head>
",
    );
}

#[test]
fn a_style_body_fits_the_width_left_after_its_indent() {
    check(
        "{}",
        "<style>
.a { grid-template-columns: minmax(100px, 200px) minmax(100px, 200px) minmax(1p, 2p) a; }
</style>
",
        "<style>
  .a {
    grid-template-columns: minmax(100px, 200px) minmax(100px, 200px) minmax(
        1p,
        2p
      ) a;
  }
</style>
",
    );
}

#[test]
fn script_bodies_without_indent_use_the_full_width() {
    check(
        r#"{"svelteIndentScriptAndStyle": false}"#,
        "<script>
const value = someFunction(argumentNumberOne, argumentNumberTwo, argumentNumber);
</script>
",
        "<script>
const value = someFunction(
  argumentNumberOne,
  argumentNumberTwo,
  argumentNumber,
);
</script>
",
    );
}

#[test]
fn generics_stay_as_written() {
    check(
        "{}",
        r#"<script lang="ts" generics="T extends Record<string,unknown>, Key extends keyof T = 'some' | 'other'">
let a = 1
</script>
"#,
        r#"<script
  lang="ts"
  generics="T extends Record<string,unknown>, Key extends keyof T = 'some' | 'other'"
>
  let a = 1;
</script>
"#,
    );
}

#[test]
fn dynamic_elements_stay_on_one_line_when_they_fit() {
    check(
        "{}",
        r#"<svelte:element this={tag} bind:this={el} class={cls} {...rest}>{@render children?.()}</svelte:element>
<svelte:element this="div">x</svelte:element>
<svelte:component this={Icon} size={16} class="icon {name}" {title} aria-hidden="true"/>
<svelte:component this={href ? LinkComponent : ButtonComponent} size={16} class="icon {name}" {title}/>
"#,
        r#"<svelte:element this={tag} bind:this={el} class={cls} {...rest}>
  {@render children?.()}
</svelte:element>
<svelte:element this="div">x</svelte:element>
<svelte:component
  this={Icon}
  size={16}
  class="icon {name}"
  {title}
  aria-hidden="true"
/>
<svelte:component
  this={href ? LinkComponent : ButtonComponent}
  size={16}
  class="icon {name}"
  {title}
/>
"#,
    );
}

#[test]
fn spreads_keep_their_expression_without_parentheses() {
    check(
        "{}",
        r#"<A {...a ? b : c} {...(a || b)} {...$$restProps} {...await load()} />
<A {...hasLongCondition ? { first: "value", second: "other value" } : { third: "one more" }} />
"#,
        r#"<A {...a ? b : c} {...a || b} {...$$restProps} {...await load()} />
<A
  {...hasLongCondition
    ? { first: "value", second: "other value" }
    : { third: "one more" }}
/>
"#,
    );
}

#[test]
fn arrows_and_assignments_in_attributes() {
    check(
        "{}",
        "<button on:click={e => open = !open} on:keydown={(e) => {if (e.key === 'a') close()}} onclick={async()=>{await a}}>x</button>
<A b={c = d} e={({a,b}) => ({a, b})} f={function(){return 1}} />
",
        r#"<button
  on:click={(e) => (open = !open)}
  on:keydown={(e) => {
    if (e.key === "a") close();
  }}
  onclick={async () => {
    await a;
  }}
>
  x
</button>
<A
  b={(c = d)}
  e={({ a, b }) => ({ a, b })}
  f={function () {
    return 1;
  }}
/>
"#,
    );
}

#[test]
fn a_regex_with_a_brace_in_a_condition() {
    check(
        "{}",
        r"{#if (/\{/.test(x))}a{:else if /[}]/.test(y) && (a || b)}b{/if}
",
        r"{#if /\{/.test(x)}a{:else if /[}]/.test(y) && (a || b)}b{/if}
",
    );
}

#[test]
fn divisions_after_postfix_operators() {
    check(
        "{}",
        "<p>{count++ / total}/{b}</p>
<p>{x / 2} and {y / 3}</p>
",
        "<p>{count++ / total}/{b}</p>
<p>{x / 2} and {y / 3}</p>
",
    );
}

#[test]
fn constants_and_render_tags() {
    check(
        "{}",
        "{#each items as item}
{@const {a,b,...rest}=item}
{@const total = item.numberOfThings * item.priceOfThings + item.shippingCosts - item.discount}
{@const f=(a)=>{return a}}
{@render row(item,{a:1})}
{@render (compact ? small : large)(item.withSomeVeryLongName, item.anotherVeryLongName, index)}
{@html marked(item.text,{gfm:true})}
{@debug a,  b}
{/each}
",
        "{#each items as item}
  {@const { a, b, ...rest } = item}
  {@const total =
    item.numberOfThings * item.priceOfThings +
    item.shippingCosts -
    item.discount}
  {@const f = (a) => {
    return a;
  }}
  {@render row(item, { a: 1 })}
  {@render (compact ? small : large)(
    item.withSomeVeryLongName,
    item.anotherVeryLongName,
    index,
  )}
  {@html marked(item.text, { gfm: true })}
  {@debug a, b}
{/each}
",
    );
}

#[test]
fn attachments() {
    check(
        "{}",
        "<div {@attach tooltip} {@attach enabled && tooltip({ placement: 'bottom', content: someText, delay: 100 })}>x</div>
<A {@attach (node)=>{node.focus()}}/>
",
        r#"<div
  {@attach tooltip}
  {@attach enabled &&
    tooltip({ placement: "bottom", content: someText, delay: 100 })}
>
  x
</div>
<A
  {@attach (node) => {
    node.focus();
  }}
/>
"#,
    );
}

#[test]
fn block_headers_stay_on_one_line() {
    check(
        "{}",
        "{#if someCondition.isTrueForThisElement && anotherCondition.isTrueForTheOtherElement && third}
a
{:else if (a, b)}
b
{/if}
{#each Object.entries(someObjectWithALongName).filter(([key, value]) => value !== undefined && key) as [ key,value ], i (key + i)}
{key}
{:else}
none
{/each}
{#key a+b}<p>x</p>{/key}
",
        "{#if someCondition.isTrueForThisElement && anotherCondition.isTrueForTheOtherElement && third}
  a
{:else if (a, b)}
  b
{/if}
{#each Object.entries(someObjectWithALongName).filter(([key, value]) => value !== undefined && key) as [key, value], i (key + i)}
  {key}
{:else}
  none
{/each}
{#key a + b}<p>x</p>{/key}
",
    );
}

#[test]
fn each_patterns() {
    check(
        "{}",
        r#"{#each a as {b,c:d,...e}, i (b.id)}{b}{/each}
{#each a as [b,,c]}{b}{/each}
{#each a as {b=1,c="x"}}{b}{/each}
{#each {length:3}, i}{i}{/each}
{#each a as b(b)}{b}{/each}
"#,
        r#"{#each a as { b, c: d, ...e }, i (b.id)}{b}{/each}
{#each a as [b, , c]}{b}{/each}
{#each a as { b = 1, c = "x" }}{b}{/each}
{#each { length: 3 }, i}{i}{/each}
{#each a as b (b)}{b}{/each}
"#,
    );
}

#[test]
fn await_blocks() {
    check(
        "{}",
        "{#await p}wait{:then v}{v}{:catch e}{e}{/await}
{#await p}{:then {a,b}}{a}{/await}
{#await p then v}{v}{/await}
{#await p catch e}{e}{/await}
{#await p}
<p>wait</p>
{:then}
<p>done</p>
{/await}
",
        "{#await p}wait{:then v}{v}{:catch e}{e}{/await}
{#await p then { a, b }}{a}{/await}
{#await p then v}{v}{/await}
{#await p catch e}{e}{/await}
{#await p}
  <p>wait</p>
{:then}
  <p>done</p>
{/await}
",
    );
}

#[test]
fn snippets() {
    check(
        "{}",
        r#"<script lang="ts">
let a = 1;
</script>
{#snippet row(item:Item,index:number=0)}<p>{item}</p>{/snippet}
{#snippet cell({value,label,disabled}:{value:string;label:string;disabled:boolean}, index:number)}
{value}
{/snippet}
{#snippet empty()}{/snippet}
"#,
        r#"<script lang="ts">
  let a = 1;
</script>

{#snippet row(item: Item, index: number = 0)}<p>{item}</p>{/snippet}
{#snippet cell(
  {
    value,
    label,
    disabled,
  }: { value: string; label: string; disabled: boolean },
  index: number,
)}
  {value}
{/snippet}
{#snippet empty()}{/snippet}
"#,
    );
}

#[test]
fn function_bindings() {
    check(
        "{}",
        "<input bind:value={()=>value,(v)=>value=v.toLowerCase()} />
<input bind:value={() => someObject.someProperty.value, (v) => (someObject.someProperty.value = v.trim())} />
<input bind:value={value} bind:checked={state.checked} bind:this={el} />
",
        "<input bind:value={() => value, (v) => (value = v.toLowerCase())} />
<input
  bind:value={
    () => someObject.someProperty.value,
    (v) => (someObject.someProperty.value = v.trim())
  }
/>
<input bind:value bind:checked={state.checked} bind:this={el} />
",
    );
}

#[test]
fn shorthands() {
    check(
        "{}",
        r#"<A a={a} b="{b}" c="{c} d" {d} class:e={e} style:color={color} let:item={item} use:action={action} on:click={click} />
"#,
        r#"<A
  {a}
  {b}
  c="{c} d"
  {d}
  class:e
  style:color
  let:item
  use:action={action}
  on:click={click}
/>
"#,
    );
}

#[test]
fn class_values() {
    check(
        "{}",
        r#"<div class="  a   b
    c  {d ? 'e' : "f"}   g ">x</div>
<A class="  a   b " title="  a   b "/>
"#,
        r#"<div
  class="  a b
    c {d ? 'e' : 'f'}   g"
>
  x
</div>
<A class="  a   b " title="  a   b " />
"#,
    );
}

#[test]
fn style_directives() {
    check(
        "{}",
        r#"<div style:color="red" style:--size="{size}px" style:transform="translate({x}px,   {y}px)" style="color: {c};  margin:0">x</div>
"#,
        r#"<div
  style:color="red"
  style:--size="{size}px"
  style:transform="translate({x}px, {y}px)"
  style="color: {c};  margin:0"
>
  x
</div>
"#,
    );
}

#[test]
fn preformatted_elements() {
    check(
        "{}",
        r#"<pre class="some-long-class-name another-long-class-name" data-value="value">
  text
    {a}
</pre>
<textarea class="some-long-class-name another-long-class-name" bind:value={text} rows="4"></textarea>
<textarea> a
  b</textarea>
"#,
        r#"<pre class="some-long-class-name another-long-class-name" data-value="value">
  text
    {a}
</pre>
<textarea
  class="some-long-class-name another-long-class-name"
  bind:value={text}
  rows="4"></textarea>
<textarea> a
  b</textarea
>
"#,
    );
}

#[test]
fn text_around_blocks_and_inline_elements() {
    check(
        "{}",
        r#"<div>some text <b>bold</b>, more text<div>block</div><span>a</span> <span>b</span>
<p>a paragraph with quite some text in it that must wrap somewhere <a href="/a/link">with a link</a>.</p></div>
"#,
        r#"<div>
  some text <b>bold</b>, more text
  <div>block</div>
  <span>a</span> <span>b</span>
  <p>
    a paragraph with quite some text in it that must wrap somewhere <a
      href="/a/link"
    >
      with a link
    </a>.
  </p>
</div>
"#,
    );
}

#[test]
fn comments_move_with_their_script() {
    check(
        "{}",
        "<p>x</p>
<!-- about the style -->
<style>
a { color:red }
</style>

<!-- about the script -->

<script>
let a
</script>
",
        "<!-- about the script -->

<script>
  let a;
</script>

<p>x</p>

<!-- about the style -->
<style>
  a {
    color: red;
  }
</style>
",
    );
}

#[test]
fn ignored_nodes_stay_as_written() {
    check(
        "{}",
        r#"<div>
<!-- prettier-ignore -->
<p   a = "b">x   y</p>
<p   a = "b">x   y</p>
</div>
<!-- prettier-ignore-start -->
<p   a = "b">x   y</p>
<b   >x</b>
<!-- prettier-ignore-end -->
<p   a = "b">x   y</p>
"#,
        r#"<div>
  <!-- prettier-ignore -->
  <p   a = "b">x   y</p>
  <p a="b">x y</p>
</div>
<!-- prettier-ignore-start -->
<p   a = "b">x   y</p>
<b   >x</b>
<!-- prettier-ignore-end -->
<p a="b">x y</p>
"#,
    );
}

#[test]
fn an_ignored_script_stays_as_written() {
    check(
        "{}",
        "<!-- prettier-ignore -->
<script>
  let   a  =  1
</script>
<p>x</p>
",
        "<!-- prettier-ignore -->
<script>
  let   a  =  1
</script>

<p>x</p>
",
    );
}

#[test]
fn languages_it_does_not_format_stay_as_written() {
    check(
        "{}",
        r#"<script lang="coffee">
square = (x) ->
  x * x
</script>
<p>x</p>
<style lang="stylus">
.a
  color red
</style>
"#,
        r#"<script lang="coffee">
square = (x) ->
  x * x
</script>

<p>x</p>

<style lang="stylus">
.a
  color red
</style>
"#,
    );
}

#[test]
fn options_come_first() {
    check(
        "{}",
        r#"<script>
let a
</script>
<svelte:options   customElement="my-element" runes={true} />
<p>x</p>
"#,
        r#"<svelte:options customElement="my-element" runes={true} />

<script>
  let a;
</script>

<p>x</p>
"#,
    );
}

#[test]
fn one_attribute_per_line() {
    check(
        r#"{"singleAttributePerLine": true}"#,
        r#"<div a="b" c={d}>x</div>
<div a="b">x</div>
<svelte:element this={a} b="c">x</svelte:element>
"#,
        r#"<div
  a="b"
  c={d}
>
  x
</div>
<div a="b">x</div>
<svelte:element
  this={a}
  b="c"
>
  x
</svelte:element>
"#,
    );
}

#[test]
fn strict_whitespace() {
    check(
        r#"{"htmlWhitespaceSensitivity": "strict"}"#,
        r#"<div>some text that is long enough to break the line somewhere near the end</div>
<div> <p>a</p><p>b</p> </div>
<button class="some-long-class-name another-long-class-name" on:click={click}>text</button>
"#,
        r#"<div>some text that is long enough to break the line somewhere near the end</div
>
<div> <p>a</p><p>b</p> </div>
<button class="some-long-class-name another-long-class-name" on:click={click}
  >text</button
>
"#,
    );
}

#[test]
fn ignored_whitespace() {
    check(
        r#"{"htmlWhitespaceSensitivity": "ignore"}"#,
        "<span>some text that is long enough to break the line somewhere near the end</span>
<div><b>a</b><b>b</b></div>
",
        "<span>
  some text that is long enough to break the line somewhere near the end
</span>
<div>
  <b>a</b>
  <b>b</b>
</div>
",
    );
}

#[test]
fn the_bracket_on_the_same_line() {
    check(
        r#"{"bracketSameLine": true}"#,
        r#"<div class="some-long-class-name another-long-class-name" on:click={click} data-a="b">text</div>
<input class="some-long-class-name another-long-class-name" on:click={click} data-a="b">
<span class="some-long-class-name another-long-class-name" on:click={click} data-a="b"></span>
"#,
        r#"<div
  class="some-long-class-name another-long-class-name"
  on:click={click}
  data-a="b">
  text
</div>
<input
  class="some-long-class-name another-long-class-name"
  on:click={click}
  data-a="b" />
<span
  class="some-long-class-name another-long-class-name"
  on:click={click}
  data-a="b"></span>
"#,
    );
}

#[test]
fn implied_end_tags() {
    check(
        "{}",
        "<ul><li>a<li>b</ul><p>x<div>y</div>
",
        "<ul>
  <li>a</li>
  <li>b</li>
</ul>
<p>x</p>
<div>y</div>
",
    );
}

#[test]
fn a_comment_before_an_expression() {
    check(
        "{}",
        "{/* a */ b}
<A b={/* c */ d} />
{#if /* a */ b}x{/if}
",
        "{/* a */ b}
<A b={/* c */ d} />
{#if /* a */ b}x{/if}
",
    );
}

#[test]
fn scripts_and_styles_inside_an_element_can_be_ignored() {
    check(
        "{}",
        "<div>
<!-- prettier-ignore -->
<script>let   a</script></div>
",
        "<div>
  <!-- prettier-ignore -->
  <script>
let   a
  </script>
</div>
",
    );
    keeps(
        "{}",
        "<svelte:head>
<!-- prettier-ignore -->
<style>
a{ b:c}
</style>
<p   >b</p>
</svelte:head>
",
        "<svelte:head>
  <!-- prettier-ignore -->
  <style>
a{ b:c}
  </style>
  <p>b</p>
</svelte:head>
",
    );
}

#[test]
fn the_sections_follow_the_sort_order() {
    let source = "<script>
let a
</script>
<p>{a}</p>
<style>
p{ color:red}
</style>
<svelte:options runes />
";
    let options = "<svelte:options runes />\n";
    let scripts = "<script>\n  let a;\n</script>\n";
    let markup = "<p>{a}</p>\n";
    let styles = "<style>\n  p {\n    color: red;\n  }\n</style>\n";
    for (order, sections) in [
        (
            "markup-scripts-styles-options",
            [markup, scripts, styles, options],
        ),
        (
            "styles-options-markup-scripts",
            [styles, options, markup, scripts],
        ),
    ] {
        let config = format!("{{\"svelteSortOrder\": \"{order}\"}}");
        check(&config, source, &sections.join("\n"));
    }
    let as_written = [scripts, markup, styles, options].concat();
    check(r#"{"svelteSortOrder": "none"}"#, source, &as_written);
}

#[test]
fn a_shorthand_is_written_out_when_it_is_not_allowed() {
    check(
        r#"{"svelteAllowShorthand": false}"#,
        "<A {a} bind:b class:c c={c} style:d let:e />\n",
        "<A a={a} bind:b={b} class:c={c} c={c} style:d={d} let:e />\n",
    );
}

#[test]
fn a_comment_after_an_expression_is_kept() {
    keeps(
        "{}",
        "{#if a /* c */}x{/if}
{#each a /* c */ as b}x{/each}
{#await p /* c */ then b}x{/await}
{#key a /* c */}x{/key}
{@html a /* c */}
{a / 2 /* c */}
{@const x = 1 /* c */}
{@render f(a) /* c */}
<A {...a /* c */} b={c /* d */} bind:e={f /* g */} />
",
        "{#if a /* c */}x{/if}
{#each a /* c */ as b}x{/each}
{#await p /* c */ then b}x{/await}
{#key a /* c */}x{/key}
{@html a /* c */}
{a / 2 /* c */}
{@const x = 1 /* c */}
{@render f(a) /* c */}
<A {...a /* c */} b={c /* d */} bind:e={f /* g */} />
",
    );
}

#[test]
fn a_line_comment_after_an_expression_keeps_its_line() {
    keeps(
        "{}",
        "{a // c
}
{#if a // c
}x{/if}
{#if a // c
 && b}x{/if}
<A x={a // c
} />
",
        "{a // c
}
{#if a // c
}x{/if}
{#if a && b // c
}x{/if}
<A
  x={a // c
  }
/>
",
    );
}

#[test]
fn generics_with_double_quotes_keep_single_quotes() {
    keeps(
        "{}",
        r#"<script lang="ts" generics='T extends "a" | "b"'>
  let a;
</script>
"#,
        r#"<script lang="ts" generics='T extends "a" | "b"'>
  let a;
</script>
"#,
    );
}

#[test]
fn a_dynamic_element_named_by_text_and_values_keeps_all_of_them() {
    keeps(
        "{}",
        r#"<svelte:element this="{a}{b}">x</svelte:element>
"#,
        r#"<svelte:element this="{a}{b}">x</svelte:element>
"#,
    );
}

#[test]
fn defaults_in_renamed_each_patterns_keep_the_key() {
    keeps(
        "{}",
        "{#each a as {b:c=1}}{c}{/each}
",
        "{#each a as { b: c = 1 }}{c}{/each}
",
    );
}

#[test]
fn an_ignored_text_before_a_moved_script_is_kept_once() {
    keeps(
        "{}",
        "<!-- prettier-ignore -->
text   x
<!-- c -->
<script>
let a
</script>

more text
",
        "<!-- c -->
<script>
  let a;
</script>

<!-- prettier-ignore -->
text   x

more text
",
    );
}

#[test]
fn a_line_comment_in_a_tag_stays_in_the_tag() {
    keeps(
        r#"{"bracketSameLine": true}"#,
        "<p a // c
>x</p>
<pre a // c
>x</pre>
<br a // c
>
",
        "<p
  a // c
>
  x
</p>
<pre
  a // c
>x</pre>
<br
  a // c
/>
",
    );
}

#[test]
fn comments_in_svelte_options_are_kept() {
    keeps(
        "{}",
        "<svelte:options // c
 runes />
",
        "<svelte:options // c
 runes />
",
    );
}

#[test]
fn code_that_does_not_parse_stays_and_its_page_is_named() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let pages = [
        (
            "style.svelte",
            "<p   >x</p>\n\n<style lang=\"scss\">\n.a { .b { color: }}} }\n</style>\n",
            "<p>x</p>\n\n<style lang=\"scss\">\n.a { .b { color: }}} }\n</style>\n",
        ),
        (
            "script.svelte",
            "<script>\nlet a = = 1;\n</script>\n\n<p   >x</p>\n",
            "<script>\nlet a = = 1;\n</script>\n\n<p>x</p>\n",
        ),
        ("expression.svelte", "<p   >{a  b}</p>\n", "<p>{a  b}</p>\n"),
        (
            "shorthand.svelte",
            "<div {a +}></div>\n",
            "<div {a +}></div>\n",
        ),
        (
            "pattern.svelte",
            "{#each a as { b: }}x{/each}\n",
            "{#each a as { b: }}x{/each}\n",
        ),
        (
            "index.svelte",
            "{#each a as b, i+}x{/each}\n",
            "{#each a as b, i+}x{/each}\n",
        ),
        ("debug.svelte", "{@debug a+}\n", "{@debug a+}\n"),
        ("digit.svelte", "<input {1a}   />\n", "<input {1a} />\n"),
        (
            "word.svelte",
            "{#each a as class}x{/each}\n",
            "{#each a as class}x{/each}\n",
        ),
    ];
    for (name, source, _) in pages {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    std::fs::write(dir.path().join("fine.svelte"), "<p>{a}</p>\n").unwrap();
    for run in ["first", "second"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let notes = String::from_utf8(output.stderr).unwrap();
        for (name, _, expected) in pages {
            let page = std::fs::read_to_string(dir.path().join(name)).unwrap();
            assert_eq!(page, expected, "{run}");
            assert!(
                notes.contains(&format!("{name} holds code that does not parse")),
                "{run}: {notes}"
            );
        }
        assert!(!notes.contains("fine.svelte"), "{run}: {notes}");
    }
}

#[test]
fn a_long_chain_of_branches_does_not_overflow_the_stack() {
    let chain = "{:else if b}y".repeat(300_000);
    let page = format!("{{#if a}}x{chain}{{/if}}\n");
    keeps("{}", &page, &page);
}

#[test]
fn patterns_with_any_key_or_default_are_formatted() {
    check(
        "{}",
        "{#each a as {'a-b':c,['x']:d}}{c}{/each}
{#each a as {a=1.5e-3}}{a}{/each}
",
        "{#each a as { 'a-b': c, ['x']: d }}{c}{/each}
{#each a as { a = 1.5e-3 }}{a}{/each}
",
    );
    keeps(
        "{}",
        "{#each a as {b=f( 1 )}}{b}{/each}
",
        "{#each a as { b = f(1) }}{b}{/each}
",
    );
}

#[test]
fn options_with_content_or_twice_are_refused() {
    for page in [
        "<svelte:options runes={true}>text</svelte:options>\n",
        "<svelte:options runes>{#if a}b{/if}</svelte:options>\n",
        "<svelte:options><!-- keep --></svelte:options>\n",
        "<svelte:options runes></svelte:options>\n<svelte:options a></svelte:options>\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svelte");
        std::fs::write(&path, page).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
            .args(["fmt", "--no-cache"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{page}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), page);
    }
}

#[test]
fn a_byte_order_mark_stays() {
    check("{}", "\u{feff}<p   >x</p>\n", "\u{feff}<p>x</p>\n");
}

#[test]
fn many_comments_or_tags_in_strings_do_not_slow_a_page_down() {
    let comments = "<!--c-->\n".repeat(100_000);
    let tags = "<script ".repeat(100_000);
    let page = format!("{comments}<script>\n  let a =\n    \"{tags}\";\n</script>\n");
    let start = std::time::Instant::now();
    keeps("{}", &page, &page);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_name_that_is_no_identifier_keeps_its_value() {
    check(
        "{}",
        "<input data-value={data-value}  />
<p style:--x={--x}  />
<b class:foo-bar={foo-bar}  />
<Foo this={this}  />
",
        "<input data-value={data - value} />
<p style:--x={--x} />
<b class:foo-bar={foo - bar} />
<Foo this={this} />
",
    );
}

#[test]
fn comments_in_a_pattern_stay_in_the_pattern() {
    keeps(
        "{}",
        "{#each items as {
  id, // the key
  name // the label
} (id)}
  <li>{name}</li>
{/each}
{@debug a /* , */, b}
",
        "{#each items as {
  id, // the key
  name // the label
} (id)}
  <li>{name}</li>
{/each}
{@debug a /* , */, b}
",
    );
}

#[test]
fn commas_inside_types_do_not_start_an_index() {
    let page = "<script lang=\"ts\">
  let x;
</script>

{#each x as entry: Record<string, unknown>}{entry}{/each}
{#each x as entry: Record<string, unknown>, i (entry)}{i}{/each}
{#each x as Array<Map<string, number>> as m}{m}{/each}
{#each x as Array<Map<string, number>> as m, i (m)}{m}{/each}
";
    check("{}", page, page);
}

#[test]
fn an_ignore_comment_reaches_only_the_script_right_after_it() {
    check(
        "{}",
        "<div>
<!-- prettier-ignore -->
<!-- prettier-ignore -->
<style>a{ b:c}</style></div>
<div><b><!-- prettier-ignore --></b><script>let   a</script></div>
",
        "<div>
  <!-- prettier-ignore -->
  <!-- prettier-ignore -->
  <style>
a{ b:c}
  </style>
</div>
<div>
  <b><!-- prettier-ignore --></b><script>
    let a;
  </script>
</div>
",
    );
}

#[test]
fn an_ignored_text_at_the_end_of_its_parent_stays_as_written() {
    for source in [
        "{#if a}\n  <!-- prettier-ignore -->\n  some   text\n{/if}\n",
        "{#each a as b}\n  <p>a</p>\n  <!-- prettier-ignore -->\n  some   text\n    more\n{/each}\n",
        "<div>\n  <!-- prettier-ignore -->\n  some   text\n</div>\n",
    ] {
        keeps("{}", source, source);
    }
    keeps(
        "{}",
        "<h1   >x</h1>\n{#if a}\n  <!-- prettier-ignore -->\n  some   text\n{/if}\n",
        "<h1>x</h1>\n{#if a}\n  <!-- prettier-ignore -->\n  some   text\n{/if}\n",
    );
}

#[test]
fn code_as_written_that_ends_in_a_line_comment_keeps_its_line_break() {
    for source in [
        "{@debug a // c\n}\n",
        "<h1>x</h1>{a b // c\n}\n",
        "<p title={a b // c\n}>x</p>\n",
        "{#if a b // c\n}x{/if}\n",
        "{@const a b // c\n}\n",
        "{a b 'http://x'}\n",
    ] {
        let once = rasp("{}", source);
        assert_eq!(rasp("{}", &once), once, "{source}");
        assert_eq!(
            once.split_whitespace().collect::<String>(),
            source.split_whitespace().collect::<String>()
        );
    }
}
