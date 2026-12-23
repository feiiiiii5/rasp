#![cfg(feature = "js")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SOURCE: &str = r#"$a1: "-"+ $b;
$a2: "-" +$b;
$a3: "-"+$b;
$a4: "-"+"a";
$a5: "-"+ "a";
$a6: "-" +"a";
$a7: $b+"a";
$a8: $b+ "a";
$a9: $b +"a";
$b1: "a"+$b+"c";
$b2: "a"+f($b)+"c";
$b3: "a"+ f($b) +"c";
$b4: 1+ $b;
$b5: 1 +$b;
$b6: 1+$b;
$b7: "a"- $b;
$b8: "a" -$b;
$c1: "a"+1;
$c2: 1+"a";
$c3: a+"b";
$c4: "a"+b;
$c5: "a" +b;
$c6: ("a"+$b);
$c7: f("a"+$b, "a" +$b);
.a { b: "a"+$b; c: "a" +$b; d: f("a"+ $b); width: calc(1px+$b); e: "a"+$b "c"; }
@if $a == "a"+$b { a { b: c; } }
@include x("a"+$b, $c: "a" +$b);
@if $a+1 == $c and "a" +$b == $d {
  a {
    b: c;
  }
}
@else if f($a)+$b == 2 {
  a {
    b: c;
  }
}
"#;

const COMPARISONS: &str = r#"$a: if($v =="l", 1, 2);
$b: if($v=='l', 1, 2);
$c: if($v !='l' and $w=='m', 1, 2);
$d: if('l'==$v, 1, 2);
$e: if('l'== 'm', 1, 2);
$f: if(nth($v, 1)=='l', 1, 2);
$g: if(nth($v, 1)==1, 1, 2);
$h: if(($v)==1, 1, 2);
$i: if($v==$w, 1, 2);
$j: if($v==f($w), 1, 2);
$k: f($v =='l');
$l: $v>='l';

@if $v =='l' {
  a {
    b: c;
  }
} @else if f($v)==1 or $w=='m' {
  a {
    b: $v =='l';
  }
}

@while nth($v, 1)!='l' {
  a {
    b: c;
  }
}
"#;

const PARENTHESES: &str = r#"$y: ($a) -($b);
$y: ($a)- ($b);
$y: 2-$b;
$y: 2px -$b;
$y: f($a)-$b;
$y: f($a)-2;
$y: f($a)-2px;
$y: f($a)-(2);
$y: $a -f($b);
$y: $a - f($b);
$y: f($a) -f($b);
$y: "a"-"b";
$y: (2-$b)*3;
$y: ($a - $b)-($c - $d);
$y: ($a)-($b)-($c);
$y: ($a)+($b)+($c);
$y: ($a)+($b)*2;
$y: 2*($b)-($c);
$y: 2*($b)+($c);
$y: 2*($b)-1;
$y: 2+3-4;
$y: ($a)%($b);
$y: ($a)==($b);
$y: ($a)-#{$b};
$y: #{$a}-($b);
$y: f($a)+m.$b;
$y: -($a)-($b);
$y: 100%-($a);
$y: 100%-$a;
$y: $a+(-$b);
$y: ($a)-(-$b);
$y: ($a)+($b);
$y: ($a)-($b);
$y: ($a)+$b;
$y: ($a)-$b;
$y: ($a)+2;
$y: ($a) +($b);
$y: ($a)+ ($b);
$y: 2px+($b);
$y: 2+($b);
$y: "a"+($b);
$y: ($a)+"b";
$y: (($a*299)+($b*587)+($c*114))/1000;
a {
  width: ($a*2)+($b*3);
  margin: f(($a)-($b), ($a)+($b));
}
"#;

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

fn format_stdin(program: &Path, prefix: &[&str], name: &str, text: &str) -> Output {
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
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("{error}"))
}

fn assert_matches_prettier(name: &str, text: &str) {
    let prettier = prettier();
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let expected = format_stdin(&prettier, &[], name, text);
    assert_eq!(
        expected.status.code(),
        Some(0),
        "prettier refused {name}: {}",
        String::from_utf8_lossy(&expected.stderr)
    );
    let actual = format_stdin(&rasp, &["fmt"], name, text);
    assert_eq!(
        actual.status.code(),
        Some(0),
        "rasp refused {name}: {}",
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        String::from_utf8_lossy(&expected.stdout)
    );
}

#[test]
fn plus_next_to_a_word_or_call_is_spaced_on_both_sides() {
    assert_matches_prettier("input.scss", SOURCE);
}

#[test]
fn a_comparison_with_a_string_is_spaced_from_it() {
    assert_matches_prettier("input.scss", COMPARISONS);
}

#[test]
fn signs_next_to_parentheses_match_prettier() {
    assert_matches_prettier("input.scss", PARENTHESES);
}

#[test]
fn a_plus_before_an_interpolation_is_spaced_on_both_sides() {
    let source = "a{b:$a+#{$k};c:\"(\"+#{$k}+\")\";d:f(1px+#{$k});e:#{$a}+#{$k};f:$a-#{$k};}\n";
    let expected = "a {\n  b: $a + #{$k};\n  c: \"(\" + #{$k}+ \")\";\n  d: f(1px + #{$k});\n  e: #{$a}+#{$k};\n  f: $a-#{$k};\n}\n";
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for text in [source, expected] {
        let output = format_stdin(&rasp, &["fmt"], "input.scss", text);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn a_negated_supports_condition_keeps_its_closing_parentheses_together() {
    let source = "@supports (not ((grid-template-columns: subgrid) and (grid-template-rows: subgrid) and (gap: 1px))) {\n  a {\n    b: c;\n  }\n}\n";
    let expected = "@supports (not (\n  (grid-template-columns: subgrid) and (grid-template-rows: subgrid) and\n    (gap: 1px)\n)) {\n  a {\n    b: c;\n  }\n}\n";
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    for text in [source, expected] {
        let output = format_stdin(&rasp, &["fmt"], "input.scss", text);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}

#[test]
fn a_plus_in_an_address_stays_as_written() {
    let source = "a {\n  b: url(a+#{$b});\n  c: url(img/a+#{$b}.png);\n  d: url(a + #{$b});\n  e: url(https://a.b/css?family=Open+Sans:#{$b});\n  f: url(/a/#{$b}/c+d.png);\n}\n";
    assert_matches_prettier("input.scss", source);
}

#[test]
fn a_plus_after_an_interpolation_that_can_be_empty_stays_glued() {
    let source = "a:nth-child(#{$b}+3) {\n  b: c;\n}\na:nth-child(#{$b}+3n) {\n  b: c;\n}\n";
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let output = format_stdin(&rasp, &["fmt"], "input.scss", source);
    assert_eq!(String::from_utf8_lossy(&output.stdout), source);
}
