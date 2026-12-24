#![cfg(feature = "js")]

use std::process::Command;

fn format(name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", name])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn mako_pages_stay_as_written() {
    let page = "<%inherit file=\"main.html\" />\n<%!\nfrom app import name\nimport json\n%>\n## not in the output\n<ul>\n% for item in items:\n<li>${item  | n}</li>\n% endfor\n</ul>\n";
    assert_eq!(format("a.html", page), page);
    let lines = "<ul>\n% for item in items:\n<li>${item}</li>\n% endfor\n</ul>\n";
    assert_eq!(format("a.html", lines), lines);
}

#[test]
fn ruby_and_javascript_server_tags_stay_as_written() {
    let page = "<ul>\n<% rows.forEach((row) => { // each\n  const gap = \"a   b\"; %>\n<li><%= row.name %></li>\n<% }) %>\n</ul>\n<script>\nshow(JSON.parse('<%- data %>'));\n</script>\n";
    assert_eq!(format("a.html", page), page);
}

#[test]
fn a_code_block_in_markdown_keeps_its_server_tags() {
    let page = "```html\n<ul>\n% for item in items:\n<li>${item}</li>\n% endfor\n</ul>\n```\n";
    assert_eq!(format("a.md", page), page);
}

#[test]
fn a_page_with_templates_for_the_browser_is_formatted() {
    assert_eq!(
        format(
            "a.html",
            "<div   id=a></div>\n<script type=\"text/template\"><%= a %></script>\n"
        ),
        "<div id=\"a\"></div>\n<script type=\"text/template\">\n  <%= a %>\n</script>\n"
    );
}

#[test]
fn pages_of_october_and_winter_cms_stay_as_written() {
    let page = "title = \"Post\"\nurl = \"/blog/:slug\"\n\n[blogPost]\nslug = \"{{ :slug }}\"\n==\n<?php\nfunction onStart()\n{\n    $this['a'] = 1;\n}\n?>\n==\n{% partial \"header\" %}\n<h1>{{ post.title }}</h1>\n";
    let mail =
        "subject = \"Welcome\"\nlayout = \"system\"\n==\nHello {{ name }},\n\n- one\n- two\n";
    for text in [page, mail] {
        assert_eq!(format("page.htm", text), text);
        let block = format!("```html\n{text}```\n");
        assert_eq!(format("a.md", &block), block);
    }
}
