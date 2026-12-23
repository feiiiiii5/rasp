#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::{assert_matches_prettier, format_stdin};
use std::path::PathBuf;

const VALUES: &str = "@mixin make($first) {
  @if $first {
    box-shadow: 0 0 0 $first-value-with-a-long-name rgba($second-value-with-a-long-name, 0.5);
    width: calc($first-value-with-a-long-name * 2 + $second-value-with-a-long-name - $third * 3);
    $sum: $first-value-with-a-long-name + $second-value-with-a-long-name + $third-value * 2;
    margin: 0 $first;

    @media print {
      box-shadow: 0 0 0 $first-value-with-a-long-name rgba($second-value-with-a-long-name, 0.5);
    }
  } @else {
    .a {
      margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0;
    }
  }

  @each $name in $names {
    margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0 0;
  }

  margin: $first-value-with-a-long-name $second-value-with-a-long-name $third-value 0 0 0 0;
}
";

#[test]
fn a_long_value_in_a_control_directive_breaks_at_every_space() {
    assert_matches_prettier("values.scss", VALUES);
}

const SOURCE: &str = r#"@each $name, $value in $list {
  .a {
    transition: background-color $duration-of-transition $ease-of-transition, border-color $duration $ease;
    padding: calc($spacing-vertical-large + $border-width-large) calc($spacing-horizontal-large + $border-width-large) $spacing;
    margin: $a-very-long-variable-name + $another-very-long-variable-name - $a-third-very-long-variable-name;
    font: $a $b $c;
  }
}
@if $enabled {
  .b {
    grid-template-areas: "header header header" "navigation content aside" "footer footer footer aside";
    @media (min-width: 1px) {
      will-change: aaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb ccccccccccccccccc ddd;
    }
    will-change: aaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb ccccccccccccccccc ddd;
  }
} @else {
  $value: aaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb ccccccccccccccccc ddd;
}
@include mixin {
  will-change: aaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb ccccccccccccccccc ddd;
}
"#;

const OPERATIONS: &str = "@if $orientation == 'landscape' and (index($portraitOnlyDevices, $device) or ($extension == svg and not index($nativeLandscape, $device))) {
  a {
    b: c;
  }
}

@if ($orientation == 'landscape' and $portraitOnlyDevices == 1 or index($portraitOnlyDevices, $device)) {
  a {
    b: c;
  }
}

@if index($portraitOnlyDevices, $device + $offset * 2, $anotherArgument == 1 and $orientation == 2) {
  a {
    b: c;
  }
}

@if ($a)==($b) or (($a)==($b)) {
  a {
    b: c;
  }
}

@while ($orientationOfTheDevice + $portraitOnlyDevices * 2 - $anotherArgument) > $aVeryLongMaximum {
  a {
    b: c;
  }
}
";

#[test]
fn long_values_inside_control_directives_go_one_per_line() {
    assert_matches_prettier("input.scss", SOURCE);
}

#[test]
fn operations_break_after_the_words_between_them() {
    assert_matches_prettier("input.scss", OPERATIONS);
}

const OPERANDS: [&str; 12] = [
    "$a", "2", "3px", "f($a)", "\"s\"", "($a)", "#{$a}", "m.$a", "red", "#fff", "-$a", "-2",
];

fn operations() -> String {
    let mut lines = Vec::new();
    for operator in ["+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">="] {
        for left in ["$x", "2", "f($x)", "\"t\"", "($x)", "#{$x}"] {
            for right in OPERANDS {
                for (before, after) in [("", ""), (" ", ""), ("", " "), (" ", " ")] {
                    let is_glued = before.is_empty() && after.is_empty();
                    let is_refused =
                        operator == "-" && right.starts_with('m') || operator == "%" && left == "2";
                    let splits_the_call = left == "2"
                        && right.starts_with('f')
                        && matches!(operator, "==" | "<" | "<=");
                    let differs_from_prettier = operator == "+"
                        && after.is_empty()
                        && right.starts_with("#{")
                        && !left.starts_with("#{");
                    if !differs_from_prettier && !(is_glued && (is_refused || splits_the_call)) {
                        lines.push(format!("    a: {left}{before}{operator}{after}{right};\n"));
                    }
                }
            }
        }
    }
    lines.concat()
}

#[test]
fn an_operator_is_spaced_the_same_inside_and_outside_of_a_directive() {
    let values = operations();
    for (open, close) in [
        (".m {\n  .n {\n", "  }\n}\n"),
        ("@each $k, $v in $m {\n  .n {\n", "  }\n}\n"),
        ("@if $enabled {\n  .n {\n", "  }\n}\n"),
    ] {
        assert_matches_prettier("input.scss", &format!("{open}{values}{close}"));
    }
}

#[test]
fn glued_operators_in_a_directive_block_get_their_spaces() {
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let source = "@each $k, $v in $m { .m { margin: $v*2 $k+1; } }\n@while $i>0 { .m { width: 10px*$i; } $i: $i*2-1; }\n";
    let expected = "@each $k, $v in $m {\n  .m {\n    margin: $v * 2 $k + 1;\n  }\n}\n@while $i>0 {\n  .m {\n    width: 10px * $i;\n  }\n  $i: $i * 2-1;\n}\n";
    for text in [source, expected] {
        let output = format_stdin(&rasp, &["fmt"], "input.scss", text);
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}
