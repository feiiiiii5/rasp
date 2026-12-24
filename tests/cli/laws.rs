use std::collections::BTreeMap;

use crate::pairs::{combinations, each};
use crate::reports::{self, Finding};
use crate::sandbox::{Run, Sandbox, run};

const OLD: &str = "docs/old";
const SECOND: &str = "docs/s\u{e9}cond commit";
const STAGED: &str = "docs/st\u{e4}ged \u{2713}";
const RENAMED: &str = "docs/renamed to";
const BOTH: &str = "docs/both";
const EDITED: &str = "docs/edited";
const UNTRACKED: &str = "un tracked/na\u{ef}ve [id] #1 100%";
const PACKAGE_A: &str = "packages/a/notes";
const PACKAGE_B: &str = "packages/b/notes";
const PACKAGE_C: &str = "packages/c/notes";
const EVERY: [&str; 10] = [
    OLD, SECOND, STAGED, RENAMED, BOTH, EDITED, UNTRACKED, PACKAGE_A, PACKAGE_B, PACKAGE_C,
];

const RULES: &str =
    "[rules]\nno-em-dash = \"error\"\ninvisible-unicode = \"warn\"\ndebug-leftovers = \"off\"\n";
const GENTLE: &str =
    "[rules]\nno-em-dash = \"warn\"\ninvisible-unicode = \"off\"\ndebug-leftovers = \"off\"\n";

fn markdown(extra: &str) -> String {
    format!(
        "# Notes\n\nOne \u{2014} two.\nSay\u{200b} hi.\nT{}h word{extra}\n",
        'e'
    )
}

fn script(extra: &str) -> String {
    format!("debugger;\n{extra}")
}

fn python(extra: &str) -> String {
    format!("import os\n{extra}")
}

fn plant(repo: &Sandbox, stem: &str, extra: bool) {
    repo.write(
        &format!("{stem}.md"),
        markdown(if extra { " more" } else { "" }),
    );
    repo.write(
        &format!("{stem}.js"),
        script(if extra { "globalThis.more = 1;\n" } else { "" }),
    );
    repo.write(
        &format!("{stem}.py"),
        python(if extra { "\nMORE = 1\n" } else { "" }),
    );
}

fn torture() -> Sandbox {
    let repo = Sandbox::new(&[
        ("rasp.toml", RULES),
        ("gentle.toml", GENTLE),
        (
            "package.json",
            "{ \"name\": \"root\", \"private\": true, \"workspaces\": [\"packages/*\"] }\n",
        ),
        ("packages/a/package.json", "{ \"name\": \"a\" }\n"),
        (
            "packages/b/package.json",
            "{ \"name\": \"b\", \"dependencies\": { \"a\": \"workspace:*\" } }\n",
        ),
        ("packages/c/package.json", "{ \"name\": \"c\" }\n"),
    ]);
    for stem in [
        OLD,
        "docs/renamed from",
        BOTH,
        EDITED,
        PACKAGE_A,
        PACKAGE_B,
        PACKAGE_C,
    ] {
        plant(&repo, stem, false);
    }
    repo.git(&["init", "-q"]);
    repo.commit("first");
    plant(&repo, SECOND, false);
    repo.commit("second");
    plant(&repo, STAGED, false);
    for ext in ["md", "js", "py"] {
        let from = format!("docs/renamed from.{ext}");
        repo.git(&["mv", &from, &format!("{RENAMED}.{ext}")]);
    }
    plant(&repo, BOTH, true);
    repo.git(&["add", "-A"]);
    plant(&repo, BOTH, false);
    repo.write("docs/both.js", script("globalThis.again = 1;\n"));
    repo.write("docs/both.py", python("\nAGAIN = 1\n"));
    repo.write("docs/both.md", markdown(" again"));
    plant(&repo, EDITED, true);
    plant(&repo, PACKAGE_A, true);
    plant(&repo, UNTRACKED, false);
    repo
}

fn copy(from: &Sandbox) -> Sandbox {
    let to = Sandbox::new(&[]);
    let mut stack = vec![from.root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let target = to.root.join(path.strip_prefix(&from.root).unwrap());
            if path.is_dir() {
                std::fs::create_dir_all(target).unwrap();
                stack.push(path);
            } else {
                _ = std::fs::copy(&path, target).unwrap();
            }
        }
    }
    to
}

fn in_scope(scope: &[&str], stem: &str) -> bool {
    let staged = [STAGED, RENAMED, BOTH].contains(&stem);
    let changed = staged || [EDITED, UNTRACKED, PACKAGE_A].contains(&stem);
    match scope {
        [] => true,
        ["--staged"] | ["--affected", "--staged"] => staged,
        ["--changed" | "--changed=HEAD"]
        | ["--changed", "--staged"]
        | ["--affected=HEAD~1", "--changed"] => changed,
        ["--changed=HEAD~1"] => changed || stem == SECOND,
        ["--affected"] => changed || stem == PACKAGE_B,
        other => panic!("{other:?}"),
    }
}

fn under(paths: &[&str], stem: &str) -> bool {
    match paths {
        [] | ["."] => true,
        ["docs"] => stem.starts_with("docs/"),
        ["docs/both.md", "packages"] => stem == BOTH || stem.starts_with("packages/"),
        [other] => panic!("{other:?}"),
        several => panic!("{several:?}"),
    }
}

fn scopes() -> Vec<Vec<&'static str>> {
    vec![
        vec![],
        vec!["--staged"],
        vec!["--changed"],
        vec!["--changed=HEAD~1"],
        vec!["--changed", "--staged"],
        vec!["--affected"],
        vec!["--affected", "--staged"],
        vec!["--affected=HEAD~1", "--changed"],
    ]
}

fn from_docs(arg: &str) -> String {
    match arg {
        "docs" => ".".to_owned(),
        "." => "..".to_owned(),
        "docs/both.md" => "both.md".to_owned(),
        other => format!("../{other}"),
    }
}

#[track_caller]
fn findings(run: &Run, format: &str) -> Vec<Finding> {
    assert!(!run.stdout.contains('\u{1b}'), "colour in a pipe in {run}");
    match format {
        "json" => reports::json(run),
        "sarif" => reports::sarif(run),
        "gitlab" => reports::gitlab(run),
        "junit" => reports::junit(run),
        "github" => reports::github(run),
        "compact" => reports::compact(run),
        other => panic!("{other}"),
    }
}

fn counted(found: &[Finding]) -> String {
    let errors = found.iter().filter(|finding| finding.error).count();
    let warnings = found.len() - errors;
    if found.is_empty() {
        return "no problems".to_owned();
    }
    let plural =
        |count: usize, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
    format!(
        "{} and {} in",
        plural(errors, "error"),
        plural(warnings, "warning")
    )
}

fn check_findings(row: &[Vec<&'static str>], stem: &str) -> Vec<Finding> {
    let [_, scope, _, rules, config, _, _, paths, _] = row else {
        panic!("{row:?}")
    };
    if !in_scope(scope, stem) || !under(paths, stem) {
        return Vec::new();
    }
    let gentle = !config.is_empty();
    let wanted = |rule: &str| rules.is_empty() || rules.contains(&rule);
    let mut found = Vec::new();
    if wanted("no-em-dash") {
        found.push(("no-em-dash", 3, !gentle));
    }
    if wanted("invisible-unicode") && !(gentle && rules.is_empty()) {
        found.push(("invisible-unicode", 4, gentle));
    }
    found
        .into_iter()
        .map(|(rule, line, error)| Finding {
            path: format!("{stem}.md"),
            line,
            error,
            rule: rule.to_owned(),
        })
        .collect()
}

fn spell_findings(row: &[Vec<&'static str>], stem: &str) -> Vec<Finding> {
    let [_, scope, _, _, _, _, _, paths, _] = row else {
        panic!("{row:?}")
    };
    if !in_scope(scope, stem) || !under(paths, stem) {
        return Vec::new();
    }
    vec![Finding {
        path: format!("{stem}.md"),
        line: 5,
        error: true,
        rule: "typos".to_owned(),
    }]
}

type Expected = fn(&[Vec<&'static str>], &str) -> Vec<Finding>;

fn args(command: &str, row: &[Vec<&'static str>]) -> Vec<String> {
    let nested = row.last().unwrap() == &["docs"];
    let mut args = vec![command.to_owned()];
    let scope_last = row.iter().enumerate().take(row.len() - 1);
    let (scope, others): (Vec<_>, Vec<_>) = scope_last.partition(|(at, _)| *at == 1);
    for (at, values) in others.into_iter().chain(scope) {
        for value in values {
            let is_path = at == 7 || (at == 4 && !value.starts_with('-'));
            args.push(if is_path && nested {
                from_docs(value)
            } else {
                (*value).to_owned()
            });
        }
    }
    args
}

fn obeys(command: &str, expected: Expected, row: &[Vec<&'static str>], pristine: &Sandbox) {
    let fork;
    let fixing = !row[2].is_empty();
    let repo = if fixing {
        fork = copy(pristine);
        &fork
    } else {
        pristine
    };
    let cwd = row.last().unwrap().first().copied().unwrap_or("");
    let args = args(command, row);
    let before = repo.files();
    let run = repo.rasp_in(cwd, &args);
    let after = repo.files();

    let mut wanted: Vec<Finding> = EVERY.iter().flat_map(|stem| expected(row, stem)).collect();
    wanted.sort();
    let found = wanted.clone();
    if fixing {
        wanted.clear();
    }
    let failing = wanted
        .iter()
        .any(|finding| finding.error || !row[5].is_empty());
    let run = run.exits(i32::from(failing));
    match row[0].last() {
        Some(format) if *format != "pretty" => {
            if *format == "compact" && !row[6].is_empty() {
                assert!(run.stdout.contains(&counted(&wanted)), "{run}");
            } else {
                assert_eq!(findings(&run, format), wanted, "{run}");
            }
        }
        _ => assert!(run.stdout.contains(&counted(&wanted)), "{run}"),
    }

    let touched: Vec<&String> = before
        .iter()
        .filter(|(path, bytes)| after.get(*path) != Some(*bytes))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(before.len(), after.len(), "files came or went in {run}");
    if fixing {
        let mut fixable: Vec<&String> = found.iter().map(|finding| &finding.path).collect();
        fixable.dedup();
        assert_eq!(touched, fixable, "the wrong files changed in {run}");
        drop(repo.rasp_in(cwd, &args).exits(0));
        assert_eq!(after, repo.files(), "a second fix changed files in {run}");
    } else {
        assert!(touched.is_empty(), "{touched:?} changed in {run}");
    }
}

fn torture_every_pair(command: &str, rules: Vec<Vec<&'static str>>, expected: Expected) {
    let pristine = torture();
    let rows = combinations(&[
        vec![
            vec![],
            vec!["--format", "pretty"],
            vec!["--format", "compact"],
            vec!["--format", "json"],
            vec!["--format", "sarif"],
            vec!["--format", "github"],
            vec!["--format", "junit"],
            vec!["--format", "gitlab"],
        ],
        scopes(),
        vec![vec![], vec!["--fix"]],
        rules,
        vec![vec![], vec!["--config", "gentle.toml"]],
        vec![vec![], vec!["--deny-warnings"]],
        vec![vec![], vec!["--quiet"]],
        vec![
            vec![],
            vec!["docs"],
            vec!["."],
            vec!["docs/both.md", "packages"],
        ],
        vec![vec![], vec!["docs"]],
    ]);
    each(&rows, |row| obeys(command, expected, row, &pristine));
}

#[test]
fn check_obeys_its_laws_for_every_pair_of_options() {
    torture_every_pair(
        "check",
        vec![
            vec![],
            vec!["--rule", "no-em-dash"],
            vec!["--rule", "invisible-unicode"],
            vec!["--rule", "no-em-dash", "--rule", "invisible-unicode"],
        ],
        check_findings,
    );
}

#[test]
fn spell_obeys_its_laws_for_every_pair_of_options() {
    torture_every_pair(
        "spell",
        vec![vec![], vec!["--rule", "typos"]],
        spell_findings,
    );
}

fn lint_findings(row: &[Vec<&'static str>], stem: &str) -> Vec<Finding> {
    let [_, scope, _, _, _, paths] = row else {
        panic!("{row:?}")
    };
    if !in_scope(scope, stem) || !under(paths, stem) || (stem == BOTH && paths.len() == 2) {
        return Vec::new();
    }
    vec![
        Finding {
            path: format!("{stem}.js"),
            line: 1,
            error: false,
            rule: "oxlint/eslint/no-debugger".to_owned(),
        },
        Finding {
            path: format!("{stem}.py"),
            line: 1,
            error: true,
            rule: "ruff/F401".to_owned(),
        },
    ]
}

#[test]
fn lint_obeys_its_laws_for_every_pair_of_options() {
    let pristine = torture();
    let rows = combinations(&[
        vec![
            vec![],
            vec!["--format", "json"],
            vec!["--output-format", "json"],
            vec!["--output-format=json-lines"],
            vec!["--format=sarif"],
            vec!["--format", "github"],
            vec!["--format", "junit"],
            vec!["--output-format", "gitlab"],
            vec!["--format", "unix"],
            vec!["--output-format", "concise"],
            vec!["--output-format", "pylint"],
            vec!["--output-format", "full"],
            vec!["--output-format", "grouped"],
            vec!["--format", "stylish"],
            vec!["--format", "default"],
        ],
        scopes(),
        vec![vec![], vec!["--deny-warnings"]],
        vec![vec![], vec!["--quiet"]],
        vec![vec![], vec!["--exit-zero"]],
        vec![
            vec![],
            vec!["docs"],
            vec!["."],
            vec!["docs/both.md", "packages"],
        ],
    ]);
    each(&rows, |row| {
        let args: Vec<&str> = std::iter::once("lint")
            .chain(row.iter().rev().flatten().copied())
            .collect();
        let before = pristine.files();
        let run = run(pristine.command(&args).env("RASP_NO_CACHE", "1"));
        assert_eq!(before, pristine.files(), "files changed in {run}");
        let mut wanted: Vec<Finding> = EVERY
            .iter()
            .flat_map(|stem| lint_findings(row, stem))
            .filter(|finding| finding.error || row[3].is_empty())
            .collect();
        wanted.sort();
        let denying = !row[2].is_empty();
        let failing = row[4].is_empty() && wanted.iter().any(|finding| finding.error || denying);
        let run = run.exits(i32::from(failing));
        let format = row[0]
            .last()
            .map_or("", |format| format.rsplit('=').next().unwrap_or(format));
        match format {
            "json" | "json-lines" => assert_eq!(reports::json(&run), wanted, "{run}"),
            "sarif" | "junit" | "gitlab" | "github" => {
                assert_eq!(findings(&run, format), wanted, "{run}");
            }
            "unix" | "concise" | "pylint" if row[3].is_empty() => {
                assert_eq!(reports::compact(&run), wanted, "{run}");
            }
            _ => assert!(run.stdout.contains(&counted(&wanted)), "{run}"),
        }
    });
}

#[test]
fn the_torture_repository_holds_every_state_git_knows() {
    let repo = torture();
    let status = repo.git_in(&repo.root, &["status", "--porcelain"]);
    let counts: BTreeMap<&str, usize> = status.lines().fold(BTreeMap::new(), |mut found, line| {
        *found.entry(line.get(..2).unwrap()).or_default() += 1;
        found
    });
    assert_eq!(
        counts,
        BTreeMap::from([(" M", 6), ("??", 1), ("A ", 3), ("MM", 3), ("R ", 3)]),
        "{status}"
    );
}
