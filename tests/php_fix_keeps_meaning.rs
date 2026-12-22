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
