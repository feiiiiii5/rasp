use rasp_go::{FormatError, Options, SyntaxError, format};

fn gofmt(source: &str) -> String {
    let output = format(source, Options::default()).unwrap();
    assert_eq!(
        format(&output, Options::default()).as_deref(),
        Ok(output.as_str()),
        "the output is stable"
    );
    output
}

fn simplify(source: &str) -> String {
    format(source, Options { simplify: true }).unwrap()
}

fn rejection(source: &str) -> FormatError {
    format(source, Options::default()).unwrap_err()
}

fn syntax(line: usize, column: usize, message: &str) -> FormatError {
    FormatError::Syntax(SyntaxError {
        line,
        column,
        message: message.to_owned(),
    })
}

#[test]
fn spacing_follows_precedence() {
    assert_eq!(
        gofmt("package p\nfunc f(){x:=a+b*c;y:=a*b;f(a+b,c-d*e);z[a+1:b]=-x+ +y}\n"),
        "package p\n\nfunc f() { x := a + b*c; y := a * b; f(a+b, c-d*e); z[a+1 : b] = -x + +y }\n"
    );
}

#[test]
fn columns_are_aligned() {
    assert_eq!(
        gofmt(
            "package p\ntype T struct{\na int // one\nlonger string `json:\"x\"` // two\n\nb []byte\n}\n"
        ),
        "package p\n\ntype T struct {\n\ta      int    // one\n\tlonger string `json:\"x\"` // two\n\n\tb []byte\n}\n"
    );
}

#[test]
fn imports_are_sorted_with_their_comments() {
    assert_eq!(
        gofmt(
            "package p\nimport (\n\"os\" // o\n\"fmt\"\n\"fmt\"\n\n\"b\"\n// lead\n\"a\"\n)\nvar _ = os.Args\n"
        ),
        "package p\n\nimport (\n\t\"fmt\"\n\t\"os\" // o\n\n\t\"b\"\n\t// lead\n\t\"a\"\n)\n\nvar _ = os.Args\n"
    );
}

#[test]
fn doc_comments_are_reformatted() {
    assert_eq!(
        gofmt("package p\n// F does:\n// - one\n// - two\n//go:noinline\n// end\nfunc F(){}\n"),
        "package p\n\n// F does:\n// - one\n// - two\n// end\n//\n//go:noinline\nfunc F() {}\n"
    );
}

#[test]
fn build_lines_are_derived() {
    assert_eq!(
        gofmt("// +build linux,!cgo darwin\n\npackage p\n"),
        "//go:build (linux && !cgo) || darwin\n// +build linux,!cgo darwin\n\npackage p\n"
    );
}

#[test]
fn numbers_and_line_endings_are_normalized() {
    assert_eq!(
        gofmt("package p\r\nvar x = 0XABp1 + 0B1 + 1E5 + 0XF\r\nvar s = `a\r\nb`\r\n"),
        "package p\n\nvar x = 0xABp1 + 0b1 + 1e5 + 0xF\nvar s = `a\nb`\n"
    );
}

#[test]
fn a_carriage_return_in_a_quoted_string_is_kept() {
    for source in [
        "package p\n\nvar x = \"a\rb\"\n",
        "package p\n\nimport (\n\t\"a\rc\"\n\t\"ab\"\n)\n",
    ] {
        assert_eq!(gofmt(source), source);
    }
}

#[test]
fn simplify_shortens_code() {
    assert_eq!(
        simplify(
            "package p\n\nvar x = []T{T{1}, T{2}}\nvar m = map[K]*T{K{1}: &T{2}}\n\nfunc f() {\n\tfor i, _ := range s[1:len(s)] {\n\t}\n\tfor _ = range s {\n\t}\n}\n"
        ),
        "package p\n\nvar x = []T{{1}, {2}}\nvar m = map[K]*T{{1}: {2}}\n\nfunc f() {\n\tfor i := range s[1:] {\n\t}\n\tfor range s {\n\t}\n}\n"
    );
}

#[test]
fn unstable_comments_settle() {
    let once = gofmt("package p\n\n//\t\tif x {\n//\t\t\ty\n//\t\t}\nfunc f() {}\n");
    assert_eq!(gofmt(&once), once);
}

#[test]
fn syntax_errors_have_a_position() {
    assert_eq!(
        rejection("package p\nfunc {\n"),
        syntax(2, 6, "expected 'IDENT', found '{'")
    );
    assert_eq!(
        rejection(""),
        syntax(1, 1, "expected 'package', found 'EOF'")
    );
    assert_eq!(
        rejection("x := 1\n"),
        syntax(1, 1, "expected 'package', found x")
    );
    assert_eq!(
        rejection("package p\n//line a:b\n"),
        syntax(2, 10, "invalid line number: b")
    );
}

#[test]
fn deep_nesting_is_formatted_or_refused() {
    let nested = |depth: usize| {
        format!(
            "package p\n\nvar x = {}1{}\n",
            "f(".repeat(depth),
            ")".repeat(depth)
        )
    };
    assert_eq!(gofmt(&nested(150)), nested(150));
    assert_eq!(gofmt(&nested(3000)), nested(3000));
    assert_eq!(rejection(&nested(20_000)), FormatError::TooDeep);
    let sum = format!("package p\n\nvar x = 1{}\n", " + 1".repeat(50_000));
    assert_eq!(gofmt(&sum), sum);
}

#[test]
fn comments_that_gofmt_moves_into_code_are_refused() {
    for source in [
        "package p\n\nvar x = [\n/* c */]T{}\n",
        "package p\n\ntype I interface {\n\tm() //go:build x\n\terror\n}\n",
        "package p\n\ntype T struct {\n\tA func() /* \u{c} */\n\terror\n}\n",
    ] {
        assert_eq!(rejection(source), FormatError::Unsafe, "{source:?}");
    }
}
