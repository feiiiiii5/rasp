#![cfg(feature = "js")]

use std::process::Command;

const NOTE: &str = "holds template code that a new layout could break";

fn fmt(name: &str, text: &str) -> String {
    fmt_with_notes(name, text).0
}

fn fmt_with_notes(name: &str, text: &str) -> (String, String) {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join(name);
    std::fs::write(&path, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache", name])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        std::fs::read_to_string(path).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn pages_with_freemarker_or_velocity_code_stay_as_written() {
    for page in [
        "<div>\n#set($a = 1) ## first\n#set($b = 2)\n#if($a == 1)\n<p>$b</p>\n#end\n</div>\n",
        "<ul>\n#foreach( $item in $items )\n<li>$item</li>\n#{end}\n</ul>\n",
        "<div>\n#parse(\"head.vm\")\n<p>a</p>\n</div>\n",
        "<#assign text = \"two  spaces\">\n<p>${text}</p>\n",
        "<@main.scaffold title=\"two  spaces\">\n<p>x</p>\n</@main.scaffold>\n",
        "<ul>\n<#list items as item>\n<li>${item}</li>\n</#list>\n</ul>\n",
        "<p>a</p>\n<#-- note\n  kept -->\n<p>b</p>\n",
        "[#if user?? && user.name == \"two  spaces\"]\n<p>${user.name}</p>\n[/#if]\n",
    ] {
        let (kept, notes) = fmt_with_notes("page.html", page);
        assert_eq!(kept, page);
        assert_eq!(notes.matches(NOTE).count(), 1, "{page}{notes}");
        assert!(notes.contains("page.html"), "{notes}");
        let block = format!("# Title\n\n```html\n{page}```\n");
        assert_eq!(fmt("page.md", &block), block);
    }
}

#[test]
fn pages_that_only_look_like_templates_are_laid_out() {
    for (page, expected) in [
        (
            "<p>See #setup or issue #if12 [#12]   ##   $cost</p>\n",
            "<p>See #setup or issue #if12 [#12] ## $cost</p>\n",
        ),
        (
            "<a href=\"#end\">   Go to #end</a>\n",
            "<a href=\"#end\"> Go to #end</a>\n",
        ),
        (
            "<style>\n#if { color: red }\n</style>\n",
            "<style>\n  #if {\n    color: red;\n  }\n</style>\n",
        ),
    ] {
        assert_eq!(fmt("page.html", page), expected);
    }
}

#[test]
fn ordinary_pages_with_a_hash_before_a_parenthesis_are_laid_out() {
    for (page, expected) in [
        (
            "<div>\n{{#if (eq a b)}}\n<p>x</p>\n{{/if}}\n</div>\n",
            "<div>\n  {{#if (eq a b)}}\n  <p>x</p>\n  {{/if}}\n</div>\n",
        ),
        (
            "<script>\nclass A {\n#set(a) { this.#set(1) }\n}\n</script>\n",
            "<script>\n  class A {\n    #set(a) {\n      this.#set(1);\n    }\n  }\n</script>\n",
        ),
        (
            "<p>a   b</p>\n<pre>\n#include (\"x\")\n</pre>\n",
            "<p>a b</p>\n<pre>\n#include (\"x\")\n</pre>\n",
        ),
        (
            "<!-- \n#set($a = 1) -->\n<p>a   b</p>\n",
            "<!-- \n#set($a = 1) -->\n<p>a b</p>\n",
        ),
        (
            "<p>Write   #if (x) in C</p>\n",
            "<p>Write #if (x) in C</p>\n",
        ),
        (
            "<p>a.b#set(1)   &#if($a)</p>\n",
            "<p>a.b#set(1) &#if($a)</p>\n",
        ),
    ] {
        let (laid_out, notes) = fmt_with_notes("page.html", page);
        assert_eq!(laid_out, expected);
        assert!(!notes.contains(NOTE), "{notes}");
    }
}

#[test]
fn directives_in_a_tag_or_right_after_one_are_found() {
    for page in [
        "<div>\n<textarea   rows=\"2\" <#if ro == \"a  b\">readonly</#if>   name=\"x\">y</textarea>\n</div>\n",
        "<script src=\"${u}\" <#if a>async</#if>></script>\n",
        "<p>a   b</p>\n<script type=\"text/html\">\n#set($a = 1) ## first\n#if($a)\n<p>x</p>\n#end\n</script>\n",
        "<td>#if($x == \"a  b\") ## note\nshown</td>\n",
        "<div>#set($a = 1) ## note\ntext</div>\n",
        "<tr class=\"#if($i%2==0)even#end\"><td>a   b</td></tr>\n",
        "\u{feff}#set($a = 1) ## one\n<p>a   b</p>\n",
        "<p>text#if($b) ## note\nshown#end</p>\n",
        "<div>#parse(\"head.vm\") ## note\ntext</div>\n",
        "<table><tr class=\"row#if($i == 1) even#end\"></tr></table>\n<p>a</p>\n",
        "<textarea-wrap>\n#set($a = 1) ## one\n#set($b = 2)\n<p>$b</p>\n</textarea-wrap>\n",
        "<!--[if !mso]><!-->\n<div>\n#if($user)\n  hello ## greet\n  #set($a = \"b  c\")\n#end\n</div>\n<!--<![endif]-->\n",
        "<!--[if !mso]><!-->\n<div>\n<#if user??>\n  a  b\n</#if>\n</div>\n<!--<![endif]-->\n",
        "<!--[if IE]>\n#set($a = 1) ## one\n#set($b = 2)\n<![endif]-->\n",
        "<div>#if(true)\n## note\n$title\n#end</div>\n",
        "<div>x #macro(foo $a) ## note\n$a\n#end</div>\n",
        "<div>#if( !($a && $b) ) ## note\ntext#end</div>\n",
    ] {
        let (kept, notes) = fmt_with_notes("page.html", page);
        assert_eq!(kept, page);
        assert!(notes.contains(NOTE), "{notes}");
    }
}

#[test]
fn a_page_with_server_code_is_named() {
    let page = "<p>a   b</p>\n<%= name %>\n";
    let (kept, notes) = fmt_with_notes("the page.html", page);
    assert_eq!(kept, page);
    assert!(
        notes.contains("the page.html") && notes.contains(NOTE),
        "{notes}"
    );
}

#[test]
fn a_large_page_with_open_ends_formats_in_time() {
    let line = "{{ <pre>a</pre> <textarea <script <!- \n";
    let page = format!("<p>#if ($a)</p>\n{}", line.repeat(20_000));
    let start = std::time::Instant::now();
    let (kept, notes) = fmt_with_notes("page.html", &page);
    assert_eq!(kept, page);
    assert!(notes.contains(NOTE), "{notes}");
    assert!(
        start.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}
