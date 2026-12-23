#![cfg(feature = "js")]

use std::path::Path;
use std::process::Command;

fn format(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    run(dir.path());
    let first = read(dir.path(), files);
    run(dir.path());
    assert_eq!(
        read(dir.path(), files),
        first,
        "a second run changed a file"
    );
    first
}

fn run(root: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn read(root: &Path, files: &[(&str, &str)]) -> Vec<String> {
    files
        .iter()
        .map(|(name, _)| std::fs::read_to_string(root.join(name)).unwrap())
        .collect()
}

fn html(text: &str) -> String {
    format(&[("page.html", text)]).remove(0)
}

#[test]
fn tags_in_text_stay_on_one_line() {
    assert_eq!(
        html(
            "<p>Some rather long text that goes on for a while {% url 'accounts:profile' pk=user.pk %} and then {% trans \"two  spaces\" %} end {# a   comment #}.</p>\n"
        ),
        "<p>
  Some rather long text that goes on for a while
  {% url 'accounts:profile' pk=user.pk %} and then {% trans \"two  spaces\" %} end
  {# a   comment #}.
</p>
"
    );
}

#[test]
fn tags_between_attributes_stay_whole() {
    assert_eq!(
        html(
            "<select name=\"color\"><option value=\"{{ choice.value }}\" {% if choice.value == selected.value and choice.enabled %}selected{% endif %}>{{ choice.label }}</option></select>\n"
        ),
        "<select name=\"color\">
  <option
    value=\"{{ choice.value }}\"
    {% if choice.value == selected.value and choice.enabled %}selected{% endif %}
  >
    {{ choice.label }}
  </option>
</select>
"
    );
}

#[test]
fn a_tag_right_after_the_element_name_is_a_tag_of_its_own() {
    assert_eq!(
        html(
            "<form{% if upload %} enctype=\"multipart/form-data\"{% endif %} method=\"post\"></form>\n"
        ),
        "<form
  {% if upload %}
  enctype=\"multipart/form-data\"
  {% endif %}
  method=\"post\"
></form>
"
    );
}

#[test]
fn quotes_inside_a_tag_do_not_end_the_attribute() {
    assert_eq!(
        html("<a   href=\"{% url \"index\" %}\">Home</a>\n"),
        "<a href=\"{% url \"index\" %}\">Home</a>\n"
    );
}

#[test]
fn quotes_around_a_tag_stay_as_written() {
    assert_eq!(
        html(
            "<div   data-rows='{{ rows|tojson }}'></div>\n<script>\nlet rows=JSON.parse('{{ rows|safe }}')\n</script>\n"
        ),
        "<div data-rows='{{ rows|tojson }}'></div>
<script>
  let rows = JSON.parse('{{ rows|safe }}');
</script>
"
    );
}

#[test]
fn scripts_and_styles_with_tags_outside_strings_stay_as_written() {
    assert_eq!(
        html(
            "<script>{{ data }}</script>\n<script>\n  {{ block.super }}\n  go( 1 )\n</script>\n<style>\n  a { color:{{ color }} }\n</style>\n"
        ),
        "<script>
  {{ data }}
</script>
<script>
  {{ block.super }}
  go( 1 )
</script>
<style>
  a { color:{{ color }} }
</style>
"
    );
}

#[test]
fn braces_in_a_script_do_not_open_a_tag_that_ends_after_the_script() {
    assert_eq!(
        html(
            r#"<body>
<script type="math/tex">\frac{{x_b}^2}{y_b}</script><p>a   b</p>
<script>
  a = {b:{c:1}}
</script>
<div><style>
  a::before{content:"{{"}
</style>
  <textarea>{%</textarea> <em>x</em></div>
<p>{{ d }}   e</p>
<script>
  const f = "{{ g }}"
  const h = '%}'
</script>
</body>
"#
        ),
        r#"<body>
  <script type="math/tex">
    \frac{{x_b}^2}{y_b}
  </script>
  <p>a b</p>
  <script>
    a = { b: { c: 1 } };
  </script>
  <div>
    <style>
      a::before {
        content: "{{";
      }
    </style>
    <textarea>{%</textarea> <em>x</em>
  </div>
  <p>{{ d }} e</p>
  <script>
    const f = "{{ g }}";
    const h = "%}";
  </script>
</body>
"#
    );
}

#[test]
fn a_page_that_cannot_keep_its_tags_stays_as_written() {
    for page in [
        "<input   value={{ name }}>\n",
        "<td   {% if wide %}colspan=2{% endif %}>x</td>\n",
        "<h{{ level }}   class=\"a\">x</h{{ level }}>\n",
    ] {
        assert_eq!(html(page), page);
    }
}

#[test]
fn a_tag_over_several_lines_keeps_its_lines() {
    assert_eq!(
        html("<div>   {{ button(\n    'Save',\n    kind='primary') }}</div>\n"),
        "<div>{{ button(\n    'Save',\n    kind='primary') }}</div>\n"
    );
}

#[test]
fn style_attributes_with_tags_stay_as_written() {
    let source = "<p style=\"background:  url('{{ image|default('a.png') }}');color:red\"></p>
<p style='background: url(\"{{ image }}\")'></p>
<p style=\"color: {{ color }}\"></p>
";
    assert_eq!(html(source), source);
    assert_eq!(
        html("<p style=\"background:url('a.png')\">{{ text }}</p>\n"),
        "<p style=\"background: url(&quot;a.png&quot;)\">{{ text }}</p>\n"
    );
}

#[test]
fn code_blocks_in_markdown_keep_their_tags() {
    let page = concat!(
        "```html\n<option {% if a == b %}selected{% endif %}>x</option>\n```\n\n",
        "```html\n<script>\nload('{{ data }}')\n</script>\n```\n",
    );
    assert_eq!(format(&[("a.md", page)]), [page]);
}

#[test]
fn code_blocks_in_markdown_whose_tags_are_safe_are_still_formatted() {
    let page = "```html\n<div   id=a>{{ message }}</div>\n```\n";
    let formatted = "```html\n<div id=\"a\">{{ message }}</div>\n```\n";
    assert_eq!(format(&[("a.md", page)]), [formatted]);
}

#[test]
fn expressions_of_a_fluid_template_stay_as_written() {
    let page = "<f:section name=\"Main\">
<input type=\"checkbox\" name=\"{name}\" value=\"1\" class=\"toggle\"{f:if(condition: value, then:' checked=\"checked\"')} />
<iframe src=\"{url}\" style=\"{f:if(condition: '{mode} == \\'slider\\'', then: 'height: 0px;')}\"></iframe>
<p>Some rather long text that goes on for a while and then {f:translate(key: 'LLL:EXT:site/Resources/locallang.xlf:title')} ends.</p>
<script>
const url = '{f:uri.action(action: \"list\")}';
if (url) {start()}
</script>
</f:section>
";
    let expected = "<f:section name=\"Main\">
  <input
    type=\"checkbox\"
    name=\"{name}\"
    value=\"1\"
    class=\"toggle\"
    {f:if(condition: value, then:' checked=\"checked\"')}
  />
  <iframe
    src=\"{url}\"
    style=\"{f:if(condition: '{mode} == \\'slider\\'', then: 'height: 0px;')}\"
  ></iframe>
  <p>
    Some rather long text that goes on for a while and then
    {f:translate(key: 'LLL:EXT:site/Resources/locallang.xlf:title')} ends.
  </p>
  <script>
    const url = '{f:uri.action(action: \"list\")}';
    if (url) {
      start();
    }
  </script>
</f:section>
";
    assert_eq!(html(page), expected);
}

#[test]
fn a_file_named_as_a_fluid_template_keeps_its_expressions() {
    let page = "<div style=\"{style -> x:trim(chars: ' ;')}\">{a   ?  b : c}</div>\n";
    assert_eq!(
        format(&[("Item.fluid.html", page), ("item.html", "<p>{a   b}</p>\n")]),
        [page, "<p>{a b}</p>\n"]
    );
}

#[test]
fn a_tag_never_closes_beyond_the_end_of_a_script() {
    let source = "<script>\n  var a = \"{{ \";\n</script>\n<p>}} {{ b }}</p>\n";
    assert_eq!(html(source), source);
}

#[test]
fn many_unclosed_tags_and_backslashes_are_read_once() {
    let unclosed = format!("<p   >\n  {}\n</p>\n{{# a #}}\n", "{% a ".repeat(40_000));
    assert!(html(&unclosed).starts_with("<p>\n  {% a {% a"));
    let backslashes = format!(
        "<script>a='{}'</script>\n{{# a #}}\n",
        "\\\\".repeat(40_000)
    );
    assert!(html(&backslashes).starts_with("<script>\n  a =\n    \"\\\\"));
}

#[test]
fn a_comment_ends_at_its_own_end() {
    for comment in [
        "{{/* <li {{ if .A }}class=\"x\"{{ end }}><b>a</li> */}}",
        "{{- /* {{ .A }}</li> */ -}}",
        "{{!-- {{ a }}</li> --}}",
        "{{!-- {{ a }}</li> --~}} {{!-- {{ b }}</li> --}}",
        "{{/* a  \"b */}}",
    ] {
        assert_eq!(
            html(&format!("<ul>\n    <li>c</li>\n    {comment}\n</ul>\n")),
            format!("<ul>\n  <li>c</li>\n  {comment}\n</ul>\n")
        );
    }
}
