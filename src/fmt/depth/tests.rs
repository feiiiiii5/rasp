use super::{MAX_NESTING, Syntax, nesting};

const JS: Syntax = Syntax::Script { jsx: true };
const TS: Syntax = Syntax::Script { jsx: false };
const HTML: Syntax = Syntax::Markup { expressions: false };
const VUE: Syntax = Syntax::Markup { expressions: true };
const SVELTE: Syntax = VUE;

fn lines(count: usize, line: &str) -> String {
    format!("{line}\n").repeat(count)
}

fn indented(count: usize, unit: &str, line: &str) -> String {
    (0..count).fold(String::new(), |mut text, level| {
        text.push_str(&unit.repeat(level));
        text.push_str(line);
        text.push('\n');
        text
    }) + &unit.repeat(count)
        + "pass\n"
}

fn generate(count: usize, line: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |mut text, index| {
        text.push_str(&line(index));
        text
    })
}

#[test]
fn one_level_per_construct_in_every_syntax() {
    let n = 37;
    let yaml: String = (0..n).fold(String::new(), |mut yaml, level| {
        yaml.push_str(&"  ".repeat(level));
        yaml.push_str("a:\n");
        yaml
    }) + &"  ".repeat(n)
        + "b: 1\n";
    let wide_yaml = yaml.replace("  ", "    ");
    let cases = [
        (format!("{}x{}", "[".repeat(n), "]".repeat(n)), TS),
        (
            format!("{}color: red;{}", "a {".repeat(n), "}".repeat(n)),
            Syntax::Css,
        ),
        (
            format!("{}x{}", "<div>".repeat(n), "</div>".repeat(n)),
            HTML,
        ),
        (format!("{} x\n", ">".repeat(n)), Syntax::Markdown),
        (format!("{} x\n", "> ".repeat(n)), Syntax::Markdown),
        (format!("{}x\n", "- ".repeat(n)), Syntax::Markdown),
        (format!("{}x\n", "- ".repeat(n)), Syntax::Yaml),
        (yaml, Syntax::Yaml),
        (wide_yaml, Syntax::Yaml),
        (
            format!("a = {}1{}\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Toml,
        ),
        (format!("{}c++;\n", "for (;;) ".repeat(n)), JS),
        (format!("{}c++;\n", "for (;;)\n".repeat(n)), JS),
        (format!("x = {}c;\n", "a ? b : ".repeat(n)), JS),
        (format!("x = {}1;\n", "a => ".repeat(n)), JS),
        (format!("x = {}a;\n", "!".repeat(n)), JS),
        (format!("x = {}a;\n", "- ".repeat(n)), JS),
        (format!("{}1;\n", "a = ".repeat(n + 1)), JS),
        (format!("x = a{};\n", ".b".repeat(n)), JS),
        (format!("x = a{};\n", "()".repeat(n)), JS),
        (format!("x = {}A;\n", "new ".repeat(n)), JS),
        (format!("x = {}a;\n", "await ".repeat(n)), JS),
        (
            format!("if (a) x();{}\n", " else if (a) x();".repeat(n)),
            JS,
        ),
        (format!("if (a) {{}}{}\n", " else if (a) {}".repeat(n)), JS),
        (
            format!("x = {}y{};\n", "<a>".repeat(n), "</a>".repeat(n)),
            JS,
        ),
        (
            format!("type T = {}B{};\n", "A<".repeat(n), ">".repeat(n)),
            TS,
        ),
        (
            format!("x = `${{{}1{}}}`;\n", "[".repeat(n), "]".repeat(n)),
            JS,
        ),
        (
            format!("x = {}1{}\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Python,
        ),
        (indented(n, "    ", "if a:"), Syntax::Python),
        (indented(n, "\t", "for a in b:"), Syntax::Python),
        (format!("x = {}1\n", "lambda: ".repeat(n)), Syntax::Python),
        (format!("x = a{}\n", ".b".repeat(n)), Syntax::Python),
        (format!("x = {}a\n", "not ".repeat(n)), Syntax::Python),
        (format!("x = {}a\n", "-".repeat(n)), Syntax::Python),
        (format!("x = {}a\n", "~".repeat(n)), Syntax::Python),
        (format!("x = a{}\n", "[0]".repeat(n)), Syntax::Python),
        (format!("x = f{}\n", "()".repeat(n)), Syntax::Python),
        (format!("{}x;\n", generate(n, |i| format!("l{i}: "))), JS),
        (
            format!("{} b{}\n", "*a ".repeat(n), " a*".repeat(n)),
            Syntax::Markdown,
        ),
    ];
    for (text, syntax) in cases {
        let found = nesting(&text, syntax);
        assert!(
            (n..=n + 3).contains(&found),
            "{syntax:?} found {found} levels for {n} in {text:.120}"
        );
    }
}

#[test]
fn ordinary_files_stay_shallow() {
    let changelog = lines(
        2000,
        "* **core:** fix the thing ([#123](https://github.com/o/r/issues/123)) ([abc1234](https://github.com/o/r/commit/abc1234)), see <https://example.com/x> and `Promise<void>`",
    );
    let api = lines(
        2000,
        "- `get<T>(key: string): Promise<Map<string, Array<T>>>` returns a Map<string, T> (or `undefined`) :-(",
    );
    let fence = format!(
        "# API\n\n```ts\n{}```\n\nSome <b>bold</b> text and a <br> break.\n",
        lines(2000, "const a = ref<number>(0); if (a < b) { c(); }")
    );
    let html_table = format!("<table>\n{}</table>\n", lines(2000, "<tr><td>1<td>2"));
    let html_list = format!("<ul>\n{}</ul>\n<p>one\n<p>two\n", lines(2000, "<li>item"));
    let vue = format!(
        "<template>\n  <p v-if=\"a < b\">{{{{ n > 1 ? 'many' : 'one' }}}}</p>\n</template>\n<script setup lang=\"ts\">\n{}</script>\n",
        lines(2000, "const a = ref<number>(0)")
    );
    let no_semicolons = lines(
        3000,
        "if (x) return\nfoo = bar ? baz : qux\nconst f = (a) => a.b.c(d)",
    );
    let minified = lines(
        1,
        &"for(i=0;i<n;i++){if(a[i]<b){c=d?e:f}}x=y<z,w=v<u;".repeat(3000),
    );
    let jsx = lines(
        2000,
        "const a = <p className=\"x\">don't stop {n > 1 ? 'a' : 'b'} <br /></p>;",
    );
    let regexes = lines(3000, "const r = /'[(]/g; const s = \"(((\"; // [[[");
    let interface = format!("interface X {{\n{}}}\n", lines(3000, "  a?: string"));
    let class_fields = format!("class A {{\n{}}}\n", lines(3000, "  a = () => this.b"));
    let css = lines(
        3000,
        "a::before { content: \"(\"; background: url(http://x/y.png); }",
    );
    let yaml = lines(
        3000,
        "- name: x (y\n  run: echo \"[\" # {\n  text: |\n      [[[\n        (((",
    );
    let cases = [
        (changelog, Syntax::Markdown),
        (api, Syntax::Markdown),
        (fence, Syntax::Markdown),
        (html_table, HTML),
        (html_list, HTML),
        (vue, VUE),
        (no_semicolons, JS),
        (minified, JS),
        (jsx, JS),
        (regexes, JS),
        (interface, TS),
        (class_fields, TS),
        (css, Syntax::Css),
        (yaml, Syntax::Yaml),
    ];
    for (text, syntax) in cases {
        let found = nesting(&text, syntax);
        assert!(found < 10, "{syntax:?} found {found} levels in {text:.160}");
    }
}

#[test]
fn inputs_from_the_review_stay_shallow() {
    let python = format!(
        "def f(\n        a,\n            b,\n):\n    \"\"\"Docs with ((( and [[[.\n\n        more\n    \"\"\"\n{}",
        lines(
            3000,
            "    x = call(a, b)  # (((\n    y = 1.5 + a.b + f'{c}'\n    z = (\n  1\n    )"
        )
    );
    let cases = [
        (python, Syntax::Python),
        (
            format!(
                "| a | b |\n| - | - |\n{}",
                lines(1001, "| Vec<Ti> | a list |")
            ),
            Syntax::Markdown,
        ),
        (
            generate(1001, |i| format!("- Fix Option<T> handling in case {i}\n")),
            Syntax::Markdown,
        ),
        (
            format!(
                "{} closed*\n",
                lines(1, &"see *args and _kw_ and *b* here ".repeat(2000))
            ),
            Syntax::Markdown,
        ),
        (
            format!(
                "x = {};\n",
                (0..1100)
                    .map(|i| format!("a{i} < b{i}"))
                    .collect::<Vec<_>>()
                    .join(" && ")
            ),
            JS,
        ),
        (
            format!(
                "switch (x) {{\n{}  y();\n}}\n",
                generate(2000, |i| format!("  case {i}:\n"))
            ),
            JS,
        ),
        (
            format!(
                "const o = {{\n{}}};\n",
                generate(2000, |i| format!("  k{i}: v{i},\n"))
            ),
            TS,
        ),
        (
            format!(
                "x = {}\n",
                (0..2000)
                    .map(|i| format!("a.b{i} + f({i}) - g(-y)"))
                    .collect::<Vec<_>>()
                    .join(" + ")
            ),
            Syntax::Python,
        ),
        (
            lines(2000, "x = -a if not b and not c else ~d[0]"),
            Syntax::Python,
        ),
    ];
    let deltas = generate(2000, |i| format!("    event{i}: [{{ it's (\n"));
    for start in [
        "body: '",
        "- '",
        "- request:\n    name: plain text\n    body: '",
        "body:\n  '",
    ] {
        let text = format!(
            "{start}first\n{}    last'\nafter: 1\n",
            deltas.replace('\'', "''")
        );
        let found = nesting(&text, Syntax::Yaml);
        assert!(found < 10, "{start} found {found} levels");
    }
    let text = format!("body: \"first \\\"\n{deltas}    last\"\nafter: 1\n");
    let found = nesting(&text, Syntax::Yaml);
    assert!(found < 10, "double quotes found {found} levels");
    for header in ["|-", "|+", ">-", ">+", "|2", ">2-", "| # comment"] {
        let script = generate(1001, |i| format!("  {}- step{i}\n", " ".repeat(i)));
        let text = format!("script: {header}\n{script}after: 1\n");
        let found = nesting(&text, Syntax::Yaml);
        assert!(found < 10, "block scalar {header} found {found} levels");
    }
    for (text, syntax) in cases {
        let found = nesting(&text, syntax);
        assert!(found < 10, "{syntax:?} found {found} levels in {text:.160}");
    }
}

#[test]
fn hidden_depth_is_still_counted() {
    let n = MAX_NESTING + 1;
    let cases = [
        (
            format!("{}x{}", "<div><br/>".repeat(n), "</div>".repeat(n)),
            HTML,
        ),
        (
            format!(
                "const r = /'/; const a = {}1{};\n",
                "[".repeat(n),
                "]".repeat(n)
            ),
            JS,
        ),
        (
            format!(
                "x = <p>don't</p>; y = {}1{};\n",
                "[".repeat(n),
                "]".repeat(n)
            ),
            JS,
        ),
        (
            format!(
                "<template><p :a=\"{}1{}\">x</p></template>\n",
                "[".repeat(n),
                "]".repeat(n)
            ),
            VUE,
        ),
        (
            format!("<p>{{/* a */ {}{}}}</p>\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Astro,
        ),
        (
            format!(
                "---\nconst a = 1;\n---\n<p>{{/a/.test(b) && {}{}}}</p>\n",
                "[".repeat(n),
                "]".repeat(n)
            ),
            Syntax::Astro,
        ),
        (
            format!("<title>{{{}{}}}</title>\n", "[".repeat(n), "]".repeat(n)),
            SVELTE,
        ),
        (
            format!(
                "<script>\nx = {}1{};\n</script>\n",
                "[".repeat(n),
                "]".repeat(n)
            ),
            HTML,
        ),
        (
            format!("```js\nx = {}1{};\n```\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Markdown,
        ),
        (
            format!("a: plain\n  'tis\nb: {}1{}\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Yaml,
        ),
        (
            format!("a: 'one\n  two'\nb: {}1{}\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Yaml,
        ),
        (
            format!("a: \"one\n---\nb: {}1{}\n", "[".repeat(n), "]".repeat(n)),
            Syntax::Yaml,
        ),
        (
            format!(
                "{{#if a}}{}{}\n",
                "{#if a}".repeat(n),
                "{/if}".repeat(n + 1)
            ),
            VUE,
        ),
    ];
    for (text, syntax) in cases {
        assert!(
            nesting(&text, syntax) > MAX_NESTING,
            "{syntax:?} missed depth in {text:.120}"
        );
    }
}
