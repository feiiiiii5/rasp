use std::path::{Path, PathBuf};
use std::process::Command;

const RASP: &str = env!("CARGO_BIN_EXE_rasp");

struct Repo {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Repo {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(status.success());
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self { _dir: dir, root }
    }

    fn rasp_with(&self, args: &[&str], path: Option<&Path>) -> (i32, String) {
        let mut command = Command::new(RASP);
        let configured = command
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env("RASP_NO_CACHE", "1")
            .env_remove("GIT_DIR");
        let output = match path {
            Some(path) => configured.env("PATH", path).output(),
            None => configured.output(),
        }
        .unwrap();
        (
            output.status.code().unwrap_or(-1),
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        )
    }

    fn rasp(&self, args: &[&str]) -> String {
        let (code, out) = self.rasp_with(args, None);
        assert_eq!(code, 0, "rasp {args:?} failed:\n{out}");
        out
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path)).unwrap()
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }
}

#[test]
fn black_isort_and_flake8_move_into_pyproject_and_the_old_configs_go() {
    let repo = Repo::new(&[
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.black]\nline-length = 100\nskip-string-normalization = true\nextend-exclude = '''\n/(\n  \\.venv\n  | generated\n)/\n'''\n\n[tool.isort]\nprofile = \"black\"\nknown_first_party = [\"shop\"]\n",
        ),
        (
            ".flake8",
            "[flake8]\nmax-line-length = 100\nextend-ignore = E203\n",
        ),
    ]);
    let out = repo.rasp(&["config", "migrate", "--remove-sources"]);
    assert!(
        out.contains("line-length = 100, format.quote-style = \"preserve\""),
        "{out}"
    );
    assert!(
        out.contains("removed [tool.black] from pyproject.toml"),
        "{out}"
    );
    assert!(
        out.contains("removed [tool.isort] from pyproject.toml"),
        "{out}"
    );
    assert!(out.contains("removed .flake8"), "{out}");
    assert!(!repo.exists(".flake8"));
    assert_eq!(
        repo.read("pyproject.toml"),
        "[project]\nname = \"shop\"\nversion = \"0.1.0\"\n\n[tool.ruff]\nline-length = 100\nextend-exclude = [\".venv\", \"generated\"]\n\n[tool.ruff.format]\nquote-style = \"preserve\"\n\n[tool.ruff.lint]\nselect = [\"E\", \"F\", \"W\"]\nignore = [\"E203\"]\n\n[tool.ruff.lint.isort]\nknown-first-party = [\"shop\"]\n"
    );
}

#[test]
fn setup_cfg_settings_go_to_ruff_toml_and_anything_unmapped_is_named() {
    let repo = Repo::new(&[
        (
            "setup.cfg",
            "[metadata]\nname = shop\n\n[flake8]\nmax-line-length = 79\nmax-complexity = 12\nselect = E,F,W,C90,B,B950\nper-file-ignores =\n    __init__.py:F401\n    tests/*:S101\ndocstring-convention = google\nhang-closing = true\n\n[isort]\nknown_first_party = shop\nline_length = 79\n",
        ),
        ("shop/__init__.py", "from shop.cart import total\n"),
        ("shop/cart.py", "def total(items):\n    return sum(items)\n"),
    ]);
    let out = repo.rasp(&["config", "migrate", "--remove-sources"]);
    assert!(
        out.contains("not imported select B950: ruff does not implement it"),
        "{out}"
    );
    assert!(
        out.contains("not imported hang-closing = true: ruff has no equivalent"),
        "{out}"
    );
    assert!(
        out.contains("left out line-length = 79: ruff wraps imports at line-length"),
        "{out}"
    );
    assert!(
        out.contains("kept [flake8] in setup.cfg: 2 settings not imported"),
        "{out}"
    );
    assert!(out.contains("removed [isort] from setup.cfg"), "{out}");
    let setup = repo.read("setup.cfg");
    assert!(setup.contains("[flake8]"), "{setup}");
    assert!(!setup.contains("[isort]"), "{setup}");
    let ruff = repo.read("ruff.toml");
    for line in [
        "line-length = 79",
        "select = [\"E\", \"F\", \"W\", \"C90\", \"B\"]",
        "\"__init__.py\" = [\"F401\"]",
        "\"tests/*\" = [\"S101\"]",
        "[lint.mccabe]\nmax-complexity = 12",
        "[lint.pydocstyle]\nconvention = \"google\"",
        "[lint.isort]\nknown-first-party = [\"shop\"]",
    ] {
        assert!(ruff.contains(line), "{line} is missing:\n{ruff}");
    }
    drop(repo.rasp(&["lint", "shop"]));
}

#[test]
fn a_setting_ruff_already_has_is_kept_and_reported() {
    let repo = Repo::new(&[(
        "pyproject.toml",
        "[tool.black]\nline-length = 100\n\n[tool.ruff]\nline-length = 88\n",
    )]);
    let out = repo.rasp(&["config", "migrate", "--remove-sources"]);
    assert!(
        out.contains("not imported line-length = 100: pyproject.toml already sets it to 88"),
        "{out}"
    );
    assert!(out.contains("kept [tool.black] in pyproject.toml"), "{out}");
    assert!(repo.read("pyproject.toml").contains("[tool.black]"));
}

#[test]
fn eslintrc_rules_plugins_and_overrides_become_an_oxlintrc() {
    let repo = Repo::new(&[
        (
            ".eslintrc.json",
            "{\n  // comments are allowed\n  \"root\": true,\n  \"env\": { \"browser\": true },\n  \"plugins\": [\"@typescript-eslint\", \"react-hooks\"],\n  \"extends\": [\"eslint:recommended\", \"airbnb\"],\n  \"ignorePatterns\": \"dist/\",\n  \"rules\": {\n    \"no-debugger\": 2,\n    \"@typescript-eslint/no-explicit-any\": [\"warn\"],\n    \"react-hooks/exhaustive-deps\": \"error\",\n    \"no-restricted-syntax\": [\"error\", \"WithStatement\"]\n  },\n  \"overrides\": [{ \"files\": \"*.test.ts\", \"rules\": { \"no-console\": \"off\" } }]\n}\n",
        ),
        ("src/app.ts", "export const app = 1;\n"),
    ]);
    let out = repo.rasp(&["config", "migrate", "--remove-sources"]);
    assert!(
        out.contains("not imported extends airbnb: a shared config whose rules are not expanded"),
        "{out}"
    );
    assert!(
        out.contains("not imported rule no-restricted-syntax: oxlint does not implement it"),
        "{out}"
    );
    assert!(
        out.contains("kept .eslintrc.json: 2 settings not imported"),
        "{out}"
    );
    let written: serde_json::Value = serde_json::from_str(&repo.read(".oxlintrc.json")).unwrap();
    assert_eq!(
        written,
        serde_json::json!({
            "plugins": ["typescript", "unicorn", "oxc", "react"],
            "env": { "browser": true },
            "ignorePatterns": ["dist/"],
            "rules": {
                "no-debugger": "error",
                "typescript/no-explicit-any": "warn",
                "react/exhaustive-deps": "error"
            },
            "overrides": [{ "files": ["*.test.ts"], "rules": { "no-console": "off" } }]
        })
    );
    drop(repo.rasp(&["lint", "src"]));
}

#[test]
fn eslint_settings_that_oxlint_cannot_read_are_named_and_left_out() {
    let repo = Repo::new(&[
        (
            ".eslintrc.json",
            r#"{ "settings": { "react": { "version": "detect" }, "next": { "rootDir": 5 }, "jsx-a11y": { "components": { "Link": "a" }, "attributes": 1 } }, "rules": { "no-var": "error" } }"#,
        ),
        ("src/app.js", "export const app = 1;\n"),
    ]);
    let out = repo.rasp(&["config", "migrate"]);
    for lost in [
        "settings next.rootDir: oxlint cannot read `5`",
        "settings jsx-a11y.attributes: oxlint cannot read `1`",
    ] {
        assert!(out.contains(&format!("not imported {lost}")), "{out}");
    }
    assert!(out.contains("settings react.version"), "{out}");
    let written: serde_json::Value = serde_json::from_str(&repo.read(".oxlintrc.json")).unwrap();
    assert_eq!(
        written["settings"],
        serde_json::json!({ "jsx-a11y": { "components": { "Link": "a" } } })
    );
    drop(repo.rasp(&["lint", "src"]));
}

#[test]
fn a_react_version_with_only_numbers_is_kept() {
    let repo = Repo::new(&[(
        ".eslintrc.json",
        r#"{ "settings": { "react": { "version": "18.2" } } }"#,
    )]);
    drop(repo.rasp(&["config", "migrate"]));
    let written: serde_json::Value = serde_json::from_str(&repo.read(".oxlintrc.json")).unwrap();
    assert_eq!(written["settings"]["react"]["version"], "18.2");
}

#[test]
fn a_fully_imported_package_json_config_is_removed_from_package_json() {
    let repo = Repo::new(&[(
        "package.json",
        "{\n  \"name\": \"shop\",\n  \"eslintConfig\": {\n    \"rules\": { \"no-debugger\": \"error\" }\n  },\n  \"private\": true\n}\n",
    )]);
    let preview = repo.rasp(&["config", "migrate", "--dry-run", "--remove-sources"]);
    assert!(preview.contains("+++ b/.oxlintrc.json"), "{preview}");
    assert!(preview.contains("-  \"eslintConfig\": {"), "{preview}");
    assert!(!repo.exists(".oxlintrc.json"), "a dry run writes nothing");
    let out = repo.rasp(&["config", "migrate", "--remove-sources"]);
    assert!(
        out.contains("removed `eslintConfig` from package.json"),
        "{out}"
    );
    assert_eq!(
        repo.read("package.json"),
        "{\n  \"name\": \"shop\",\n  \"private\": true\n}\n"
    );
    assert_eq!(
        repo.read(".oxlintrc.json"),
        "{\n  \"rules\": {\n    \"no-debugger\": \"error\"\n  }\n}\n"
    );
}

#[cfg(unix)]
#[test]
fn a_flat_config_without_node_prints_the_command_to_run() {
    let repo = Repo::new(&[("eslint.config.mjs", "export default [];\n")]);
    let bin = repo.root.parent().unwrap().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let git = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::os::unix::fs::symlink(git.trim(), bin.join("git")).unwrap();
    let (code, out) = repo.rasp_with(&["config", "migrate"], Some(&bin));
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("not imported eslint.config.mjs: a JavaScript config, which needs Node to read; install Node and run `npx @oxlint/migrate@"),
        "{out}"
    );
    assert!(!repo.exists(".oxlintrc.json"));
}

#[cfg(unix)]
#[test]
fn a_flat_config_whose_imports_are_missing_says_to_install_them() {
    use std::os::unix::fs::PermissionsExt as _;
    let repo = Repo::new(&[(
        "eslint.config.js",
        "import js from \"@eslint/js\";\nexport default [js.configs.recommended];\n",
    )]);
    let bin = repo.root.parent().unwrap().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let npx = bin.join("npx");
    std::fs::write(
        &npx,
        "#!/bin/sh\necho \"Error [ERR_MODULE_NOT_FOUND]: Cannot find package '@eslint/js'\" >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let (code, out) = repo.rasp_with(&["config", "migrate"], Some(Path::new(&path)));
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("It loads eslint.config.js with Node, so every package eslint.config.js imports must be installed: run your package manager's install, then rasp config migrate again"),
        "{out}"
    );
    assert!(!repo.exists(".oxlintrc.json"));
}

#[test]
fn a_repo_without_old_configs_has_nothing_to_migrate() {
    let repo = Repo::new(&[("README.md", "# shop\n")]);
    let out = repo.rasp(&["config", "migrate"]);
    assert!(
        out.starts_with("Found no ESLint, Black, isort or Flake8 config to migrate in "),
        "{out}"
    );
    assert_eq!(out.lines().count(), 1, "{out}");
}
