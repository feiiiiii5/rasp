use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn rasp(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = rasp(dir, args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "rasp {args:?}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
}

fn write(dir: &Path, path: &str, content: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

fn commit_all(dir: &Path) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "base"]);
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "dev@example.com"],
        vec!["config", "user.name", "dev"],
        vec!["config", "commit.gpgsign", "false"],
    ] {
        git(dir.path(), &args);
    }
    dir
}

fn graph(dir: &Path) -> Value {
    serde_json::from_str(&ok(dir, &["workspaces", "--json"])).unwrap()
}

fn package<'a>(graph: &'a Value, name: &str) -> &'a Value {
    graph["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("no package {name} in {graph}"))
}

fn names(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn pnpm_repo() -> tempfile::TempDir {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "package.json",
        "{ \"name\": \"root\", \"private\": true }\n",
    );
    write(
        root,
        "pnpm-workspace.yaml",
        "packages:\n  - \"packages/*\"\n  - \"apps/*\"\n  - \"!packages/legacy\"\n",
    );
    write(root, "turbo.json", "{}\n");
    write(
        root,
        "packages/utils/package.json",
        "{ \"name\": \"@acme/utils\" }\n",
    );
    write(root, "packages/utils/src/index.ts", "export const a = 1;\n");
    write(
        root,
        "packages/ui/package.json",
        "{ \"name\": \"@acme/ui\", \"dependencies\": { \"@acme/utils\": \"workspace:*\", \"react\": \"19\" } }\n",
    );
    write(root, "packages/ui/src/index.ts", "export const b = 2;\n");
    write(
        root,
        "apps/web/package.json",
        "{ \"name\": \"web\", \"devDependencies\": { \"@acme/ui\": \"workspace:*\" } }\n",
    );
    write(root, "apps/web/src/main.ts", "export const c = 3;\n");
    write(root, "apps/docs/package.json", "{ \"name\": \"docs\" }\n");
    write(root, "apps/docs/index.md", "docs\n");
    write(
        root,
        "packages/legacy/package.json",
        "{ \"name\": \"legacy\" }\n",
    );
    write(
        root,
        "packages/ui/node_modules/x/package.json",
        "{ \"name\": \"x\" }\n",
    );
    dir
}

#[test]
fn pnpm_graph_with_turbo() {
    let dir = pnpm_repo();
    let graph = graph(dir.path());
    assert_eq!(names(&graph["managers"]), ["pnpm"], "{graph}");
    assert_eq!(names(&graph["tools"]), ["turbo"], "{graph}");
    let all: Vec<&str> = graph["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        all,
        ["docs", "web", "@acme/ui", "@acme/utils"],
        "sorted by path, legacy excluded"
    );
    assert_eq!(
        names(&package(&graph, "@acme/ui")["dependencies"]),
        ["@acme/utils"],
        "workspace deps only"
    );
    assert_eq!(
        names(&package(&graph, "@acme/ui")["dependents"]),
        ["web"],
        "dependents"
    );
    assert_eq!(package(&graph, "web")["path"], "apps/web", "path");
    let listed = ok(&dir.path().join("apps/web"), &["workspaces"]);
    assert!(listed.starts_with("pnpm workspace at"), "{listed}");
    assert!(
        listed.contains("(turbo)") && listed.contains("4 packages"),
        "{listed}"
    );
    assert!(listed.contains("-> @acme/ui"), "{listed}");
}

#[test]
fn npm_yarn_and_bun_workspaces() {
    for (lock, manager, object) in [
        ("package-lock.json", "npm", false),
        ("yarn.lock", "yarn", true),
        ("bun.lock", "bun", false),
    ] {
        let dir = repo();
        let workspaces = if object {
            "{ \"packages\": [\"libs/**\"] }"
        } else {
            "[\"libs/**\"]"
        };
        write(
            dir.path(),
            "package.json",
            &format!("{{ \"name\": \"root\", \"workspaces\": {workspaces} }}\n"),
        );
        write(dir.path(), lock, "");
        write(dir.path(), "libs/a/package.json", "{ \"name\": \"a\" }\n");
        write(
            dir.path(),
            "libs/group/b/package.json",
            "{ \"name\": \"b\", \"peerDependencies\": { \"a\": \"*\" } }\n",
        );
        let graph = graph(dir.path());
        assert_eq!(names(&graph["managers"]), [manager], "{graph}");
        assert_eq!(
            names(&package(&graph, "b")["dependencies"]),
            ["a"],
            "{manager} nested glob"
        );
    }
    let dir = repo();
    write(
        dir.path(),
        "package.json",
        "{ \"packageManager\": \"yarn@4.1.0\", \"workspaces\": [\"p/*\"] }\n",
    );
    write(dir.path(), "p/x/package.json", "{}\n");
    let graph = graph(dir.path());
    assert_eq!(names(&graph["managers"]), ["yarn"], "packageManager wins");
    assert_eq!(
        package(&graph, "x")["path"],
        "p/x",
        "name falls back to the directory"
    );
}

#[test]
fn cargo_go_uv_and_nx_workspaces() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\ncore = { path = \"crates/core\" }\n[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/old\"]\n",
    );
    write(
        root,
        "crates/core/Cargo.toml",
        "[package]\nname = \"core\"\n",
    );
    write(
        root,
        "crates/cli/Cargo.toml",
        "[package]\nname = \"cli\"\n[dependencies]\nmy-core = { package = \"core\", path = \"../core\" }\n[target.'cfg(unix)'.dev-dependencies]\napp = { path = \"../..\" }\n",
    );
    write(root, "crates/old/Cargo.toml", "[package]\nname = \"old\"\n");
    write(
        root,
        "go.work",
        "go 1.22\n\nuse (\n\t./svc/api\n\t./svc/lib\n)\n",
    );
    write(
        root,
        "svc/api/go.mod",
        "module example.com/api\n\nrequire (\n\texample.com/lib v0.0.0\n\tgithub.com/x/y v1.0.0\n)\n",
    );
    write(root, "svc/lib/go.mod", "module example.com/lib\n");
    write(
        root,
        "pyproject.toml",
        "[project]\nname = \"Py_Root\"\ndependencies = [\"py-lib>=0.1\"]\n[tool.uv.workspace]\nmembers = [\"py/*\"]\n",
    );
    write(
        root,
        "py/lib/pyproject.toml",
        "[project]\nname = \"py_lib\"\n",
    );
    write(
        root,
        "py/tool/pyproject.toml",
        "[project]\nname = \"py-tool\"\n[dependency-groups]\ndev = [\"py-lib\"]\n",
    );
    write(root, "nx.json", "{}\n");
    write(
        root,
        "tools/gen/project.json",
        "{ \"name\": \"gen\", \"implicitDependencies\": [\"core\", \"!cli\"] }\n",
    );
    let graph = graph(root);
    assert_eq!(
        names(&graph["managers"]),
        ["cargo", "go", "uv", "nx"],
        "{graph}"
    );
    assert_eq!(names(&graph["tools"]), ["nx"], "{graph}");
    let root_pkg = package(&graph, "app");
    assert_eq!(root_pkg["path"], ".", "root package");
    assert_eq!(
        names(&root_pkg["aliases"]),
        ["py-root"],
        "cargo and uv share the root"
    );
    assert_eq!(
        names(&package(&graph, "cli")["dependencies"]),
        ["app", "core"],
        "renamed and target deps"
    );
    assert!(
        graph["packages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"] != "old"),
        "excluded"
    );
    assert_eq!(
        names(&package(&graph, "example.com/api")["dependencies"]),
        ["example.com/lib"],
        "go"
    );
    assert_eq!(
        names(&package(&graph, "py-tool")["dependencies"]),
        ["py-lib"],
        "uv groups"
    );
    assert_eq!(
        names(&package(&graph, "gen")["dependencies"]),
        ["core"],
        "nx implicit deps"
    );
}

#[test]
fn uv_sources_say_where_a_package_is_and_not_that_it_is_needed() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "pyproject.toml",
        "[project]\nname = \"all\"\ndependencies = [\"api\"]\n[tool.uv.workspace]\nmembers = [\"libs/*\"]\n[tool.uv.sources]\napi = { workspace = true }\ncore = { workspace = true }\n",
    );
    write(
        root,
        "libs/api/pyproject.toml",
        "[project]\nname = \"api\"\ndependencies = [\"core\"]\n",
    );
    write(
        root,
        "libs/core/pyproject.toml",
        "[project]\nname = \"core\"\n[tool.uv.sources]\napi = { workspace = true }\n",
    );
    let graph = graph(root);
    assert_eq!(names(&package(&graph, "all")["dependencies"]), ["api"]);
    assert_eq!(names(&package(&graph, "api")["dependencies"]), ["core"]);
    assert_eq!(
        package(&graph, "core")["dependencies"],
        serde_json::json!([])
    );
}

#[test]
fn uv_dependencies_come_from_every_place_a_project_can_name_them() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "pyproject.toml",
        "[project]\nname = \"all\"\n[tool.uv.workspace]\nmembers = [\"libs/*\"]\n",
    );
    write(
        root,
        "libs/core/pyproject.toml",
        "[project]\nname = \"core\"\n",
    );
    write(
        root,
        "libs/build/pyproject.toml",
        "[project]\nname = \"build\"\n[build-system]\nrequires = [\"hatchling\", \"core\"]\n",
    );
    write(
        root,
        "libs/dev/pyproject.toml",
        "[project]\nname = \"dev\"\n[tool.uv]\ndev-dependencies = [\"core>=1\"]\n",
    );
    let hooked = |name: &str| {
        format!(
            "[project]\nname = \"{name}\"\ndynamic = [\"version\", \"dependencies\"]\n[tool.uv.sources]\ncore = {{ workspace = true }}\n"
        )
    };
    write(root, "libs/hook/pyproject.toml", &hooked("hook"));
    let before = graph(root);
    for name in ["build", "dev", "hook"] {
        assert_eq!(
            names(&package(&before, name)["dependencies"]),
            ["core"],
            "{name}"
        );
    }
    write(
        root,
        "uv.lock",
        "version = 1\n[[package]]\nname = \"hook\"\nsource = { editable = \"libs/hook\" }\ndependencies = [{ name = \"dev\" }]\n[package.optional-dependencies]\nx = [{ name = \"build\" }]\n",
    );
    assert_eq!(
        names(&package(&graph(root), "hook")["dependencies"]),
        ["build", "dev"],
        "uv.lock has what the build wrote"
    );
}

#[test]
fn a_member_that_is_named_in_full_may_be_hidden_or_ignored() {
    let dir = repo();
    let root = dir.path();
    write(root, ".gitignore", "generated/\n");
    write(
        root,
        "pyproject.toml",
        "[tool.uv.workspace]\nmembers = [\".tools/skills\", \"generated/client/\", \"libs/*\", \"libs/api\", \"old\", \"gone\", \"../\"]\nexclude = [\"old\"]\n",
    );
    for (path, name) in [
        (".tools/skills", "skills"),
        (".tools/other", "other"),
        ("generated/client", "client"),
        ("libs/api", "api"),
        ("libs/.cache", "cache"),
        ("old", "old"),
    ] {
        write(
            root,
            &format!("{path}/pyproject.toml"),
            &format!("[project]\nname = \"{name}\"\n"),
        );
    }
    let graph = graph(root);
    let found: Vec<&str> = graph["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| package["name"].as_str().unwrap())
        .collect();
    assert_eq!(found, ["skills", "client", "api"], "{graph}");
}

#[test]
fn no_workspace_is_an_error() {
    let dir = repo();
    let out = rasp(dir.path(), &["workspaces"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("no workspace found"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn affected_packages_and_scoped_commands() {
    let dir = pnpm_repo();
    let root = dir.path();
    write(root, "apps/docs/bad.md", "docs \u{2014} here\n");
    write(root, "packages/utils/bad.md", "utils \u{2014} here\n");
    write(root, "apps/docs/ugly.ts", "export   const d=4\n");
    write(root, "apps/docs/lint.js", "debugger;\n");
    commit_all(root);
    write(root, "packages/ui/src/index.ts", "export const b = 22;\n");
    let affected: Value =
        serde_json::from_str(&ok(root, &["workspaces", "--json", "--affected"])).unwrap();
    assert_eq!(
        names(&affected["affected"]["changed"]),
        ["@acme/ui"],
        "{affected}"
    );
    assert_eq!(
        names(&affected["affected"]["packages"]),
        ["web", "@acme/ui"],
        "dependents included"
    );
    let listed = ok(root, &["workspaces", "--affected=HEAD"]);
    assert!(
        listed.contains("2 packages affected by 1 changed file"),
        "{listed}"
    );
    assert!(listed.contains("changed"), "{listed}");

    let check = rasp(root, &["check", "--affected", "--format", "json"]);
    let out = text(&check.stdout);
    assert!(
        !out.contains("bad.md"),
        "unaffected packages are not checked: {out}"
    );
    write(root, "packages/ui/src/bad.md", "ui \u{2014} here\n");
    let check = text(&rasp(root, &["check", "--affected", "--format", "json"]).stdout);
    assert!(check.contains("packages/ui/src/bad.md"), "{check}");
    assert!(
        !check.contains("utils/bad.md") && !check.contains("docs/bad.md"),
        "{check}"
    );

    write(root, "apps/web/src/main.ts", "export   const c=3\n");
    let fmt = rasp(root, &["fmt", "--check", "--affected"]);
    let all = format!("{}{}", text(&fmt.stdout), text(&fmt.stderr));
    assert!(all.contains("main.ts"), "{all}");
    assert!(!all.contains("ugly.ts"), "docs is not affected: {all}");

    write(root, "apps/web/src/lint.js", "debugger;\n");
    let lint = rasp(root, &["lint", "--affected"]);
    let all = format!("{}{}", text(&lint.stdout), text(&lint.stderr));
    assert!(all.contains("web") && all.contains("lint.js"), "{all}");
    assert!(!all.contains("docs"), "{all}");

    write(
        root,
        "pnpm-workspace.yaml",
        "packages:\n  - \"packages/*\"\n  - \"apps/*\"\n  - \"!packages/legacy\"\n\n",
    );
    let everything: Value =
        serde_json::from_str(&ok(root, &["workspaces", "--json", "--affected"])).unwrap();
    assert_eq!(
        everything["affected"]["all"], true,
        "workspace file affects all"
    );
    assert_eq!(
        names(&everything["affected"]["packages"]).len(),
        4,
        "{everything}"
    );
}

#[test]
fn package_configs_inherit_from_the_root() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "rasp.toml",
        "[rules]\nno-em-dash = \"error\"\ntrailing-whitespace = \"error\"\n[files]\nexclude = [\"gen/**\"]\n",
    );
    write(
        root,
        "pkg/rasp.toml",
        "[rules]\ntrailing-whitespace = \"off\"\n[files]\nexclude = [\"tmp/**\"]\n",
    );
    write(root, "pkg/a.md", "one \u{2014} two  \n");
    write(root, "pkg/gen/b.md", "x \u{2014} y\n");
    write(root, "pkg/tmp/c.md", "x \u{2014} y\n");
    let out = rasp(&root.join("pkg"), &["check", "--format", "json"]);
    let json = text(&out.stdout);
    assert!(
        json.contains("no-em-dash") && json.contains("\"error\""),
        "root rule level inherited: {json}"
    );
    assert!(
        !json.contains("trailing-whitespace"),
        "package override wins: {json}"
    );
    assert!(
        !json.contains("b.md") && !json.contains("c.md"),
        "excludes are combined: {json}"
    );
    write(
        root,
        "pkg/rasp.toml",
        "root = true\n[rules]\ntrailing-whitespace = \"off\"\n",
    );
    let json = text(&rasp(&root.join("pkg"), &["check", "--format", "json"]).stdout);
    assert!(
        json.contains("\"warn\""),
        "root = true stops inheritance, so the preset level applies: {json}"
    );
}

#[test]
fn new_package_ts_in_pnpm() {
    let dir = pnpm_repo();
    let root = dir.path();
    write(root, "tsconfig.base.json", "{}\n");
    let out = ok(root, &["new", "package", "button"]);
    assert!(
        out.contains("created @acme/button in packages/button"),
        "{out}"
    );
    assert!(out.contains("already covered"), "{out}");
    let manifest: Value =
        serde_json::from_str(&read(root, "packages/button/package.json")).unwrap();
    assert_eq!(manifest["name"], "@acme/button", "shared scope");
    assert!(
        read(root, "packages/button/tsconfig.json").contains("../../tsconfig.base.json"),
        "extends"
    );
    assert!(
        read(root, "packages/button/src/index.ts").contains("@acme/button"),
        "source"
    );
    let out = ok(
        root,
        &[
            "new",
            "package",
            "@tools/gen",
            "--template",
            "ts",
            "--dir",
            "tools/gen",
        ],
    );
    assert!(
        out.contains("added tools/gen to pnpm-workspace.yaml"),
        "{out}"
    );
    let yaml = read(root, "pnpm-workspace.yaml");
    assert!(yaml.contains("  - \"tools/gen\"\n"), "{yaml}");
    let graph = graph(root);
    assert_eq!(
        package(&graph, "@tools/gen")["path"],
        "tools/gen",
        "registered"
    );
    let again = rasp(root, &["new", "package", "button"]);
    assert_eq!(again.status.code(), Some(2), "duplicate");
}

#[test]
fn new_package_in_a_flow_style_pnpm_workspace() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "package.json",
        "{ \"name\": \"root\", \"private\": true }\n",
    );
    write(
        root,
        "pnpm-workspace.yaml",
        "packages: [\"packages/*\", \"apps/*\"]\n",
    );
    write(
        root,
        "packages/ui/package.json",
        "{ \"name\": \"@acme/ui\" }\n",
    );
    let out = ok(root, &["new", "package", "docs", "--dir", "tools/docs"]);
    assert!(
        out.contains("added tools/docs to pnpm-workspace.yaml"),
        "{out}"
    );
    assert_eq!(
        read(root, "pnpm-workspace.yaml"),
        "packages: [\"packages/*\", \"apps/*\", \"tools/docs\"]\n"
    );
    let graph = graph(root);
    assert_eq!(package(&graph, "@acme/docs")["path"], "tools/docs");
    assert!(ok(root, &["workspaces"]).contains("tools/docs"));
}

#[test]
fn new_package_refuses_an_uneditable_pnpm_list_before_writing() {
    let dir = repo();
    let root = dir.path();
    write(root, "package.json", "{ \"name\": \"root\" }\n");
    let yaml = "globs: &globs [\"apps/*\"]\npackages: *globs\n";
    write(root, "pnpm-workspace.yaml", yaml);
    write(root, "apps/web/package.json", "{ \"name\": \"web\" }\n");
    let out = rasp(root, &["new", "package", "docs", "--dir", "tools/docs"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("by hand"),
        "{}",
        text(&out.stderr)
    );
    assert!(!root.join("tools/docs").exists(), "nothing scaffolded");
    assert_eq!(read(root, "pnpm-workspace.yaml"), yaml);
}

#[test]
fn new_package_rust_py_and_npm() {
    let dir = repo();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\n  \"core\",\n]\n\n[workspace.package]\nedition = \"2024\"\n",
    );
    write(
        root,
        "core/Cargo.toml",
        "[package]\nname = \"core\"\nedition.workspace = true\n",
    );
    let out = ok(root, &["new", "package", "parser"]);
    assert!(
        out.contains("crates/parser") && out.contains("Cargo.toml [workspace] members"),
        "{out}"
    );
    let cargo = read(root, "Cargo.toml");
    assert!(
        cargo.contains("\"core\",\n  \"crates/parser\",\n]"),
        "{cargo}"
    );
    let member = read(root, "crates/parser/Cargo.toml");
    assert!(
        member.contains("edition.workspace = true") && member.contains("version = \"0.1.0\""),
        "{member}"
    );
    assert!(
        read(root, "crates/parser/src/lib.rs").contains("NAME"),
        "lib"
    );

    let py = repo();
    write(
        py.path(),
        "pyproject.toml",
        "[project]\nname = \"root\"\nrequires-python = \">=3.12\"\n[tool.uv.workspace]\nmembers = [\"libs/core\"]\n",
    );
    let out = ok(py.path(), &["new", "package", "data-tools"]);
    assert!(out.contains("packages/data-tools"), "{out}");
    let pyproject = read(py.path(), "pyproject.toml");
    assert!(
        pyproject.contains("members = [\"libs/core\", \"packages/data-tools\"]"),
        "{pyproject}"
    );
    assert!(
        read(py.path(), "packages/data-tools/pyproject.toml").contains(">=3.12"),
        "requires-python"
    );
    assert!(
        py.path()
            .join("packages/data-tools/src/data_tools/__init__.py")
            .exists(),
        "module"
    );

    let npm = repo();
    write(
        npm.path(),
        "package.json",
        "{\n  \"name\": \"root\",\n  \"workspaces\": [\"apps/*\"]\n}\n",
    );
    let out = ok(
        npm.path(),
        &["new", "package", "lib", "--dir", "shared/lib"],
    );
    assert!(out.contains("package.json workspaces"), "{out}");
    let manifest: Value = serde_json::from_str(&read(npm.path(), "package.json")).unwrap();
    assert_eq!(
        names(&manifest["workspaces"]),
        ["apps/*", "shared/lib"],
        "{manifest}"
    );

    let mixed = repo();
    write(
        mixed.path(),
        "package.json",
        "{ \"workspaces\": [\"a/*\"] }\n",
    );
    write(mixed.path(), "Cargo.toml", "[workspace]\nmembers = []\n");
    let out = rasp(mixed.path(), &["new", "package", "x"]);
    assert!(
        text(&out.stderr).contains("--template"),
        "{}",
        text(&out.stderr)
    );
}
