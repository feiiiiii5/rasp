#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

const LAST_CHILDREN: [&str; 14] = [
    "<br>",
    "<br >",
    "<br/>",
    "<br />",
    r#"<img src="a">"#,
    "<img\n  src=\"a\"\n>",
    "<input disabled>",
    "<b>y</b>",
    "<b>y</b\n>",
    "<b>y<br></b>",
    "<p>y",
    "<li>y",
    "<!-- c -->",
    "y",
];

const PLACES: [(&str, &str, &str); 20] = [
    (
        "translated",
        "component.html",
        "<div><TAG i18n>x LAST</TAG></div>",
    ),
    (
        "ignored-html",
        "html",
        "<TAG>x <!-- prettier-ignore -->LAST</TAG>",
    ),
    (
        "ignored-vue",
        "vue",
        "<template><TAG>x <!-- prettier-ignore -->LAST</TAG></template>",
    ),
    (
        "ignored-angular",
        "component.html",
        "<TAG>x <!-- prettier-ignore -->LAST</TAG>",
    ),
    (
        "ignored-before-text",
        "html",
        "<TAG>\n<!-- prettier-ignore -->\nLASTword</TAG>",
    ),
    (
        "ignored-parent",
        "html",
        "<!-- prettier-ignore -->\n<TAG  >x  LAST</TAG><i>z</i>",
    ),
    (
        "ignored-attribute",
        "html",
        "<!-- prettier-ignore-attribute -->\n<TAG class=\"b  a\">xLAST</TAG>",
    ),
    (
        "v-pre",
        "vue",
        "<template><TAG v-pre>x LAST</TAG></template>",
    ),
    ("pre", "html", "<div><pre>x <TAG>q</TAG>LAST</pre></div>"),
    (
        "pre-vue",
        "vue",
        "<template><div><pre>x <TAG>q</TAG>LAST</pre></div></template>",
    ),
    (
        "textarea",
        "html",
        "<TAG><textarea>x\n  LAST</textarea></TAG>",
    ),
    (
        "script",
        "html",
        "<TAG>x<script type=\"text/x-other\"><TAG>xLAST</TAG></script></TAG>",
    ),
    (
        "pug",
        "vue",
        "<template lang=\"pug\">\nTAG x\n  | LAST</template>\n<script>let  a;</script>",
    ),
    (
        "custom-block",
        "vue",
        "<docs>\n<TAG>x LAST</TAG></docs>\n<script>let  a;</script>",
    ),
    (
        "server-code",
        "html",
        "<div>{% if a %}<TAG>xLAST</TAG>{% endif %}</div>",
    ),
    ("raw-astro", "astro", "<div><TAG is:raw>x LAST</TAG></div>"),
    (
        "conditional",
        "html",
        "<div><!--[if IE]><TAG>xLAST</TAG><![endif]--></div>",
    ),
    (
        "conditional-open",
        "html",
        "<div><!--[if IE]><TAG>xLAST<![endif]--></div>",
    ),
    ("implied-end-tag", "html", "<div><TAG>xLAST</TAG></div>"),
    (
        "implied-end-tag-vue",
        "vue",
        "<template><div><TAG>xLAST</TAG></div></template>",
    ),
];

fn format(dir: &Path) {
    let status = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "."])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .output()
        .unwrap()
        .status;
    assert!(matches!(status.code(), Some(0 | 2)), "{status}");
}

fn without_whitespace(text: &str) -> String {
    text.split_ascii_whitespace()
        .collect::<String>()
        .replace("/>", ">")
}

#[test]
fn text_kept_as_written_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let mut files = Vec::new();
    for (place, extension, template) in PLACES {
        for tag in ["span", "p"] {
            for (i, last) in LAST_CHILDREN.iter().enumerate() {
                let path = dir.path().join(format!("{place}-{tag}-{i}.{extension}"));
                let source = template.replace("TAG", tag).replace("LAST", last) + "\n";
                std::fs::write(&path, &source).unwrap();
                files.push((path, source));
            }
        }
    }
    format(dir.path());
    let read = |path: &Path| std::fs::read_to_string(path).unwrap();
    let formatted = files.iter().map(|(path, _)| read(path)).collect::<Vec<_>>();
    for (place, _, _) in PLACES {
        let is_formatted = files.iter().zip(&formatted).any(|((path, source), text)| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with(&format!("{place}-span-")) && source != text
        });
        assert!(is_formatted, "{place}");
    }
    for ((path, source), text) in files.iter().zip(&formatted) {
        assert_eq!(
            without_whitespace(text),
            without_whitespace(source),
            "{}\n{source}\n{text}",
            path.display()
        );
    }
    format(dir.path());
    for ((path, _), text) in files.iter().zip(&formatted) {
        assert_eq!(&read(path), text, "second run of {}", path.display());
    }
}

#[test]
fn a_void_tag_at_the_end_of_a_translated_element_stays_whole() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    let path = dir.path().join("a.component.html");
    std::fs::write(
        &path,
        r#"<span i18n>some words<br></span>
<a i18n href="a">go<img src="a"></a>
<label i18n>go<input disabled></label>
<span i18n>some words<br/></span>
"#,
    )
    .unwrap();
    format(dir.path());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        r#"<span i18n>some words<br /></span>
<a i18n href="a">go<img src="a" /></a>
<label i18n>go<input disabled /></label>
<span i18n>some words<br /></span>
"#
    );
}
