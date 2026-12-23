#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn prettier() -> PathBuf {
    if let Some(path) = std::env::var_os("RASP_PARITY_PRETTIER") {
        return PathBuf::from(path);
    }
    let names: &[&str] = if cfg!(windows) {
        &["prettier.cmd", "prettier.exe"]
    } else {
        &["prettier"]
    };
    std::env::var_os("PATH")
        .map_or_default(|paths| {
            std::env::split_paths(&paths)
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .collect::<Vec<_>>()
        })
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("prettier must be installed to run the parity tests"))
}

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> String {
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap_or_else(|error| panic!("{error}"));
    let mut child = Command::new(program)
        .args(prefix)
        .args(["--stdin-filepath", name])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    child
        .stdin
        .take()
        .unwrap_or_else(|| panic!("no stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|error| panic!("{error}"));
    let output = child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        output.status.code(),
        Some(0),
        "{} refused {name}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn matches_prettier(name: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fmt_js_layout")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n");
    let rasp = Path::new(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier(), &[], name, &text);
    let actual = format_stdin(rasp, &["fmt"], name, &text);
    assert_eq!(actual, expected, "{name}");
    let again = format_stdin(rasp, &["fmt"], name, &actual);
    assert_eq!(again, actual, "{name} changes on a second run");
    let windows = format_stdin(rasp, &["fmt"], name, &text.replace('\n', "\r\n"));
    assert_eq!(windows.replace("\r\n", "\n"), expected, "{name} with CRLF");
}

#[test]
fn an_operand_that_ends_in_type_arguments_keeps_its_parentheses() {
    matches_prettier("instantiation-operands.ts");
}

#[test]
fn infer_types_in_a_union_have_no_parentheses() {
    matches_prettier("infer-in-union.ts");
}

#[test]
fn type_assertions_in_bitwise_operations_have_parentheses() {
    matches_prettier("bitwise-type-assertion.ts");
}

#[test]
fn jsdoc_comments_are_no_casts_in_typescript() {
    matches_prettier("ts-jsdoc-parens-1.js");
    matches_prettier("ts-jsdoc-parens.ts");
}

#[test]
fn leading_objects_keep_their_own_parentheses() {
    matches_prettier("leading-object-parens-1.js");
    matches_prettier("leading-object-parens.ts");
}

#[test]
fn blank_lines_between_comments_after_a_yaml_anchor_stay() {
    matches_prettier("yaml-anchor-comments.yaml");
}

#[test]
fn comments_after_the_parentheses_of_a_called_function_lead_the_arguments() {
    matches_prettier("comment-before-arguments.js");
}

#[test]
fn a_line_comment_after_a_called_call_breaks_its_arguments() {
    matches_prettier("called-call-comment.js");
}

#[test]
fn a_comment_before_the_first_argument_of_new_stays_in_the_arguments() {
    matches_prettier("new-line-comment.js");
}

#[test]
fn a_line_comment_after_type_arguments_stays_before_the_arguments() {
    matches_prettier("generic-call-comment.ts");
}

#[test]
fn comments_after_property_names_move_above_the_property() {
    matches_prettier("property-value-comment.ts");
}

#[test]
fn comments_after_a_label_go_before_it() {
    matches_prettier("label-comment.js");
}

#[test]
fn unbraced_bodies_with_an_own_line_comment_break() {
    matches_prettier("clause-comment.js");
}

#[test]
fn comments_behind_an_operator_stay_on_their_line() {
    matches_prettier("logical-chain-comment.ts");
}

#[test]
fn comments_after_the_equals_sign_of_a_type_alias_have_their_own_line() {
    matches_prettier("alias-comment-line.ts");
}

#[test]
fn union_alias_parameters_stay_on_a_line_that_fits() {
    matches_prettier("alias-union-parameters.ts");
}

#[test]
fn comments_before_annotated_unions_have_their_own_line() {
    matches_prettier("annotated-union-comment.ts");
}

#[test]
fn first_signatures_of_arrow_chains_are_indented() {
    matches_prettier("arrow-chain-indent.ts");
}

#[test]
fn assigned_classes_wrap_a_broken_superclass() {
    matches_prettier("assigned-class-heritage.js");
}

#[test]
fn assignments_to_member_chains_break_after_the_operator() {
    matches_prettier("chain-assignment-target.ts");
}

#[test]
fn checked_unions_in_parentheses_start_without_a_space() {
    matches_prettier("checked-union-space.ts");
}

#[test]
fn computed_factory_names_stay_on_the_first_line() {
    matches_prettier("computed-factory.js");
}

#[test]
fn broken_return_types_break_curried_arguments() {
    matches_prettier("curried-return-type.ts");
}

#[test]
fn unions_in_extends_break_before_a_line_comment() {
    matches_prettier("extends-union-comment.ts");
}

#[test]
fn fitting_elements_in_text_stay_on_one_line() {
    matches_prettier("group-remeasure.tsx");
}

#[test]
fn heritage_that_fits_on_its_own_line_stays_on_it() {
    matches_prettier("heritage-space.ts");
}

#[test]
fn a_comment_after_extends_does_not_move_the_heritage() {
    matches_prettier("interface-extends-comment.ts");
}

#[test]
fn jsx_has_parentheses_where_prettier_writes_them() {
    matches_prettier("jsx-parentheses.tsx");
}

#[test]
fn text_after_an_element_keeps_its_own_line() {
    matches_prettier("jsx-text-break.tsx");
}

#[test]
fn blank_lines_in_member_chains_match_prettier() {
    matches_prettier("member-chain-blank-lines.js");
}

#[test]
fn an_awaited_callee_of_new_stays_next_to_its_parentheses() {
    matches_prettier("new-awaited-callee.ts");
}

#[test]
fn cast_callees_of_new_break_inside_their_parentheses() {
    matches_prettier("new-cast-callee.ts");
}

#[test]
fn a_function_passed_to_new_breaks_its_parameters() {
    matches_prettier("new-function-argument.js");
}

#[test]
fn members_after_a_non_null_assertion_break_one_by_one() {
    matches_prettier("non-null-member-chain.ts");
}

#[test]
fn comments_after_an_opening_parenthesis_stay_on_the_line() {
    matches_prettier("parameter-line-comment.ts");
}

#[test]
fn calls_before_a_line_comment_in_a_sequence_stay_on_one_line() {
    matches_prettier("sequence-line-comment.js");
}

#[test]
fn members_of_this_can_break_after_the_object() {
    matches_prettier("this-member-break.ts");
}

#[test]
fn type_arguments_after_a_line_comment_are_not_hugged() {
    matches_prettier("type-argument-comment.ts");
}

#[test]
fn two_type_assertions_as_last_arguments_break_all() {
    matches_prettier("type-assertion-arguments.ts");
}

#[test]
fn asserted_arrows_break_their_parameters() {
    matches_prettier("type-assertion-arrow.ts");
}

#[test]
fn type_parameters_of_a_last_argument_arrow_break() {
    matches_prettier("type-parameter-arrow.ts");
}

#[test]
fn unions_in_a_template_literal_type_are_indented() {
    matches_prettier("union-in-template-type.ts");
}

#[test]
fn comments_after_commented_union_members_are_indented() {
    matches_prettier("union-member-comment-indent.ts");
}

#[test]
fn a_predicate_after_extends_gets_no_parentheses() {
    matches_prettier("predicate-in-extends.ts");
}

#[test]
fn a_member_that_is_counted_up_is_a_simple_argument() {
    matches_prettier("member-update-argument-1.ts");
    matches_prettier("member-update-argument.js");
}

#[test]
fn the_length_of_a_lone_argument_counts_wide_characters_once() {
    matches_prettier("short-argument-length.js");
}

#[test]
fn a_line_break_beside_dropped_parentheses_lets_the_interpolation_break() {
    matches_prettier("template-parentheses.js");
}

#[test]
fn blank_lines_before_imported_and_exported_names_match_prettier() {
    matches_prettier("specifier-blank-lines.ts");
}

#[test]
fn members_inside_a_type_cast_match_prettier() {
    matches_prettier("cast-member.js");
}

#[test]
fn comment_between_an_arrow_and_its_block_body() {
    matches_prettier("arrow-body-comment.js");
}

#[test]
fn comment_between_a_superclass_and_the_class_body() {
    matches_prettier("class-body-comment.js");
}

#[test]
fn call_behind_a_line_comment_before_the_operator() {
    matches_prettier("operator-line-comment-call.ts");
}

#[test]
fn type_parameters_and_return_type_of_a_last_argument() {
    matches_prettier("arrow-type-parameters-return.ts");
}

#[test]
fn parentheses_around_jsx_in_keys_and_instantiations() {
    matches_prettier("jsx-parentheses-keys.tsx");
}

#[test]
fn comments_beside_types_labels_and_properties() {
    matches_prettier("comment-corners.ts");
}

#[test]
fn line_break_beside_a_comment_in_an_interpolation() {
    matches_prettier("template-line-break-comment.ts");
}

#[test]
fn a_waiting_comment_is_not_printed_inside_a_multi_line_comment() {
    matches_prettier("comment-inside-comment.ts");
}

#[test]
fn comments_around_the_semicolon_before_a_keyword_all_stay() {
    let rasp = Path::new(env!("CARGO_BIN_EXE_rasp"));
    for text in [
        "if (a) b\n// first\n; // second\nelse c;\n",
        "do a\n// first\n; // second\nwhile (b);\n",
    ] {
        let formatted = format_stdin(rasp, &["fmt"], "comments.js", text);
        for comment in ["// first\n", "// second\n"] {
            assert_eq!(formatted.matches(comment).count(), 1, "{formatted}");
        }
    }
}

#[test]
fn a_comment_before_the_semicolon_in_front_of_else() {
    matches_prettier("comment-before-else.js");
}

#[test]
fn line_comments_around_a_semicolon_stay_apart() {
    matches_prettier("line-comments-around-semicolon.js");
}

#[test]
fn a_comment_in_a_computed_key_goes_above_the_property() {
    matches_prettier("comment-in-computed-key.js");
}

#[test]
fn a_comment_behind_type_parameters_of_a_last_argument_stays() {
    matches_prettier("comment-behind-type-parameters.ts");
}

#[test]
fn comments_and_ignored_code_behind_extends_of_an_assigned_class_stay() {
    matches_prettier("assigned-class-comments.ts");
}

#[test]
fn a_comment_in_the_branch_of_a_condition_leaves_the_union_alone() {
    matches_prettier("line-comment-behind-extended-union.ts");
}

#[test]
fn blank_lines_between_the_comments_of_an_empty_body_stay() {
    matches_prettier("comments-before-body.js");
}

#[test]
fn a_short_method_call_stays_on_the_line_of_a_comment_behind_the_operator() {
    matches_prettier("comment-before-short-method.ts");
}

#[test]
fn jsx_in_a_decorator_has_one_pair_of_parentheses() {
    matches_prettier("jsx-in-decorator.tsx");
}

#[test]
fn a_comment_before_while_goes_into_the_condition() {
    matches_prettier("comments-before-while.js");
}

#[test]
fn comments_around_the_semicolon_in_front_of_else_stay() {
    matches_prettier("comments-before-semicolon-and-else.js");
}

fn assert_formats(name: &str, cases: &[(&str, &str)]) {
    let rasp = Path::new(env!("CARGO_BIN_EXE_rasp"));
    for (text, expected) in cases {
        assert_eq!(
            format_stdin(rasp, &["fmt"], name, text),
            *expected,
            "{text}"
        );
        assert_eq!(format_stdin(rasp, &["fmt"], name, expected), *expected);
    }
}

fn assert_keeps(name: &str, texts: &[&str]) {
    for text in texts {
        assert_formats(name, &[(text, text)]);
    }
}

#[test]
fn a_comment_in_a_nested_closing_tag_does_not_become_text() {
    let line =
        "a = (\n  <A>\n    <B>x</B // first\n    >\n    <C.D></C.D // second\n    >\n  </A>\n);\n";
    let block = "a = (\n  <A>\n    text <B>x</B\n    /* c */\n    > more\n  </A>\n);\n";
    assert_formats(
        "tags.jsx",
        &[
            (line, line),
            (
                "a = <A><B>x</B // first\n><C.D></C.D // second\n></A>;\n",
                line,
            ),
            (block, block),
            ("a = <A>text <B>x</B\n/* c */\n> more</A>;\n", block),
        ],
    );
    assert_formats(
        "tag.jsx",
        &[("a = <B>x</B // c\n>;\n", "a = <B>x</B>; // c\n")],
    );
}

#[test]
fn a_comment_that_ends_a_line_stays_behind_static() {
    assert_keeps(
        "a.ts",
        &[
            "class A {\n  static // c\n  async b() {}\n}\n",
            "class A {\n  static /*\n   */ async *b() {}\n}\n",
            "class A {\n  static // c\n  override async b() {}\n}\n",
            "class A {\n  static // c\n  override b() {}\n}\n",
            "class A {\n  static // c\n  override b = 1;\n}\n",
            "class A {\n  static // c\n  readonly b = 1;\n}\n",
            "class A {\n  static // c\n  accessor b = 1;\n}\n",
            "class A {\n  static // c\n  override accessor b = 1;\n}\n",
            "class A {\n  static // c\n  readonly [a: string]: b;\n}\n",
            "class A {\n  static // c\n  async *// d\n  b() {}\n}\n",
            "class A {\n  static async a() {}\n\n  static // c\n  async b() {}\n}\n",
        ],
    );
    assert_formats(
        "a.ts",
        &[
            (
                "class A {\n  private /* a */ static // c\n  async b() {}\n}\n",
                "class A {\n  private static /* a */ // c\n  async b() {}\n}\n",
            ),
            (
                "class A {\n  static override a(x = b.static // c\n  ) {}\n}\n",
                "class A {\n  static override a(\n    x = b.static, // c\n  ) {}\n}\n",
            ),
            (
                "class A {\n  static readonly [ecstatic /*\n */] = 1;\n}\n",
                "class A {\n  static readonly [ecstatic /*\n   */] = 1;\n}\n",
            ),
            (
                "class A {\n  static async a() {\n    this.static // c\n      .b();\n  }\n}\n",
                "class A {\n  static async a() {\n    this.static // c\n      .b();\n  }\n}\n",
            ),
        ],
    );
}

#[test]
fn a_comment_behind_async_stays_there() {
    assert_keeps(
        "a.ts",
        &[
            "class A {\n  async *[// c\n  Symbol.asyncIterator]() {}\n}\n",
            "class A {\n  public async *// c\n  b() {}\n}\n",
            "class A {\n  public async [// c\n  \"b\"]() {}\n}\n",
            "class A {\n  static async [// c\n  b]() {}\n}\n",
        ],
    );
}

#[test]
fn a_multi_line_comment_stays_behind_a_token_that_needs_its_line() {
    assert_keeps(
        "a.ts",
        &[
            "type A = B[/*\n */\n\"c\"];\n",
            "type A = B[/*\n */][];\n",
            "type A = B[/*\n */\n// c\n];\n",
            "type A = (B & C)[/*\n */];\n",
            "type A = B extends /*\n */\nC\n  ? D\n  : E;\n",
            "function f(a): a is /*\n */\nB {}\n",
            "type A = B /* a */ extends /*\n */ C\n  ? D\n  : E;\n",
            "function f(a): a /* a */ is /*\n */ B {}\n",
            "type A = B /* a */[/*\n */ \"c\"];\n",
        ],
    );
    assert_formats(
        "a.ts",
        &[(
            "function f(a): asserts a is /*\n */\nB {}\n",
            "function f(a): asserts a /*\n */ is B {}\n",
        )],
    );
}

#[test]
fn comments_beside_the_brackets_of_an_array_type_match_prettier() {
    assert_formats(
        "a.ts",
        &[
            ("type A = B[ // c\n];\n", "type A = B[]; // c\n"),
            (
                "function f(a: B[// c\n]) {}\n",
                "function f(\n  a: B[], // c\n) {}\n",
            ),
            (
                "type A = (B | C /* c */)[];\n",
                "type A = (B | C /* c */)[];\n",
            ),
            (
                "type A = (B | C /* c */) /* d */[];\n",
                "type A = (B | C /* c */ /* d */)[];\n",
            ),
            (
                "type A = (B // b\n | C /* prettier-ignore */)[];\n",
                "type A = (\n  | B // b\n  | C\n) /* prettier-ignore */[];\n",
            ),
            (
                "type A = (keyof B\n/* c */\n)[ // d\n/*\n*/\n];\n",
                "type A = (keyof B)[/* c */\n// d\n/*\n */];\n",
            ),
            (
                "type A = (B | C /*\n*/)[\"d\"];\n",
                "type A = (\n  | B\n  | C /*\n   */\n)[\"d\"];\n",
            ),
        ],
    );
}

#[test]
fn an_ignored_expression_keeps_its_parentheses() {
    assert_formats(
        "a.js",
        &[
            (
                "x = (a  ,  b // prettier-ignore\n) ? c : d;\n",
                "x = (a  ,  b // prettier-ignore\n)\n  ? c\n  : d;\n",
            ),
            (
                "(() =>   {} // prettier-ignore\n)();\n",
                "(\n  () =>   {} // prettier-ignore\n)();\n",
            ),
            (
                "if (q   , r // prettier-ignore\n) c  ;\n",
                "if (\n  (q   , r // prettier-ignore\n  )\n)\n  c;\n",
            ),
            (
                "try {a  ()} catch (e // prettier-ignore\n) {b  ()}\n",
                "try {\n  a();\n} catch (\n  e // prettier-ignore\n) {\n  b();\n}\n",
            ),
        ],
    );
}

#[test]
fn an_ignored_new_without_arguments_does_not_take_the_ones_behind_it() {
    assert_formats(
        "a.js",
        &[
            (
                "(new   A // prettier-ignore\n)(1  );\n",
                "(new   A // prettier-ignore\n)(1);\n",
            ),
            (
                "(new   A // prettier-ignore\n)?.();\n",
                "(new   A // prettier-ignore\n)?.();\n",
            ),
            (
                "new (new   A // prettier-ignore\n)(1  );\n",
                "new (new   A // prettier-ignore\n)(1);\n",
            ),
            (
                "(new   A // prettier-ignore\n).b  ;\n",
                "(new   A // prettier-ignore\n).b;\n",
            ),
        ],
    );
    assert_keeps("a.ts", &["(new   A<(a) => b> // prettier-ignore\n)(1);\n"]);
}

#[test]
fn comments_around_the_semicolon_of_an_ignored_body_stay() {
    assert_formats(
        "a.js",
        &[
            (
                "if (a) b  () /* first */;/* second */ // prettier-ignore\nelse c  ();\n",
                "if (a)\n  b  (); /* first */ /* second */ // prettier-ignore\nelse c();\n",
            ),
            (
                "if (a) b  () /* prettier-ignore */; // prettier-ignore\nelse c  ();\n",
                "if (a)\n  b  (); /* prettier-ignore */ // prettier-ignore\nelse c();\n",
            ),
            (
                "if (a)\n  // prettier-ignore\n  b  () /* prettier-ignore */;\nelse c  ();\n",
                "if (a)\n  // prettier-ignore\n  b  (); /* prettier-ignore */\nelse c();\n",
            ),
            (
                "if (a)\n  // prettier-ignore\n  b  ()\n  // first\n  ; // second\nelse c  ();\n",
                "if (a)\n  // prettier-ignore\n  b  ();\n// first\n// second\nelse c();\n",
            ),
            (
                "if (a) b  () /** @type {A} */; // prettier-ignore\nelse c  ();\n",
                "if (a)\n  b  (); /** @type {A} */ // prettier-ignore\nelse c();\n",
            ),
            (
                "if (a) b  () // prettier-ignore\n; // second\nelse c  ();\n",
                "if (a)\n  b  (); // prettier-ignore\n// second\nelse c();\n",
            ),
        ],
    );
}

#[test]
fn an_ignore_comment_before_else_keeps_the_whole_if() {
    assert_keeps(
        "a.js",
        &[
            "if (a) b(1,2)\n// prettier-ignore\n;else c(1,2);\n",
            "if (a) b(1,2) // first\n/*\n * second\n */ ; // prettier-ignore\nelse c(1,2);\n",
            "if (a) b(1,2) // first\n; /* prettier-ignore */ else c(1,2);\n",
            "if (a) {b(1,2)}\n// prettier-ignore\nelse c(1,2);\n",
            "if (a) {b(1,2)} // prettier-ignore\nelse c(1,2);\n",
        ],
    );
    assert_formats(
        "a.js",
        &[(
            "if (a) b(1,2) // prettier-ignore\n;else c(1,2);\n",
            "if (a)\n  b(1,2); // prettier-ignore\nelse c(1, 2);\n",
        )],
    );
}

#[test]
fn a_comment_behind_the_semicolon_of_an_empty_body_stays_there() {
    assert_keeps(
        "a.js",
        &[
            "for (const _ of a) // first\n; // second\nb();\n",
            "do // first\n; // second\nwhile (a);\n",
            "if (a) // first\n; /* second */\nelse b();\n",
            "while (a) // first\n; // prettier-ignore\nb();\n",
        ],
    );
    assert_formats(
        "a.js",
        &[(
            "a: // first\n; // second\nb();\n",
            "// first\na:; // second\nb();\n",
        )],
    );
}

#[test]
fn comments_behind_the_semicolon_after_a_line_comment_keep_their_order() {
    assert_formats(
        "a.js",
        &[
            (
                "b() // first\n; /* second */ /* third */\nc();\n",
                "b(); // first\n/* second */ /* third */\nc();\n",
            ),
            (
                "b() // first\n; /*\n*/ /* third */\nc();\n",
                "b(); // first\n/*\n */ /* third */\nc();\n",
            ),
        ],
    );
}

#[test]
fn an_ignore_comment_before_the_brackets_of_a_type_keeps_its_node() {
    assert_keeps(
        "a.ts",
        &[
            "type A = (B  |   C /*\n */ // prettier-ignore\n)[\"d\"];\n",
            "type A = (keyof   B /*\n */ // prettier-ignore\n)[];\n",
            "type A = (B  |   C /*\n */ // prettier-ignore\n)[];\n",
        ],
    );
}
