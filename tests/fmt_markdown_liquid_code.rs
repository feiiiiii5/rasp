#![cfg(feature = "js")]

use std::io::Write as _;
use std::process::{Command, Stdio};

fn format(text: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--stdin-filepath", "post.md"])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn code_between_highlight_tags_stays_as_written() {
    let code = "def a():\n    if b:\n    # note\n        c   = 1\n\n\n        * d\n";
    for (open, close) in [
        ("{% highlight py linenos %}", "{% endhighlight %}"),
        ("{%- highlight py -%}", "{%- endhighlight -%}"),
        ("{% codeblock lang:py %}", "{% endcodeblock %}"),
        ("{{< highlight py \"a=b\" >}}", "{{< /highlight >}}"),
        ("{{% code %}}", "{{% /code %}}"),
    ] {
        let block = format!("{open}\n{code}{close}\n");
        assert_eq!(
            format(&format!("Text:\n{block}\n*  a\n\n{block}")),
            format!("Text:\n{block}\n- a\n\n{block}")
        );
    }
}

#[test]
fn text_around_a_highlight_block_is_formatted() {
    assert_eq!(
        format(
            "* a\n\n    {% highlight sh %}\n    a   b\n    {% endhighlight %}\n\nSee  {% highlight sh %}a  b{% endhighlight %}  and  c\n"
        ),
        "- a\n\n  {% highlight sh %}\n    a   b\n    {% endhighlight %}\n\nSee {% highlight sh %}a  b{% endhighlight %} and c\n"
    );
}

#[test]
fn a_tag_that_is_only_shown_opens_no_block() {
    assert_eq!(
        format(
            "Write `{% highlight sh %}`  and\n\n```liquid\n{% highlight sh %}\n```\n\n*  a\n\n{% endhighlight %}\n"
        ),
        "Write `{% highlight sh %}` and\n\n```liquid\n{% highlight sh %}\n```\n\n- a\n\n{% endhighlight %}\n"
    );
}
