#![cfg(feature = "python")]

use std::process::{Command, Output};

fn run(files: &[(&str, &str)]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["deadcode", "--lang", "python", "--reporter", "json"])
        .current_dir(dir.path())
        .env("RASP_NO_CACHE", "1")
        .env_remove("VIRTUAL_ENV")
        .output()
        .unwrap()
}

fn findings(files: &[(&str, &str)]) -> Vec<String> {
    let output = run(files);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut found: Vec<String> = report["python"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["kind"] == "dependency")
        .map(|finding| {
            format!(
                "{} {} {}:{}",
                finding["code"].as_str().unwrap(),
                finding["name"].as_str().unwrap(),
                finding["file"].as_str().unwrap().replace('\\', "/"),
                finding["line"]
            )
        })
        .collect();
    found.sort();
    found
}

#[test]
fn imports_for_type_checkers_need_no_dependency() {
    assert_eq!(
        findings(&[
            ("pyproject.toml", "[project]\nname = \"demo\"\n"),
            (
                "app.py",
                "import typing as t\nfrom typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    from _typeshed import StrPath\n\nif t.TYPE_CHECKING:\n    import numpy\n\nif True:\n    import missing\n",
            ),
        ]),
        ["DEP001 missing app.py:11"]
    );
}

#[test]
fn folders_with_python_files_and_the_src_layout_are_first_party() {
    assert_eq!(
        findings(&[
            ("pyproject.toml", "[project]\nname = \"my-tool\"\n"),
            ("scripts/run.py", "x = 1\n"),
            ("src/demo/__init__.py", ""),
            ("backend/my_tool/__init__.py", ""),
            (
                "app.py",
                "import scripts.run\nimport demo\nimport my_tool\nimport other\n",
            ),
        ]),
        ["DEP001 other app.py:4"]
    );
}

#[test]
fn a_literal_import_module_call_uses_its_package() {
    assert_eq!(
        findings(&[
            (
                "pyproject.toml",
                "[project]\nname = \"demo\"\ndependencies = [\"attrs\", \"click\", \"dataclasses\"]\n",
            ),
            (
                "app.py",
                "import importlib\nfrom importlib import import_module as load\n\nimportlib.import_module(\"attrs.x\")\nload(\"click\")\nload(\"missing\")\n",
            ),
        ]),
        [
            "DEP001 missing app.py:6",
            "DEP002 dataclasses pyproject.toml:3",
            "DEP005 dataclasses pyproject.toml:3"
        ]
    );
}

#[test]
fn comments_and_settings_of_deptry_are_followed() {
    let code = "import one  # deptry: ignore\nimport two  # deptry: ignore[DEP001]\nimport three  # deptry: ignore[DEP003]\nimport pytest\nimport mypy\nimport black\n";
    let project = "[project]\nname = \"demo\"\ndependencies = [\"unused\"]\n\n[project.optional-dependencies]\ntest = [\"pytest\"]\n\n[dependency-groups]\nlint = [\"mypy\"]\nstyle = [\"black\", { include-group = \"lint\" }]\n\n[tool.deptry]\n";
    assert_eq!(
        findings(&[("pyproject.toml", project), ("app.py", code)]),
        [
            "DEP001 three app.py:3",
            "DEP002 unused pyproject.toml:3",
            "DEP004 black app.py:6",
            "DEP004 mypy app.py:5"
        ]
    );
    let tuned = format!(
        "{project}ignore = [\"DEP002\"]\noptional_dependencies_dev_groups = [\"test\"]\nnon_dev_dependency_groups = [\"lint\"]\nper_rule_ignores = {{ DEP004 = [\"black\"] }}\n"
    );
    assert_eq!(
        findings(&[("pyproject.toml", &tuned), ("app.py", code)]),
        ["DEP001 three app.py:3", "DEP004 pytest app.py:4"]
    );
}

#[test]
fn a_module_of_two_dev_groups_is_not_reported() {
    assert_eq!(
        findings(&[
            (
                "pyproject.toml",
                "[project]\nname = \"demo\"\n\n[dependency-groups]\ndocs = [\"typer\"]\ntest = [\"typer\"]\n",
            ),
            ("tools.py", "import typer\n"),
        ]),
        Vec::<String>::new()
    );
}

#[test]
fn requirements_files_are_read_with_their_includes_and_urls() {
    assert_eq!(
        findings(&[
            (
                "requirements.txt",
                "-r requirements/base.txt\n--index-url https://example.com/simple\n-e .\ngit+https://example.com/team/tool.git@v1\nhttps://example.com/x.zip#egg=egged\nnamed @ https://example.com/named.zip\nrich>=13 # styles\nunused\n",
            ),
            ("requirements/base.txt", "flask\nunused==1\n"),
            ("requirements-dev.txt", "pytest\n"),
            (
                "app.py",
                "import flask, tool, egged, named, rich\nimport pytest\n",
            ),
        ]),
        [
            "DEP002 unused requirements.txt:8",
            "DEP002 unused requirements/base.txt:2",
            "DEP004 pytest app.py:2"
        ]
    );
}

#[test]
fn dependencies_of_setuptools_come_from_the_files_it_names() {
    let dynamic = |dependencies: &str| {
        format!(
            "[build-system]\nbuild-backend = \"setuptools.build_meta\"\n\n[project]\nname = \"demo\"\ndynamic = [\"dependencies\"]\n{dependencies}"
        )
    };
    let hatch = dynamic("").replace("setuptools.build_meta", "hatchling.build");
    let from_file =
        dynamic("\n[tool.setuptools.dynamic]\ndependencies = { file = [\"deps.txt\"] }\n");
    let app = ("app.py", "import flask\nimport missing\n");
    assert_eq!(
        findings(&[
            ("pyproject.toml", &from_file),
            ("deps.txt", "flask\nunused\n"),
            app
        ]),
        ["DEP001 missing app.py:2", "DEP002 unused deps.txt:2"]
    );
    for unknown in [&dynamic(""), &hatch] {
        let files = [("pyproject.toml", unknown.as_str()), app];
        assert_eq!(findings(&files), Vec::<String>::new());
        let warnings = String::from_utf8(run(&files).stderr).unwrap();
        assert!(
            warnings.contains("pyproject.toml: its dependencies are dynamic"),
            "{warnings}"
        );
    }
}

#[test]
fn poetry_dependencies_add_nothing_to_the_ones_of_the_project() {
    assert_eq!(
        findings(&[
            (
                "pyproject.toml",
                "[project]\nname = \"demo\"\ndependencies = [\"flask\"]\n\n[tool.poetry.dependencies]\npython = \"^3.12\"\nextra = { version = \"1\", source = \"x\" }\n\n[tool.poetry.group.dev.dependencies]\npytest = \"*\"\n\n[tool.poetry.group.test.dependencies]\npytest = \"*\"\n",
            ),
            ("app.py", "import flask\nimport pytest\n"),
        ]),
        ["DEP004 pytest app.py:2"]
    );
}
