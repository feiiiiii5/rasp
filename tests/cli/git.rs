use crate::reports::{self, Finding};
use crate::sandbox::{Run, Sandbox, run};

#[cfg(unix)]
fn link(target: &std::path::Path, path: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(target, path).is_ok()
}

#[cfg(windows)]
fn link(target: &std::path::Path, path: &std::path::Path) -> bool {
    std::os::windows::fs::symlink_file(target, path).is_ok()
}

const RULES: &str = "[rules]\nno-em-dash = \"error\"\n";
const BAD: &str = "One \u{2014} two.\n";

fn paths(run: Run) -> Vec<String> {
    let found: Vec<String> = reports::json(&run)
        .into_iter()
        .map(|Finding { path, .. }| path)
        .collect();
    drop(run.exits(i32::from(!found.is_empty())));
    found
}

fn check(repo: &Sandbox, args: &[&str]) -> Vec<String> {
    let args: Vec<&str> = ["check", "--format", "json"]
        .iter()
        .chain(args)
        .copied()
        .collect();
    paths(repo.rasp(&args))
}

#[test]
fn every_scoped_command_sees_files_whose_names_git_quotes() {
    let word = format!("T{}h", 'e');
    let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
    let names = ["café", "\u{65e5}\u{672c}\u{8a9e} \u{1f980}", "a b's [x]"];
    for name in names {
        repo.write(&format!("{name}/{name}.md"), format!("{BAD}{word}\n"));
        repo.write(&format!("{name}/{name}.js"), "debugger\n");
        repo.write(&format!("{name}/{name}.py"), "import os\n");
    }
    repo.git(&["add", "-A"]);
    for scope in ["--staged", "--changed"] {
        for (command, extension) in [("check", "md"), ("spell", "md"), ("lint", "js")] {
            let run = repo.rasp(&[command, scope, "--format", "json"]).exits(1);
            let found = reports::json(&run);
            for name in names {
                assert!(
                    found
                        .iter()
                        .any(|finding| finding.path == format!("{name}/{name}.{extension}")),
                    "{name}.{extension} is missing in {run}"
                );
            }
        }
        let mut run = repo.rasp(&["fmt", "--check", scope]).exits(1);
        for name in names {
            run = run.out(&format!("{name}/{name}.js"));
        }
    }
}

#[cfg(unix)]
#[test]
fn scoped_runs_see_names_with_newlines_quotes_and_backslashes() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
    let names = [
        "line\nbreak.md",
        "tab\there.md",
        "say \"hi\".md",
        r"back\slash.md",
    ];
    for name in names {
        repo.write(name, BAD);
    }
    repo.git(&["add", "-A"]);
    for scope in ["--staged", "--changed"] {
        assert_eq!(check(&repo, &[scope]).len(), names.len(), "{scope}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn scoped_runs_see_names_that_are_not_unicode() {
    use std::os::unix::ffi::OsStrExt as _;
    let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
    let name = std::ffi::OsStr::from_bytes(b"latin-\xe9.md");
    std::fs::write(repo.root.join(name), BAD).unwrap();
    repo.git(&["add", "-A"]);
    for scope in ["--staged", "--changed"] {
        assert_eq!(check(&repo, &[scope]).len(), 1, "{scope}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_python_file_whose_name_is_not_unicode_is_linted_and_formatted() {
    use std::os::unix::ffi::OsStrExt as _;
    let repo = Sandbox::repo(&[]);
    let odd = repo.root.join(std::ffi::OsStr::from_bytes(b"odd\xe9.py"));
    for path in [&odd, &repo.root.join("a.py")] {
        std::fs::write(path, "import os\nx = {  }\n").unwrap();
    }
    repo.write("a.js", "debugger;\n");
    repo.git(&["add", "-A"]);
    for scope in [&["--staged"][..], &["--changed"], &[]] {
        let args = [&["lint"], scope].concat();
        let run = repo.rasp(&args).exits(1).out("a.js");
        assert_eq!(run.stdout.matches("F401").count(), 2, "{run}");
        let args = [&["fmt", "--check"], scope].concat();
        drop(repo.rasp(&args).exits(1).out("2 files need formatting"));
    }
    drop(repo.rasp(&["fmt"]).exits(0));
    assert_eq!(std::fs::read(&odd).unwrap(), b"import os\n\nx = {}\n");
    drop(repo.rasp(&["fmt", "--check"]).exits(0));
    let fix = ["lint", "--fix", "--exit-non-zero-on-fix", "."];
    drop(repo.rasp(&fix).exits(1));
    assert_eq!(std::fs::read(&odd).unwrap(), b"\nx = {}\n");
}

#[test]
fn a_hook_that_changes_the_folder_calls_no_file_missing() {
    let repo = Sandbox::repo(&[
        ("rasp.toml", RULES),
        ("top.md", "Fine.\n"),
        ("app/a.md", "Fine.\n"),
    ]);
    repo.write("app/a.md", BAD);
    repo.write("top.md", BAD);
    repo.git(&["add", "-A"]);
    let scoped = |git: &std::path::Path, tree: Option<&str>| {
        let args = ["check", "--format", "json", "--staged"];
        let mut command = repo.command_in(&repo.path("app"), &args);
        _ = command.env("GIT_DIR", git);
        if let Some(tree) = tree {
            _ = command.env("GIT_WORK_TREE", tree);
        }
        run(&mut command)
    };
    let own = repo.path(".git");
    let both = ["app/a.md", "top.md"];
    assert_eq!(paths(scoped(&own, None)), both);
    assert_eq!(paths(scoped(&own, Some(".."))), both);
    let elsewhere = repo.home.join("dot");
    std::fs::rename(&own, &elsewhere).unwrap();
    assert_eq!(paths(scoped(&elsewhere, Some(".."))), both);
    assert_eq!(paths(scoped(&elsewhere, None)), both);
    let run = scoped(&elsewhere, Some("."))
        .exits(0)
        .err("GIT_DIR belongs to another folder");
    assert!(!run.stderr.contains("not on disk"), "{run}");
}

#[test]
fn a_hook_in_a_linked_worktree_knows_its_own_folder_from_a_submodule() {
    let common = [("index.js", "a;\n"), ("package.json", "{}\n")];
    let inner = Sandbox::repo(&common);
    let outer = Sandbox::repo(&common);
    let source = inner.root.to_str().unwrap();
    outer.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        source,
        "sub",
    ]);
    outer.commit("one");
    let tree = outer.home.join("tree");
    outer.git(&["worktree", "add", "-q", tree.to_str().unwrap()]);
    let git = |args: &[&str]| {
        let mut all = vec!["-c", "protocol.file.allow=always"];
        all.extend(args);
        outer.git_in(&tree, &all).trim().to_owned()
    };
    drop(git(&["submodule", "update", "-q", "--init"]));
    let dir = git(&["rev-parse", "--absolute-git-dir"]);
    std::fs::write(tree.join("new.js"), "b;\n").unwrap();
    drop(git(&["add", "new.js"]));
    let staged = |folder: &std::path::Path| {
        let mut command = outer.command_in(folder, &["check", "--staged"]);
        _ = command.env("GIT_DIR", &dir);
        run(&mut command)
    };
    drop(
        staged(&tree.join("sub"))
            .exits(0)
            .err("GIT_DIR belongs to another folder"),
    );
    drop(staged(&tree).exits(0));
    for gone in ["new.js", "index.js", "package.json"] {
        std::fs::remove_file(tree.join(gone)).unwrap();
    }
    drop(
        staged(&tree)
            .exits(2)
            .err("new.js is staged but not on disk"),
    );
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_nowhere_does_not_hide_the_other_files() {
    let repo = Sandbox::repo(&[("a.js", "debugger;\n")]);
    std::os::unix::fs::symlink("nowhere", repo.path("bad.js")).unwrap();
    drop(repo.rasp(&["lint", "bad.js", "a.js"]).exits(0).out("a.js"));
    repo.write("b.js", "debugger;\n");
    repo.git(&["add", "-A"]);
    std::fs::remove_file(repo.path("b.js")).unwrap();
    std::os::unix::fs::symlink("nowhere", repo.path("b.js")).unwrap();
    drop(
        repo.rasp(&["check", "--staged"])
            .exits(2)
            .err("b.js is staged as a file, but a link or a folder is in its place"),
    );
}

#[cfg(unix)]
#[test]
fn a_staged_file_below_a_folder_that_became_a_link_is_named() {
    let repo = Sandbox::repo(&[("kept.md", "a\n")]);
    repo.write("dir/a.md", BAD);
    repo.git(&["add", "-A"]);
    let away = repo.home.join("away");
    std::fs::rename(repo.path("dir"), &away).unwrap();
    std::os::unix::fs::symlink(&away, repo.path("dir")).unwrap();
    drop(
        repo.rasp(&["check", "--staged"])
            .exits(2)
            .err("a.md is staged as a file, but a link or a folder is in its place"),
    );
}

#[test]
fn a_missing_staged_file_is_an_error_when_git_reads_paths_literally() {
    let repo = Sandbox::repo(&[("kept.md", "a\n"), (".gitignore", "*.log\n")]);
    repo.write("gone.md", BAD);
    repo.git(&["add", "-A"]);
    std::fs::remove_file(repo.path("gone.md")).unwrap();
    let mut command = repo.command_in(&repo.root, &["check", "--staged"]);
    _ = command.env("GIT_LITERAL_PATHSPECS", "1");
    drop(
        run(&mut command)
            .exits(2)
            .err("gone.md is staged but not on disk"),
    );
}

#[test]
fn git_settings_that_change_its_output_do_not_change_what_is_checked() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("sub/old.md", BAD), ("kept.md", BAD)]);
    repo.git(&["mv", "sub/old.md", "sub/n\u{e9}w.md"]);
    repo.write("kept.md", format!("{BAD}more\n"));
    repo.git(&["add", "-A"]);
    for (key, value) in [
        ("core.quotePath", "true"),
        ("core.quotePath", "false"),
        ("diff.renames", "copies"),
        ("diff.renames", "false"),
        ("diff.relative", "true"),
        ("diff.noprefix", "true"),
        ("diff.external", "false"),
        ("diff.orderFile", "/dev/null"),
        ("color.ui", "always"),
        ("core.pager", "false"),
        ("status.short", "true"),
    ] {
        repo.git(&["config", key, value]);
        for scope in ["--staged", "--changed"] {
            assert_eq!(
                check(&repo, &[scope]),
                ["kept.md", "sub/n\u{e9}w.md"],
                "{key}={value} {scope}"
            );
        }
        repo.git(&["config", "--unset-all", key]);
    }
}

#[test]
fn a_linked_worktree_is_checked_on_its_own() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("main.md", BAD)]);
    let tree = repo.home.join("linked tree");
    drop(repo.git_in(
        &repo.root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            tree.to_str().unwrap(),
        ],
    ));
    repo.write("only-main.md", BAD);
    repo.git(&["add", "-A"]);
    std::fs::write(tree.join("only-side.md"), BAD).unwrap();
    drop(repo.git_in(&tree, &["add", "-A"]));
    for scope in ["--staged", "--changed"] {
        assert_eq!(check(&repo, &[scope]), ["only-main.md"], "{scope}");
        let side = run(&mut repo.command_in(&tree, &["check", "--format", "json", scope]));
        assert_eq!(paths(side), ["only-side.md"], "{scope}");
    }
    let every = run(&mut repo.command_in(&tree, &["check", "--format", "json"]));
    assert_eq!(paths(every), ["main.md", "only-side.md"]);
}

#[test]
fn a_submodule_is_its_own_repository() {
    let library = Sandbox::repo(&[("lib.md", BAD)]);
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("top.md", "Fine.\n")]);
    let url = library.root.to_str().unwrap().replace('\\', "/");
    repo.git(&["submodule", "add", "-q", &url, "vendor-lib"]);
    repo.commit("submodule");
    repo.write("vendor-lib/new.md", BAD);
    repo.write("top.md", BAD);
    assert_eq!(check(&repo, &["--changed"]), ["top.md"]);
    let inside = repo.rasp_in("vendor-lib", &["check", "--format", "json", "--changed"]);
    let inside = reports::json(&inside);
    assert!(
        inside
            .iter()
            .any(|finding| finding.path.ends_with("new.md")),
        "{inside:?}"
    );
    assert!(
        inside
            .iter()
            .all(|finding| !finding.path.ends_with("top.md")),
        "{inside:?}"
    );
}

#[test]
fn a_sparse_checkout_checks_only_what_is_on_disk() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("in/a.md", BAD), ("out/b.md", BAD)]);
    repo.git(&["sparse-checkout", "set", "in"]);
    assert!(!repo.path("out/b.md").exists());
    assert_eq!(check(&repo, &[]), ["in/a.md"]);
    repo.write("in/a.md", format!("{BAD}more\n"));
    repo.git(&["add", "-A"]);
    for scope in ["--staged", "--changed"] {
        assert_eq!(check(&repo, &[scope]), ["in/a.md"], "{scope}");
    }
}

#[test]
fn a_repository_without_a_commit_has_everything_changed() {
    let repo = Sandbox::new(&[("rasp.toml", RULES), ("a.md", BAD), ("b.md", BAD)]);
    repo.git(&["init", "-q"]);
    repo.git(&["add", "a.md"]);
    assert_eq!(check(&repo, &["--staged"]), ["a.md"]);
    assert_eq!(check(&repo, &["--changed"]), ["a.md", "b.md"]);
}

#[test]
fn scopes_outside_git_fail_and_plain_runs_do_not() {
    let plain = Sandbox::new(&[("rasp.toml", RULES), ("a.md", BAD), ("a.py", "x=1\n")]);
    assert_eq!(check(&plain, &[]), ["a.md"]);
    for command in ["check", "spell", "lint", "fmt"] {
        for scope in ["--staged", "--changed", "--changed=main"] {
            let run = plain.rasp(&[command, scope]).exits(2);
            drop(run.err("rasp: not inside a git repository"));
        }
    }
    assert_eq!(plain.read("a.py"), "x=1\n");
}

#[test]
fn an_unknown_revision_fails_with_the_reason_of_git() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("a.md", BAD), ("a.py", "x=1\n")]);
    for command in ["check", "spell", "lint", "fmt"] {
        let run = repo.rasp(&[command, "--changed=no-such-ref"]).exits(2);
        drop(run.err("no-such-ref"));
    }
}

#[test]
fn a_project_below_the_top_of_its_repository_only_sees_its_own_files() {
    let repo = Sandbox::repo(&[("app/rasp.toml", RULES), ("readme.md", "Fine.\n")]);
    repo.write("app/café.md", BAD);
    repo.write("other.md", BAD);
    repo.git(&["add", "-A"]);
    for scope in ["--staged", "--changed"] {
        let run = repo.rasp_in("app", &["check", "--format", "json", scope]);
        assert_eq!(paths(run), ["café.md"], "{scope}");
    }
}

#[test]
fn a_staged_file_that_is_gone_from_disk_is_not_reported_as_clean() {
    let repo = Sandbox::repo(&[
        ("app/rasp.toml", RULES),
        ("app/.gitattributes", "*.md -diff\n"),
    ]);
    repo.write("app/in/gone.md", BAD);
    repo.write("app/here.md", "Fine.\n");
    repo.git(&["add", "-A"]);
    let staged = |args: &[&str]| {
        let args: Vec<&str> = args.iter().copied().chain(["--staged"]).collect();
        repo.rasp_in("app", &args)
    };
    std::fs::remove_file(repo.path("app/in/gone.md")).unwrap();
    for reason in [
        "is staged but not on disk",
        "is staged as a file, but a link or a folder is in its place",
    ] {
        let skipped = format!("warning: skipped in/gone.md: it {reason}");
        drop(
            staged(&["check"])
                .exits(2)
                .err(&skipped)
                .err(&format!("in/gone.md {reason}")),
        );
        for command in ["spell", "fmt"] {
            drop(staged(&[command]).exits(0).err(&skipped));
        }
        std::fs::create_dir_all(repo.path("app/in/gone.md")).unwrap();
    }
    drop(repo.rasp_in("app", &["check"]).exits(0));
    drop(staged(&["check", "here.md"]).exits(0));
    repo.write("other/gone.md", BAD);
    repo.write("other/here.md", "Fine.\n");
    repo.git(&["add", "other"]);
    std::fs::remove_file(repo.path("other/gone.md")).unwrap();
    drop(
        staged(&["check", "../other"])
            .exits(2)
            .err("gone.md is staged but not on disk"),
    );
    repo.git(&["restore", "--staged", "app/in/gone.md"]);
    let run = staged(&["check"]).exits(0);
    assert!(!run.stderr.contains("skipped"), "{run}");
}

#[test]
fn a_staged_file_that_is_gone_fails_the_check_only_when_it_would_be_checked() {
    let cases: [(&str, &str, bool); 19] = [
        ("local/a.md", "", false),
        ("dot/a.md", "", false),
        ("env/a.md", "", false),
        ("wide.txt", "", false),
        ("above/a.md", "", false),
        ("higher/a.md", "", false),
        ("dist/o.js", "", false),
        ("app/node_modules/x/i.js", "", false),
        ("vendor/y/a.js", "", false),
        ("gen/a.md", "", false),
        ("app/gen/a.md", "", false),
        ("mine/a.md", "", false),
        ("a.min.js", "", true),
        ("package-lock.json", "", true),
        (
            "img/a.png",
            "version https://git-lfs.github.com/spec/v1\n",
            true,
        ),
        ("data/a.txt", "a\0b", false),
        (
            "data/lfs.csv",
            "version https://git-lfs.github.com/spec/v1\n",
            false,
        ),
        ("old/a.md", "", true),
        ("app/link.md", "", true),
    ];
    let rules = format!("[files]\nexclude = [\"old/**\"]\n{RULES}");
    for (file, text, silent) in cases {
        let repo = Sandbox::repo(&[("rasp.toml", &rules), ("app/a.md", "Fine.\n")]);
        if file == "app/link.md" {
            if !link(&repo.path("app/a.md"), &repo.path(file)) {
                continue;
            }
        } else {
            repo.write(file, if text.is_empty() { BAD } else { text });
        }
        repo.write("app/a.md", BAD);
        repo.git(&["add", "-A"]);
        repo.write(".raspignore", "gen/\n");
        repo.write("mine/.gitignore", "*\n");
        repo.write(".ignore", "dot/\n");
        repo.write(".git/info/exclude", "local/\n");
        repo.write("env/pyvenv.cfg", "home = x\n");
        repo.write("env/bin/python", "");
        repo.write(
            ".gitattributes",
            "*.csv filter=lfs\nwide.txt working-tree-encoding=UTF-16LE\n",
        );
        repo.write("../.raspignore", "above/\n");
        repo.write("../.gitignore", "higher/\n");
        std::fs::remove_file(repo.path(file)).unwrap();
        let run = repo.rasp(&["check", "--staged"]).exits(1);
        let named = run
            .stderr
            .contains(&format!("skipped {file}: it is staged"));
        assert_eq!(named, !silent, "{file}: {run}");
        drop(run.out("app/a.md"));
    }
}

#[test]
fn each_command_names_only_the_missing_files_it_would_read() {
    let repo = Sandbox::repo(&[("here.js", "export const here = 1;\n")]);
    for file in ["gone.js", "gone.css", "gone.txt", "gone.ipynb"] {
        repo.write(file, "x\n");
    }
    repo.git(&["add", "-A"]);
    for file in ["gone.js", "gone.css", "gone.txt", "gone.ipynb"] {
        std::fs::remove_file(repo.path(file)).unwrap();
    }
    for args in [
        &["lint", "--staged", "gone.js", "here.js"][..],
        &["lint", "--staged", "gone.js"],
        &["lint", "--exit-zero", "gone.js"],
        &["lint", "--exit-zero", "--type-aware", "gone.js"],
        &["lint", "here.js", "gone.js", "--output-format", "json"],
        &["fmt", "--staged", "gone.js", "here.js"],
        &["check", "--staged", "gone.js", "here.js"],
    ] {
        drop(repo.rasp(args).exits(2).err("no such path").err("gone.js"));
    }
    drop(
        repo.rasp(&["lint", "gone.js"])
            .exits(1)
            .out("No files found"),
    );
    for option in ["--no-error-on-unmatched-pattern", "--print-config"] {
        drop(repo.rasp(&["lint", option, "gone.js"]).exits(0));
    }
    for (args, expected) in [
        (&["lint", "--staged"][..], &["gone.ipynb", "gone.js"][..]),
        (
            &["lint", "--staged", "-f", "json"],
            &["gone.ipynb", "gone.js"],
        ),
        (
            &["lint", "--staged", "--format", "unix"],
            &["gone.ipynb", "gone.js"],
        ),
        (&["lint", "--staged", "here.js"], &[]),
        (
            &["fmt", "--check", "--staged"],
            &["gone.css", "gone.ipynb", "gone.js"],
        ),
        (
            &["spell", "--staged"],
            &["gone.css", "gone.ipynb", "gone.js", "gone.txt"],
        ),
    ] {
        let run = repo.rasp(args).exits(0);
        let mut named: Vec<&str> = run
            .stderr
            .lines()
            .filter_map(|line| line.strip_prefix("warning: skipped ")?.split_once(':'))
            .map(|(file, _)| file)
            .collect();
        named.sort_unstable();
        assert_eq!(named, expected, "{run}");
    }
}

#[cfg(unix)]
#[test]
fn a_missing_file_named_like_a_stage_of_the_index_is_still_itself() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("a.md", "Fine.\n")]);
    repo.write("0:a.md", b"\0");
    repo.write("1:a.md", BAD);
    repo.git(&["add", "-A"]);
    std::fs::remove_file(repo.path("0:a.md")).unwrap();
    drop(
        repo.rasp(&["check", "--staged", "0:a.md", "a.md"])
            .exits(2)
            .err("no such path"),
    );
    std::fs::remove_file(repo.path("1:a.md")).unwrap();
    drop(
        repo.rasp(&["check", "--staged"])
            .exits(2)
            .err("skipped 0:a.md")
            .err("1:a.md is staged but not on disk"),
    );
    for (rule, code) in [("", 2), ("*c.md\n", 0)] {
        let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
        repo.write(":!c.md", BAD);
        repo.git(&["add", "-A"]);
        repo.write(".git/info/exclude", rule);
        std::fs::remove_file(repo.path(":!c.md")).unwrap();
        let run = repo.rasp(&["check", "--staged"]).exits(code);
        assert!(!run.stderr.contains("fatal"), "{run}");
    }
}

#[test]
fn git_variables_relative_to_the_folder_keep_their_meaning() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("app/a.md", "Fine.\n")]);
    repo.write("app/a.md", BAD);
    repo.git(&["add", "-A"]);
    let args = ["check", "--format", "json", "--staged"];
    let run = run(repo
        .command_in(&repo.path("app"), &args)
        .env("GIT_DIR", "../.git")
        .env("GIT_INDEX_FILE", ".git/index"));
    assert_eq!(paths(run), ["app/a.md"]);
}

#[test]
fn a_repository_git_refuses_to_read_is_not_called_missing() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
    repo.write(".git/config", "[core\n");
    let run = repo.rasp(&["check", "--staged"]).exits(2).err("config");
    assert!(!run.stderr.contains("not inside a git repository"), "{run}");
    drop(repo.rasp(&["hooks", "install"]).exits(2).err("config"));
    let none = Sandbox::new(&[("rasp.toml", RULES)]);
    drop(
        none.rasp(&["check", "--staged"])
            .exits(2)
            .err("not inside a git repository"),
    );
}

#[test]
fn a_merge_that_stages_files_outside_a_sparse_checkout_can_be_committed() {
    let repo = Sandbox::repo(&[
        ("rasp.toml", RULES),
        ("in/a.md", "Fine.\n"),
        ("out/b.md", "Fine.\n"),
    ]);
    repo.git(&["branch", "main-line"]);
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("out/b.md", "Changed.\n");
    repo.commit("outside");
    repo.git(&["checkout", "-q", "main-line"]);
    repo.write("in/a.md", "Also changed.\n");
    repo.commit("inside");
    repo.git(&["sparse-checkout", "set", "in"]);
    repo.git(&["merge", "-q", "--no-commit", "--no-ff", "feature"]);
    assert!(!repo.path("out/b.md").exists());
    drop(
        repo.rasp(&["check", "--staged"])
            .exits(0)
            .err("skipped out/b.md: it is staged but not on disk"),
    );
    repo.git(&["commit", "-q", "-m", "merge"]);
}

#[test]
fn a_missing_git_is_named_as_the_problem() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES)]);
    let run = run(repo.command(&["check", "--staged"]).env("PATH", "")).exits(2);
    drop(run.err("cannot run git"));
}

#[test]
fn a_file_moved_between_packages_affects_both() {
    let package = |name: &str| format!("{{ \"name\": \"{name}\" }}\n");
    let repo = Sandbox::repo(&[
        ("rasp.toml", RULES),
        ("package.json", "{ \"workspaces\": [\"packages/*\"] }\n"),
        ("packages/a/package.json", &package("a")),
        ("packages/b/package.json", &package("b")),
        ("packages/c/package.json", &package("c")),
        ("packages/a/moved.md", BAD),
        ("packages/a/stays.md", BAD),
        ("packages/a/.storybook/hidden.md", BAD),
        ("packages/a/mine.md", BAD),
        ("packages/c/forced.md", BAD),
        ("packages/b/other.md", BAD),
    ]);
    repo.git(&["mv", "packages/a/moved.md", "packages/c/moved.md"]);
    repo.write("packages/c/.gitignore", "forced.md\n");
    repo.write("packages/c/forced.md", format!("{BAD}{BAD}"));
    std::fs::write(repo.home.join("ignore"), "mine.md\n").unwrap();
    repo.git(&["config", "core.excludesFile", "../home/ignore"]);
    assert_eq!(
        check(&repo, &["--affected"]),
        [
            "packages/a/.storybook/hidden.md",
            "packages/a/mine.md",
            "packages/a/stays.md",
            "packages/c/moved.md"
        ]
    );
    for scope in ["--changed=HEAD", "--affected=HEAD"] {
        let forced = "packages/c/forced.md";
        assert_eq!(check(&repo, &[scope, forced]), [forced, forced], "{scope}");
    }
}

#[test]
fn exit_zero_forgives_findings_but_not_a_linter_that_could_not_run() {
    let repo = Sandbox::repo(&[("a.js", "debugger;\n"), ("b.py", "import os\n")]);
    for paths in [&["a.js"][..], &["b.py"], &["."]] {
        let args = |exit_zero: &'static str| -> Vec<&str> {
            ["lint", exit_zero].iter().chain(paths).copied().collect()
        };
        drop(repo.rasp(&args("--exit-zero")).exits(0));
    }
    repo.write(".oxlintrc.json", "{ \"rules\": {");
    drop(repo.rasp(&["lint", "a.js"]).exits(2));
    for paths in [&["a.js"][..], &["."]] {
        for format in ["default", "json"] {
            let mut args = vec!["lint", "--exit-zero"];
            if format == "json" {
                args.extend(["--output-format", "json"]);
            }
            args.extend(paths);
            drop(repo.rasp(&args).exits(2));
        }
    }
}

#[test]
fn a_hook_in_a_linked_worktree_checks_a_project_below_its_top() {
    let repo = Sandbox::repo(&[("app/rasp.toml", RULES), ("app/a.md", "Fine.\n")]);
    repo.git(&["worktree", "add", "-q", "linked", "-b", "other"]);
    repo.write("linked/app/a.md", BAD);
    repo.write("linked/app/b.md", BAD);
    drop(repo.git_in(&repo.path("linked"), &["add", "app/a.md"]));
    for scope in ["--staged", "--changed"] {
        let args = ["check", "--format", "json", scope];
        let run = run(repo
            .command_in(&repo.path("linked/app"), &args)
            .env("GIT_DIR", repo.path(".git/worktrees/linked")));
        let expected = if scope == "--staged" {
            vec!["a.md"]
        } else {
            vec!["a.md", "b.md"]
        };
        assert_eq!(paths(run), expected, "{scope}");
    }
}

#[test]
fn files_a_conflict_or_the_user_took_off_the_disk_do_not_block_a_staged_run() {
    let repo = Sandbox::repo(&[("rasp.toml", RULES), ("a.md", "Fine.\n"), ("b.md", "Ok.\n")]);
    repo.git(&["branch", "main-line"]);
    repo.git(&["checkout", "-q", "-b", "theirs"]);
    repo.git(&["mv", "a.md", "theirs.md"]);
    repo.commit("theirs");
    repo.git(&["checkout", "-q", "main-line"]);
    repo.git(&["mv", "a.md", "ours.md"]);
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "-q", "theirs"]));
    drop(repo.rasp(&["check", "--staged"]).exits(0));
    repo.git(&["merge", "--abort"]);
    repo.write("b.md", "Hidden.\n");
    repo.git(&["add", "b.md"]);
    repo.git(&["update-index", "--assume-unchanged", "b.md"]);
    std::fs::remove_file(repo.path("b.md")).unwrap();
    drop(repo.rasp(&["check", "--staged"]).exits(0));
}

#[test]
fn a_reference_that_looks_like_an_option_never_reaches_git() {
    let repo = Sandbox::repo(&[
        ("rasp.toml", RULES),
        ("package.json", "{ \"workspaces\": [\"packages/*\"] }\n"),
        ("packages/a/package.json", "{ \"name\": \"a\" }\n"),
        ("packages/a/a.md", "Fine.\n"),
    ]);
    repo.write("packages/a/a.md", BAD);
    for scope in ["--changed", "--affected"] {
        for option in ["--output=made", "--quiet", "--stat", "-R"] {
            let run = repo.rasp(&["check", &format!("{scope}={option}")]).exits(2);
            drop(run.err("is not a git revision"));
        }
        assert!(!repo.path("made").exists(), "{scope}");
    }
}
