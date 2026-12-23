use std::path::{Path, PathBuf};
use std::process::Command;

fn mago() -> bool {
    let found = std::env::var_os("RASP_PARITY_MAGO").is_some();
    assert!(
        found || std::env::var_os("CI").is_none(),
        "RASP_PARITY_MAGO must point at the official mago in CI"
    );
    found
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn fix(root: &Path) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["lint", "--fix", "."])
        .current_dir(root)
        .env_remove("RASP_MAGO")
        .env_remove("MAGO_PHP_VERSION")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixed(name: &str, source: &str) -> String {
    let (_dir, root) = project(&[(name, source)]);
    fix(&root);
    std::fs::read_to_string(root.join(name)).unwrap()
}

#[test]
fn a_fix_that_can_change_what_the_program_does_is_not_applied() {
    if !mago() {
        return;
    }
    for source in [
        "<?php\nfunction load() {\n    static $cache;\n    if ($cache) {\n        return $cache;\n    }\n    $cache = compute();\n    return $cache;\n}\n",
        "<?php\nfunction fill(&$out) {\n    $out = compute();\n    return $out;\n}\n",
        "<?php\nclass Provider {\n    function boot() {\n        Guard::macro('name', function () {\n            return 'x';\n        });\n    }\n}\n",
        "<?php\necho \"$\" . \"name\";\n",
        "<?php\nfunction one() {\n    return/**/1;\n}\n",
        "<?php\ndefine('SELF', 'index.php');\necho SELF;\n",
        "<?php\nfunction all() {\n    yield from [1];\n    yield from [2];\n}\n",
        "<?php\nfunction none() {\n    if (false) {\n        yield 1;\n    }\n}\n",
        "<?php\nforeach ($all as $one) {\n    if ($one < 2.0) {\n        first($one);\n        second($one);\n    }\n}\n",
        "<?php\n$list[next($keys)] = $list[next($keys)] + 1;\n",
        "<?php\necho $user?->{$user->key()} ?? 'none';\n",
        "<?php\nfinal class Post {\n    use HasName;\n    protected $name = 'x';\n}\n",
        "<?if ($user) { ?>\n<b><?$name = 1?></b>\n<?}?>\n",
    ] {
        assert_eq!(fixed("a.php", source), source);
    }
}

#[test]
fn the_other_fixes_are_applied() {
    if !mago() {
        return;
    }
    assert_eq!(
        fixed(
            "a.php",
            "<?php\n$list = array(1, 2);\n$text = \"${name} $list[key]\";;\n"
        ),
        "<?php\n$list = [1, 2];\n$text = \"{$name} {$list['key']}\";\n"
    );
}

#[test]
fn a_rule_that_the_project_turned_off_is_not_fixed() {
    if !mago() {
        return;
    }
    let (_dir, root) = project(&[
        (
            "mago.toml",
            "[linter.rules]\narray-style = { enabled = false }\n",
        ),
        ("a.php", "<?php\n$list = array(1);;\n"),
    ]);
    fix(&root);
    assert_eq!(
        std::fs::read_to_string(root.join("a.php")).unwrap(),
        "<?php\n$list = array(1);\n"
    );
}

#[test]
fn a_file_that_is_not_utf8_is_fixed_and_keeps_its_bytes() {
    if !mago() {
        return;
    }
    let (_dir, root) = project(&[]);
    let path = root.join("latin.php");
    std::fs::write(
        &path,
        b"<?php\r\n// \xe9\xe9\r\n$x = \"\xe9\"; $y = array($x, 1);",
    )
    .unwrap();
    fix(&root);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"<?php\r\n// \xe9\xe9\r\n$x = \"\xe9\"; $y = [$x, 1];"
    );
}

#[test]
fn a_file_with_a_syntax_error_is_left_alone() {
    if !mago() {
        return;
    }
    let broken: [(&str, &[u8]); 8] = [
        ("apos.php", b"<?php\n$a = array('it's', array(1));\n"),
        ("mid.php", b"<?php\n$a = array(array(1, 2), array(3, 4)\n$b = isset($a) && isset($b) && isset(;\nuse A\\B;\n"),
        ("paren.php", b"<?php\n$a = array(1, array(2);\n"),
        ("openstr.php", b"<?php\n$t = \"d ${y}\";\n$s = \"open;\n"),
        ("conflict.php", b"<?php\n<<<<<<< HEAD\n$a = array(1);\n=======\n$a = array(2);\n>>>>>>> other\n"),
        ("comment.php", b"<?php\nuse A\\B;\nuse C\\D;\n$x = array(1);\n/* new note\n$y = new B(new D());\n"),
        ("control.php", b"<?php\nuse A\\B;\n\x04$x = array(1);\n"),
        ("sjis.php", b"<?php\n$a = array('\x95\x5c', '\x97\x5c\x92\xe8');\n"),
    ];
    let (_dir, root) = project(&[]);
    for (name, text) in broken {
        std::fs::write(root.join(name), text).unwrap();
    }
    for name in ["fine.php", "-dash.php"] {
        std::fs::write(root.join(name), "<?php\n$a = array(1);\n").unwrap();
    }
    fix(&root);
    for (name, text) in broken {
        let after = std::fs::read(root.join(name)).unwrap();
        assert_eq!(after, text, "{name}: {}", String::from_utf8_lossy(&after));
    }
    for name in ["fine.php", "-dash.php"] {
        let after = std::fs::read_to_string(root.join(name)).unwrap();
        assert_eq!(after, "<?php\n$a = [1];\n", "{name}");
    }
}
