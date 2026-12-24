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
fn expressions_between_text_in_a_quoted_attribute_are_formatted() {
    check(
        r#"<Card title="a {x?1:2} b" class="q {y?1:2} {z  }" id=a{x?1:2} />
"#,
        r#"<Card title="a {x ? 1 : 2} b" class="q {y ? 1 : 2} {z}" id="a{x ? 1 : 2}" />
"#,
    );
    check(
        r#"<p style="a:{b[c ]}; d:{e[f ]}" class="{x?"b":'c'}  d"></p>
"#,
        r#"<p style="a:{b[c]}; d:{e[f]}" class="{x ? 'b' : 'c'}  d"></p>
"#,
    );
    check(
        r#"<Card a="{f({a:1})}" b="{f({a:1})} c" d="{x }{y }" />
"#,
        r#"<Card a={f({ a: 1 })} b="{f({ a: 1 })} c" d="{x}{y}" />
"#,
    );
}

#[test]
fn a_long_expression_in_a_quoted_attribute_breaks_from_its_column() {
    check(
        r#"<div class="first-long-class-name {someCondition && otherCondition?'a-long-name-of-class':'another-long-name'} {second} tail"></div>
<a href="/part/{encodeURIComponent(item.identifier)}/{item.children.map(child=>child.name).join("/")}?query={parameters}">x</a>
<ul><li><img alt="text {a.very.long.member.expression.of.names && another.very.long.member.expression.of} end" src="{one}/{two}.png"></li></ul>
"#,
        r#"<div
  class="first-long-class-name {someCondition && otherCondition
    ? 'a-long-name-of-class'
    : 'another-long-name'} {second} tail"
></div>
<a
  href="/part/{encodeURIComponent(item.identifier)}/{item.children
    .map((child) => child.name)
    .join('/')}?query={parameters}"
>
  x
</a>
<ul>
  <li>
    <img
      alt="text {a.very.long.member.expression.of.names &&
        another.very.long.member.expression.of} end"
      src="{one}/{two}.png"
    />
  </li>
</ul>
"#,
    );
}

#[test]
fn text_and_comments_in_a_quoted_attribute_stay_as_written() {
    check(
        r#"<Card title="a  {x?1:2}
     b" {...rest} />
"#,
        r#"<Card
  title="a  {x ? 1 : 2}
     b"
  {...rest}
/>
"#,
    );
    for source in [
        "<Card title=\"{a} {b /* c */} d\" />\n",
        "<Card\n  title=\"{a // c\n  } d\"\n/>\n",
        "<Card title='a \"{b}\"' />\n",
    ] {
        check(source, source);
    }
}

#[test]
fn the_width_of_tabs_and_of_the_text_after_an_expression_counts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::write(
        dir.path().join(".prettierrc"),
        r#"{"useTabs":true,"tabWidth":4}"#,
    )
    .unwrap();
    let expected = r#"<div>
	<div>
		<div
			class="absolute z-50 rounded border border-neutral-300 bg-white {first ===
			'top'
				? 'bottom-full mb-2'
				: 'absolute ' + verticalClass} {positionClass}"
		></div>
		<div
			class="border border-neutral-300 bg-white text-xs shadow-lg dark:border-neutral-700 {size ===
			'lg'
				? 'max-w-xs px-3 py-2 leading-5'
				: 'px-2 py-1 font-medium text-neutral-900 dark'} {mono
				? 'font-mono'
				: ''}"
		></div>
	</div>
</div>
"#;
    assert_eq!(
        rasp(
            dir.path(),
            r#"<div><div><div class="absolute z-50 rounded border border-neutral-300 bg-white {first === 'top' ? 'bottom-full mb-2' : 'absolute ' + verticalClass} {positionClass}"></div>
<div class="border border-neutral-300 bg-white text-xs shadow-lg dark:border-neutral-700 {size === 'lg' ? 'max-w-xs px-3 py-2 leading-5' : 'px-2 py-1 font-medium text-neutral-900 dark'} {mono ? 'font-mono' : ''}"></div></div></div>
"#,
        ),
        expected
    );
    assert_eq!(rasp(dir.path(), expected), expected, "second run");
}
