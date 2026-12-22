#![cfg(feature = "js")]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const INPUTS: &[(&str, &str)] = &[
    (
        "css",
        include_str!("fixtures/css-comment-positions/css.txt"),
    ),
    (
        "scss",
        include_str!("fixtures/css-comment-positions/scss.txt"),
    ),
    (
        "less",
        include_str!("fixtures/css-comment-positions/less.txt"),
    ),
];
const PAIRS: &[(&str, &str)] = &[
    ("css", "a |{ |b|: |1px |2px|, |3px |!important|; |}|"),
    (
        "css",
        "@supports |(|display|: |grid|) |{ |a |{ |b|: |c|; |} |}|",
    ),
    ("scss", "$map|: |(|a|: |1|, |b|: |2|)|;|"),
    ("scss", "$list|: |1px |2px|, |3px |4px|;|"),
    ("scss", "@use |\"lib\" |with |(|$a|: |1px|, |$b|: |red|)|;|"),
    ("scss", "a |{ |@include |foo(|$a|, |$b|)|; |}|"),
    ("less", "@a|: |1px |2px|, |3px|;|"),
    ("less", "@b|: |@a[|@c|]|;|"),
    ("less", "a |{ |.m(|1px|; |2px|)|; |c|: |d|; |}|"),
];
const AS_PRETTIER: char = '|';
const OUR_LAYOUT: char = '¦';
const PRETTIER_RUNS: usize = 4;

struct Case {
    file: String,
    source: String,
    code: String,
    comment: &'static str,
    position: String,
    mark: char,
}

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

fn cases(language: &str, inputs: &str) -> Vec<Case> {
    let mut comments = vec![(" /* c */ ", "/* c */"), ("\n/* c */\n", "/* c */")];
    if language != "css" {
        comments.push((" // c\n", "// c"));
    }
    let mut cases = Vec::new();
    for (line, input) in inputs.lines().enumerate() {
        let parts: Vec<&str> = input.split([AS_PRETTIER, OUR_LAYOUT]).collect();
        let marks = input
            .chars()
            .filter(|c| [AS_PRETTIER, OUR_LAYOUT].contains(c));
        for (at, mark) in marks.enumerate() {
            let before = parts[..=at].concat();
            let after = parts[at + 1..].concat();
            for (kind, (inserted, comment)) in comments.iter().enumerate() {
                cases.push(Case {
                    file: format!("{line}-{at}-{kind}.{language}"),
                    source: format!("{before}{inserted}{}\n", after.trim_start()),
                    code: parts.concat(),
                    comment,
                    position: format!("{language} line {}: {before}", line + 1),
                    mark,
                });
            }
        }
    }
    cases
}

fn write_all(root: &Path, cases: &[Case]) {
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for case in cases {
        std::fs::write(root.join(&case.file), &case.source).unwrap();
    }
}

fn read(root: &Path, case: &Case) -> String {
    std::fs::read_to_string(root.join(&case.file)).unwrap()
}

fn run(program: &Path, args: &[&str], root: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(root)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn tokens(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | ';'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn format_with_prettier(root: &Path, cases: &[Case]) -> Vec<Vec<String>> {
    let prettier = prettier();
    let mut texts: Vec<Vec<String>> = cases.iter().map(|_| Vec::new()).collect();
    let mut targets: Vec<usize> = (0..cases.len()).collect();
    for _ in 0..PRETTIER_RUNS {
        let output = run(&prettier, &["--write", "--log-level", "error", "."], root);
        let errors = String::from_utf8(output.stderr).unwrap();
        let refused: HashSet<&str> = errors
            .lines()
            .filter_map(|line| line.strip_prefix("[error] ")?.split(": ").next())
            .collect();
        targets.retain(|&case| {
            let text = read(root, &cases[case]);
            let is_new =
                !refused.contains(cases[case].file.as_str()) && texts[case].last() != Some(&text);
            if is_new {
                texts[case].push(text);
            } else {
                std::fs::remove_file(root.join(&cases[case].file)).unwrap();
            }
            is_new
        });
        if targets.is_empty() {
            break;
        }
    }
    texts
}

fn check(language: &str, inputs: &str) {
    let cases = cases(language, inputs);
    let ours = tempfile::tempdir().unwrap();
    let theirs = tempfile::tempdir().unwrap();
    write_all(ours.path(), &cases);
    write_all(theirs.path(), &cases);

    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let first = run(&rasp, &["fmt", "--no-cache"], ours.path());
    assert!(first.status.success(), "{first:?}");
    let formatted: Vec<String> = cases.iter().map(|case| read(ours.path(), case)).collect();
    let second = run(&rasp, &["fmt", "--no-cache", "--check"], ours.path());
    assert!(second.status.success(), "a second run changes {second:?}");
    let expected = format_with_prettier(theirs.path(), &cases);

    let mut failures = Vec::new();
    let mut compared = 0;
    let mut differing = Vec::new();
    for ((case, actual), expected) in cases.iter().zip(&formatted).zip(&expected) {
        if actual.matches(case.comment).count() != 1
            || tokens(&actual.replace(case.comment, "")) != tokens(&case.code)
        {
            failures.push(format!("{:?} lost code: {actual:?}", case.source));
        }
        if !expected.iter().any(|text| text.contains(case.comment)) {
            continue;
        }
        compared += 1;
        if expected.contains(actual) {
            continue;
        }
        differing.push(&case.position);
        if case.mark == AS_PRETTIER {
            failures.push(format!(
                "{:?}\n  prettier {:?}\n  rasp     {actual:?}",
                case.source, expected[0]
            ));
        }
    }
    for case in &cases {
        if case.mark == OUR_LAYOUT && !differing.contains(&&case.position) {
            failures.push(format!("{} matches prettier now", case.position));
        }
    }
    assert!(
        compared * 10 > cases.len() * 9,
        "prettier formatted {compared}"
    );
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_comment_between_any_two_tokens_of_css_stays_there() {
    check(INPUTS[0].0, INPUTS[0].1);
}

#[test]
fn a_comment_between_any_two_tokens_of_scss_stays_there() {
    check(INPUTS[1].0, INPUTS[1].1);
}

#[test]
fn a_comment_between_any_two_tokens_of_less_stays_there() {
    check(INPUTS[2].0, INPUTS[2].1);
}

#[test]
fn two_comments_stay_in_order() {
    let mut sources = Vec::new();
    for (language, input) in PAIRS {
        let kinds: &[&str] = if *language == "css" {
            &[" /* @ */ ", "\n/* @ */\n"]
        } else {
            &[" /* @ */ ", " // @\n", "\n// @\n"]
        };
        let parts: Vec<&str> = input.split(AS_PRETTIER).collect();
        for second in 1..parts.len() {
            for first in 1..=second {
                for one in kinds {
                    for two in kinds {
                        sources.push((
                            format!("{}.{language}", sources.len()),
                            format!(
                                "{}{}{}{}{}\n",
                                parts[..first].concat(),
                                one.replace('@', "one"),
                                parts[first..second].concat(),
                                two.replace('@', "two"),
                                parts[second..].concat()
                            ),
                        ));
                    }
                }
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (name, source) in &sources {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let rasp = PathBuf::from(env!("CARGO_BIN_EXE_rasp"));
    let first = run(&rasp, &["fmt", "--no-cache"], dir.path());
    assert!(first.status.success(), "{first:?}");
    for (name, source) in &sources {
        let text = std::fs::read_to_string(dir.path().join(name)).unwrap();
        let comments: Vec<&str> = text
            .split_whitespace()
            .filter(|word| matches!(*word, "one" | "two"))
            .collect();
        assert_eq!(comments, ["one", "two"], "{source:?} became {text:?}");
    }
    let second = run(&rasp, &["fmt", "--no-cache", "--check"], dir.path());
    assert!(second.status.success(), "a second run changes {second:?}");
}
