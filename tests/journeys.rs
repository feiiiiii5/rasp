use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

#[path = "journeys/coverage.rs"]
mod coverage;

const RASP: &str = env!("CARGO_BIN_EXE_rasp");

static VARYING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:Checked|Scanned|on) \d+ files?|\d+(?:\.\d+)?(?:ms|µs|s)\b|using \d+ threads?")
        .unwrap()
});

struct Run {
    code: Option<i32>,
    out: String,
}

struct Journey {
    _dir: tempfile::TempDir,
    root: PathBuf,
    gitconfig: PathBuf,
    cache: Option<PathBuf>,
}

impl Journey {
    fn new(files: &[(&str, &str)]) -> Self {
        Self::create(files, None)
    }

    fn cached(files: &[(&str, &str)], cache: &Path) -> Self {
        Self::create(files, Some(cache.to_path_buf()))
    }

    fn create(files: &[(&str, &str)], cache: Option<PathBuf>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let gitconfig = dir.path().join("gitconfig");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&gitconfig, "").unwrap();
        let journey = Self {
            _dir: dir,
            root,
            gitconfig,
            cache,
        };
        drop(journey.git_ok(&["init", "-q", "-b", "main"]));
        drop(journey.git_ok(&["config", "user.name", "dev"]));
        drop(journey.git_ok(&["config", "user.email", "dev@example.com"]));
        drop(journey.git_ok(&["config", "core.autocrlf", "false"]));
        for (path, text) in files {
            journey.write(path, text);
        }
        drop(journey.git_ok(&["add", "-A"]));
        drop(journey.git_ok(&["commit", "-q", "--no-verify", "-m", "start"]));
        journey
    }

    fn command(&self, program: &str, args: &[&str]) -> Run {
        self.command_with(program, args, &[])
    }

    fn command_with(&self, program: &str, args: &[&str], env: &[(&str, &str)]) -> Run {
        let output = self.build(program, args, env).output().unwrap();
        Run {
            code: output.status.code(),
            out: format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        }
    }

    fn build(&self, program: &str, args: &[&str], env: &[(&str, &str)]) -> Command {
        let bin = Path::new(RASP).parent().unwrap();
        let path = std::env::join_paths(std::iter::once(bin.to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        let mut command = Command::new(program);
        _ = command
            .env("PATH", path)
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env("RASP_BIN", RASP)
            .env("GIT_CONFIG_GLOBAL", &self.gitconfig)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("CI")
            .env_remove("GITHUB_ACTIONS")
            .env_remove("GITHUB_TOKEN")
            .env_remove("RASP_GITHUB_TOKEN")
            .env_remove("GITHUB_REPOSITORY")
            .env_remove("GITHUB_SHA")
            .env_remove("GITHUB_EVENT_PATH")
            .env_remove("GITHUB_API_URL")
            .env_remove("GITHUB_WORKSPACE")
            .env_remove("RASP_CHECK_NAME")
            .env_remove("GITHUB_STEP_SUMMARY")
            .env_remove("RASP_SKIP_HOOKS")
            .env_remove("RASP_CACHE_MAX_SIZE")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE");
        _ = match &self.cache {
            Some(cache) => command
                .env("RASP_CACHE_DIR", cache)
                .env_remove("RASP_NO_CACHE"),
            None => command
                .env("RASP_NO_CACHE", "1")
                .env_remove("RASP_CACHE_DIR"),
        };
        _ = command.envs(env.iter().copied());
        command
    }

    fn lock_doctor_packs(&self) {
        let published: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/doctor/published.json")).unwrap();
        let mut lock = String::from("version = 1\n");
        for (name, version) in [
            ("rasp/strict", "1.1.0"),
            ("rasp/react", "1.0.0"),
            ("rasp/next", "1.0.0"),
            ("rasp/swift", "1.0.0"),
        ] {
            let sha256 = published[format!("{name}@{version}")]["sha256"]
                .as_str()
                .unwrap();
            _ = write!(
                lock,
                "\n[[pack]]\nspec = \"{name}@^1\"\nname = \"{name}\"\nversion = \"{version}\"\nurl = \"https://rasp.pulkit.page/doctor/v1/packs/{name}/{version}.json\"\nsha256 = \"{sha256}\"\nsigner = \"rasp-2026\"\n"
            );
        }
        self.write(".rasp/doctor.lock", &lock);
    }

    fn rasp(&self, args: &[&str], code: i32) -> String {
        self.rasp_with(args, &[], code)
    }

    fn rasp_with(&self, args: &[&str], env: &[(&str, &str)], code: i32) -> String {
        let run = self.command_with(RASP, args, env);
        assert_eq!(
            run.code,
            Some(code),
            "rasp {} exited {:?}:\n{}",
            args.join(" "),
            run.code,
            run.out
        );
        run.out
    }

    fn git(&self, args: &[&str]) -> Run {
        self.command("git", args)
    }

    fn git_ok(&self, args: &[&str]) -> String {
        let run = self.git(args);
        assert_eq!(run.code, Some(0), "git {}:\n{}", args.join(" "), run.out);
        run.out
    }

    fn commit(&self, message: &str, code: i32) -> String {
        drop(self.git_ok(&["add", "-A"]));
        let run = self.git(&["commit", "-m", message]);
        assert_eq!(
            run.code,
            Some(code),
            "git commit -m {message:?}:\n{}",
            run.out
        );
        run.out
    }

    fn head(&self) -> String {
        self.git_ok(&["rev-parse", "HEAD"])
    }

    fn committed(&self, path: &str) -> String {
        self.git_ok(&["show", &format!("HEAD:{path}")])
    }

    fn clean(&self) {
        let status = self.git_ok(&["status", "--porcelain"]);
        assert!(status.is_empty(), "uncommitted changes:\n{status}");
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path)).unwrap()
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    fn formats_cleanly(&self) {
        let first = self.rasp(&["fmt"], 0);
        assert!(first.contains("✓ formatted"), "{first}");
        let check = self.rasp(&["fmt", "--check"], 0);
        assert!(check.contains("✓ 0 files need formatting"), "{check}");
        let again = self.rasp(&["fmt"], 0);
        assert!(again.contains("✓ formatted 0 files"), "{again}");
    }

    fn fixes_then_checks_clean(&self, file: &str) {
        let before = self.rasp(&["check"], 0);
        assert!(before.contains("trailing-whitespace"), "{before}");
        assert!(before.contains(file), "{before}");
        let fixed = self.rasp(&["check", "--fix"], 0);
        assert!(fixed.contains("✓ fixed 1 problem in 1 file"), "{fixed}");
        let after = self.rasp(&["check"], 0);
        assert!(after.contains("✓ no problems"), "{after}");
    }

    fn adds_github_ci(&self) {
        let init = self.rasp(&["init", "--ci", "github"], 0);
        assert!(
            init.contains(
                ".github/workflows/rasp.yml: runs `rasp run ci` on pull requests and pushes to main"
            ),
            "{init}"
        );
        let workflow = self.read(".github/workflows/rasp.yml");
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            workflow.contains(&format!("uses: pulkitxm/rasp@v{version}")),
            "{workflow}"
        );
        assert!(workflow.contains("pipeline: ci"), "{workflow}");
        assert!(
            self.read(".gitignore")
                .lines()
                .any(|line| line == ".rasp/cache/"),
            "{}",
            self.read(".gitignore")
        );
        let run = self.rasp(&["run", "ci"], 0);
        assert!(run.contains("✓ pipeline ci: 3 passed"), "{run}");
    }

    fn ci_runs_every_tool_the_hook_runs(&self) {
        let plan = self.rasp(&["plan", "ci"], 0);
        let planned = subcommands(&plan);
        assert_eq!(planned, ["check", "fmt", "lint"], "{plan}");
        let config: toml::Table = self.read("rasp.toml").parse().unwrap();
        let hooked: Vec<String> = config["hooks"]["pre-commit"]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|command| subcommands(command["run"].as_str().unwrap()))
            .collect();
        assert!(!hooked.is_empty(), "{config}");
        for tool in &hooked {
            assert!(
                planned.contains(tool),
                "the hook runs `rasp {tool}` and CI does not:\n{plan}"
            );
        }
        let hooks = self.rasp(&["hooks", "run", "--all-files", "pre-commit"], 0);
        assert!(!hooks.contains("fail "), "{hooks}");
    }

    fn validates_rasp_toml(&self) {
        let out = self.rasp(&["schema", "validate", "rasp.toml"], 0);
        assert!(out.contains("✓ no problems"), "{out}");
    }

    fn outputs(&self) -> Vec<String> {
        [&["check"][..], &["fmt", "--check"], &["lint"]]
            .iter()
            .map(|args| VARYING.replace_all(&self.rasp(args, 0), "<n>").into_owned())
            .collect()
    }
}

fn stat<'a>(stats: &'a str, label: &str) -> &'a str {
    stats
        .lines()
        .find_map(|line| {
            line.strip_prefix(label)
                .filter(|rest| rest.starts_with(' '))
                .map(str::trim)
        })
        .unwrap_or_default()
}

fn steady(text: &str) -> String {
    VARYING
        .replace_all(text, "<n>")
        .lines()
        .filter(|line| !line.starts_with("warning: Detected debug build"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn subcommands(text: &str) -> Vec<String> {
    let mut found: Vec<String> = text
        .split(|c: char| c.is_whitespace() || "&;,()".contains(c))
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|pair| pair[0] == "rasp" && !pair[1].starts_with('-'))
        .map(|pair| pair[1].to_owned())
        .collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn a_typescript_app_moves_from_prettier_eslint_husky_and_lint_staged() {
    let app = Journey::new(&[
        (
            "package.json",
            "{\n  \"name\": \"shop\",\n  \"private\": true,\n  \"scripts\": {\n    \"prepare\": \"husky\",\n    \"lint\": \"eslint src\"\n  },\n  \"lint-staged\": {\n    \"*.{ts,tsx}\": [\"eslint --fix\", \"prettier --write\"]\n  },\n  \"devDependencies\": {\n    \"eslint\": \"9.0.0\",\n    \"husky\": \"9.0.0\",\n    \"lint-staged\": \"15.0.0\",\n    \"prettier\": \"3.0.0\"\n  }\n}\n",
        ),
        (".prettierrc", "{\n  \"singleQuote\": true\n}\n"),
        (
            ".eslintrc.json",
            "{\n  \"rules\": { \"no-debugger\": \"error\" }\n}\n",
        ),
        (".husky/pre-commit", "npx lint-staged\n"),
        (".gitignore", "node_modules/\n"),
        (
            "src/greet.ts",
            "export function greet(name: string): string {\n  return 'Hello, ' + name;\n}\n",
        ),
    ]);

    let init = app.rasp(&["init"], 0);
    assert!(init.contains("rasp init --ci github"), "{init}");

    let preview = app.rasp(&["hooks", "migrate", "--dry-run"], 0);
    assert!(
        preview.contains("run = \"rasp lint --fix {staged_files}\""),
        "{preview}"
    );
    assert!(
        preview.contains("note: rasp lint reads .oxlintrc.json, not .eslintrc.json"),
        "{preview}"
    );
    assert!(!app.exists("rasp.toml"), "a dry run writes nothing");

    let migrated = app.rasp(&["hooks", "migrate", "--remove-sources"], 0);
    assert!(
        migrated.contains("imported lint-staged, .husky into rasp.toml"),
        "{migrated}"
    );
    assert!(migrated.contains("removed .husky"), "{migrated}");
    assert!(!app.exists(".husky"), "{migrated}");
    let package = app.read("package.json");
    assert!(!package.contains("\"lint-staged\": {"), "{package}");
    assert!(!package.contains("\"prepare\""), "{package}");

    let installed = app.rasp(&["hooks", "install", "--force"], 0);
    assert!(
        installed.contains("installed pre-commit -> .git/hooks/pre-commit"),
        "{installed}"
    );
    let imported = app.rasp(&["config", "migrate"], 0);
    assert!(
        imported.contains(".eslintrc.json -> .oxlintrc.json\n  imported rules no-debugger"),
        "{imported}"
    );
    assert!(
        app.read(".oxlintrc.json")
            .contains("\"no-debugger\": \"error\""),
        "{imported}"
    );
    drop(app.commit("adopt rasp hooks", 0));

    let before = app.head();
    app.write(
        "src/cart.ts",
        "export function total(items: number[]): number {\n  debugger;\n  return items.reduce((a, b) => a + b, 0)\n}\n",
    );
    let blocked = app.commit("add cart", 1);
    assert!(blocked.contains("oxlint/eslint/no-debugger"), "{blocked}");
    assert!(blocked.contains("fail rasp lint --fix"), "{blocked}");
    assert_eq!(app.head(), before, "the blocked commit landed");

    app.write(
        "src/cart.ts",
        "export function total(items: number[]): number {\n  return items.reduce((a, b) => a + b, 0)\n}\n",
    );
    let passed = app.commit("add cart", 0);
    assert!(passed.contains("restaged 1 fixed file"), "{passed}");
    assert!(
        app.committed("src/cart.ts")
            .contains("return items.reduce((a, b) => a + b, 0);"),
        "the formatted version is committed"
    );
    app.clean();

    let agents = app.rasp(&["init", "--agents", "claude"], 0);
    assert!(
        agents.contains(".mcp.json: added mcpServers.rasp"),
        "{agents}"
    );
    app.write(
        "src/price.ts",
        "export const label = (cents: number) => \"$\" + (cents / 100).toFixed(2)\n",
    );
    app.formats_cleanly();
    assert!(
        app.read("src/price.ts").contains("'$'"),
        "the .prettierrc applies"
    );

    app.write("src/notes.ts", "export const notes = 'none'; \n");
    app.fixes_then_checks_clean("src/notes.ts");

    app.adds_github_ci();
    app.ci_runs_every_tool_the_hook_runs();
    app.validates_rasp_toml();

    let kept = app.outputs();
    let removed = app.rasp(&["config", "migrate", "--remove-sources"], 0);
    assert!(removed.contains("removed .eslintrc.json"), "{removed}");
    assert!(!app.exists(".eslintrc.json"), "{removed}");
    assert_eq!(
        app.outputs(),
        kept,
        "removing .eslintrc.json changed rasp's output"
    );
}

#[test]
fn a_python_package_moves_from_black_flake8_isort_and_pre_commit() {
    let package = Journey::new(&[
        (
            "pyproject.toml",
            "[project]\nname = \"shop\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\n\n[tool.black]\nline-length = 100\n\n[tool.isort]\nprofile = \"black\"\n",
        ),
        (".flake8", "[flake8]\nmax-line-length = 100\n"),
        (
            ".pre-commit-config.yaml",
            "repos:\n  - repo: https://github.com/psf/black\n    rev: 24.4.2\n    hooks:\n      - id: black\n  - repo: https://github.com/PyCQA/isort\n    rev: 5.13.2\n    hooks:\n      - id: isort\n        args: [\"--profile\", \"black\"]\n  - repo: https://github.com/PyCQA/flake8\n    rev: 7.0.0\n    hooks:\n      - id: flake8\n",
        ),
        ("src/shop/__init__.py", "\"\"\"Shop.\"\"\"\n"),
        (
            "src/shop/cart.py",
            "def total(items):\n    return sum(items)\n",
        ),
        (
            "src/shop/orders.py",
            "def describe(order_id, customer_name, items, shipping_address, billing_address, note=\"\"):\n    return f\"{order_id}{customer_name}{items}{shipping_address}{billing_address}{note}\"\n",
        ),
    ]);

    drop(package.rasp(&["init"], 0));
    let preview = package.rasp(&["hooks", "migrate", "--dry-run"], 0);
    assert!(
        preview.contains("run = \"rasp lint --fix --select I {files}\""),
        "{preview}"
    );
    assert!(preview.contains("run = \"rasp fmt {files}\""), "{preview}");
    assert!(preview.contains("run = \"rasp lint {files}\""), "{preview}");
    assert!(!preview.contains("pre-commit run"), "{preview}");
    assert!(
        preview.contains(
            "note: rasp fmt formats Python with ruff, which reads [tool.ruff], not [tool.black]"
        ),
        "{preview}"
    );

    let migrated = package.rasp(&["hooks", "migrate", "--remove-sources"], 0);
    assert!(
        migrated.contains("removed .pre-commit-config.yaml"),
        "{migrated}"
    );
    assert!(!package.exists(".pre-commit-config.yaml"), "{migrated}");
    drop(package.rasp(&["hooks", "install", "--force"], 0));

    let unported = package.rasp(&["fmt", "--check", "src/shop/orders.py"], 1);
    assert!(
        unported.contains("1 file would be reformatted"),
        "{unported}"
    );
    let imported = package.rasp(&["config", "migrate"], 0);
    assert!(
        imported.contains(
            "[tool.black] in pyproject.toml -> pyproject.toml\n  imported line-length = 100"
        ),
        "{imported}"
    );
    assert!(
        package
            .read("pyproject.toml")
            .contains("[tool.ruff]\nline-length = 100\n"),
        "{imported}"
    );
    drop(package.rasp(&["fmt", "--check", "src/shop/orders.py"], 0));
    drop(package.commit("adopt rasp hooks", 0));

    let before = package.head();
    package.write(
        "src/shop/api.py",
        "import os\nimport sys\nfrom shop.cart import total\n\n\ndef run():\n    return total([len(sys.argv)])\n",
    );
    let blocked = package.commit("add api", 1);
    assert!(blocked.contains("F401"), "{blocked}");
    assert!(blocked.contains("fail flake8"), "{blocked}");
    assert_eq!(package.head(), before, "the blocked commit landed");

    package.write(
        "src/shop/api.py",
        "import sys\nfrom shop.cart import total\n\n\ndef run():\n    return total([len(sys.argv)])\n",
    );
    drop(package.commit("add api", 0));
    assert!(
        package
            .committed("src/shop/api.py")
            .starts_with("import sys\n\nfrom shop.cart import total\n"),
        "isort's replacement sorted the committed imports:\n{}",
        package.committed("src/shop/api.py")
    );
    package.clean();

    package.write(
        "src/shop/tax.py",
        "def tax(amount,rate=0.2):\n    return amount*rate\n",
    );
    package.formats_cleanly();
    package.write("src/shop/tags.py", "TAGS = [\"new\", \"sale\"]  \n");
    package.fixes_then_checks_clean("src/shop/tags.py");

    package.adds_github_ci();
    package.ci_runs_every_tool_the_hook_runs();
    package.validates_rasp_toml();

    let kept = package.outputs();
    let removed = package.rasp(&["config", "migrate", "--remove-sources"], 0);
    assert!(removed.contains("removed .flake8"), "{removed}");
    let pyproject = package.read("pyproject.toml");
    assert!(!pyproject.contains("[tool.black]"), "{pyproject}");
    assert!(!pyproject.contains("[tool.isort]"), "{pyproject}");
    assert_eq!(
        package.outputs(),
        kept,
        "removing .flake8, [tool.black] and [tool.isort] changed rasp's output"
    );
}

#[test]
fn a_rust_workspace_adopts_rasp_from_the_getting_started_steps() {
    let workspace = Journey::new(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
        ),
        (
            "crates/ledger/Cargo.toml",
            "[package]\nname = \"ledger\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "crates/ledger/src/lib.rs",
            "pub fn total(items: &[u32]) -> u32 {\n    items.iter().sum()\n}\n",
        ),
        (
            "crates/cli/Cargo.toml",
            "[package]\nname = \"cli\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nledger = { path = \"../ledger\" }\n",
        ),
        (
            "crates/cli/src/main.rs",
            "fn main() {\n    println!(\"{}\", ledger::total(&[1, 2]));\n}\n",
        ),
        (".gitignore", "/target\n"),
    ]);

    let init = workspace.rasp(&["init"], 0);
    assert!(
        init.contains("rust: uses rustfmt and cargo clippy from your Rust toolchain"),
        "{init}"
    );
    workspace.write(
        "rasp.toml",
        "[[hooks.pre-commit.commands]]\nname = \"check\"\nrun = \"rasp check --staged --deny-warnings\"\n\n[[hooks.pre-commit.commands]]\nname = \"format\"\nrun = \"rasp fmt {staged_files}\"\n",
    );
    let installed = workspace.rasp(&["hooks", "install"], 0);
    let (installed, took) = installed.trim().split_once('\n').unwrap();
    assert!(took.starts_with("Installed 1 hook in "), "{took}");
    assert_eq!(installed, "installed pre-commit -> .git/hooks/pre-commit");
    drop(workspace.commit("adopt rasp", 0));

    let before = workspace.head();
    workspace.write(
        "crates/ledger/src/lib.rs",
        "pub fn total(items: &[u32]) -> u32 {\n    dbg!(items.len());\n    items.iter().sum()\n}\n",
    );
    let blocked = workspace.commit("debug total", 1);
    assert!(blocked.contains("debug-leftovers"), "{blocked}");
    assert!(blocked.contains("fail check"), "{blocked}");
    assert_eq!(workspace.head(), before, "the blocked commit landed");

    workspace.write(
        "crates/ledger/src/lib.rs",
        "pub fn total(items: &[u32]) -> u32 {\n    items.iter().sum::<u32>()  }\n",
    );
    let passed = workspace.commit("tidy total", 0);
    assert!(passed.contains("restaged 1 fixed file"), "{passed}");
    assert_eq!(
        workspace.committed("crates/ledger/src/lib.rs"),
        "pub fn total(items: &[u32]) -> u32 {\n    items.iter().sum::<u32>()\n}\n"
    );
    workspace.clean();

    workspace.write(
        "crates/cli/src/main.rs",
        "fn main() { println!(\"{}\", ledger::total(&[1, 2])); }\n",
    );
    workspace.formats_cleanly();
    workspace.write("crates/ledger/src/fee.rs", "pub const FEE: u32 = 2; \n");
    workspace.fixes_then_checks_clean("crates/ledger/src/fee.rs");

    workspace.adds_github_ci();
    workspace.ci_runs_every_tool_the_hook_runs();
    workspace.validates_rasp_toml();
}

#[test]
fn a_polyglot_monorepo_moves_from_lefthook() {
    let mono = Journey::new(&[
        (
            "package.json",
            "{\n  \"name\": \"mono\",\n  \"private\": true,\n  \"packageManager\": \"pnpm@9.0.0\"\n}\n",
        ),
        ("pnpm-workspace.yaml", "packages:\n  - \"packages/*\"\n"),
        (
            "packages/web/package.json",
            "{\n  \"name\": \"@mono/web\",\n  \"version\": \"1.0.0\",\n  \"main\": \"src/index.ts\"\n}\n",
        ),
        (
            "packages/web/src/index.ts",
            "export function greet(name: string): string {\n  return `Hello, ${name}`;\n}\n",
        ),
        (
            "services/api/pyproject.toml",
            "[project]\nname = \"api\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\n",
        ),
        ("services/api/src/api/__init__.py", "\"\"\"API.\"\"\"\n"),
        (
            "scripts/deploy.sh",
            "#!/bin/sh\nset -eu\necho \"deploying $1\"\n",
        ),
        (
            "Dockerfile",
            "FROM python:3.12-slim\nWORKDIR /app\nCOPY services/api /app\nRUN pip install --no-cache-dir .\nCMD [\"python\", \"-m\", \"api\"]\n",
        ),
        (
            ".github/workflows/test.yml",
            "name: test\non:\n  pull_request:\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v5\n      - run: echo \"tests\"\n",
        ),
        (
            "lefthook.yml",
            "pre-commit:\n  parallel: true\n  commands:\n    web:\n      glob: \"*.{js,ts}\"\n      run: npx prettier --write {staged_files}\n      stage_fixed: true\n    api:\n      glob: \"*.py\"\n      run: uv run ruff check --fix {staged_files}\n    shell:\n      glob: \"*.sh\"\n      run: shellcheck {staged_files}\n",
        ),
        (".gitignore", "node_modules/\n"),
    ]);

    let init = mono.rasp(&["init"], 0);
    assert!(init.contains("shell: shellcheck"), "{init}");
    assert!(init.contains("dockerfile: hadolint"), "{init}");
    assert!(init.contains("github-actions: actionlint"), "{init}");

    let workspaces = mono.rasp(&["workspaces"], 0);
    assert!(workspaces.contains("packages/web"), "{workspaces}");

    let migrated = mono.rasp(&["hooks", "migrate", "--remove-sources"], 0);
    assert!(
        migrated.contains("imported lefthook.yml into rasp.toml"),
        "{migrated}"
    );
    assert!(!mono.exists("lefthook.yml"), "{migrated}");
    let config = mono.read("rasp.toml");
    assert!(config.contains("fail_fast = false"), "{config}");
    assert!(
        config.contains("name = \"shell\"\nrun = \"rasp lint {staged_files}\""),
        "{config}"
    );
    assert!(
        config.contains("name = \"api\"\nrun = \"rasp lint --fix {staged_files}\""),
        "{config}"
    );
    drop(mono.rasp(&["hooks", "install", "--force"], 0));
    drop(mono.commit("adopt rasp hooks", 0));

    let before = mono.head();
    mono.write("scripts/clean.sh", "#!/bin/sh\ncd $1\nrm -rf build\n");
    let blocked = mono.commit("add clean", 1);
    assert!(blocked.contains("shellcheck/SC2164"), "{blocked}");
    assert!(blocked.contains("fail shell"), "{blocked}");
    assert_eq!(mono.head(), before, "the blocked commit landed");

    mono.write(
        "scripts/clean.sh",
        "#!/bin/sh\ncd \"$1\" || exit 1\nrm -rf build\n",
    );
    drop(mono.commit("add clean", 0));
    mono.clean();

    drop(mono.rasp(&["init", "--agents", "claude"], 0));
    mono.write(
        "packages/web/src/format.ts",
        "export const pad = (n: number) => String(n).padStart(2, \"0\")\n",
    );
    mono.write(
        "services/api/src/api/main.py",
        "def handler(event,context):\n    return {'ok':True}\n",
    );
    mono.formats_cleanly();
    mono.write("scripts/notes.sh", "#!/bin/sh\necho \"notes\" \n");
    mono.fixes_then_checks_clean("scripts/notes.sh");

    mono.adds_github_ci();
    mono.ci_runs_every_tool_the_hook_runs();
    mono.validates_rasp_toml();
}

const STOREFRONT_PAGE: &str = "import { useEffect, useState } from 'react'

export default function Page({ items }: { items: string[] }) {
  const [count, setCount] = useState(0)
  useEffect(() => {
    setCount(items.length)
  }, [items])
  debugger
  return (
    <ul>
      {items.map((item, index) => (
        <li key={index}>{item}</li>
      ))}
      <li>{count}</li>
    </ul>
  )
}
";

fn removes_the_eslint_config_once_nothing_is_left_behind(app: &Journey) {
    let kept = app.rasp(&["config", "migrate", "--remove-sources"], 0);
    assert!(
        kept.contains("kept .eslintrc.json: 1 setting not imported"),
        "{kept}"
    );
    assert!(app.exists(".eslintrc.json"), "{kept}");
    app.write(
        ".eslintrc.json",
        "{\n  \"extends\": [\"eslint:recommended\", \"prettier\"],\n  \"plugins\": [\"react\"],\n  \"rules\": { \"no-debugger\": \"error\", \"react/jsx-key\": \"error\" }\n}\n",
    );
    let removed = app.rasp(&["config", "migrate", "--remove-sources"], 0);
    assert!(removed.contains("removed .eslintrc.json"), "{removed}");
    assert!(!app.exists(".eslintrc.json"), "{removed}");
}

#[test]
fn a_next_app_moves_from_eslint_and_prettier_and_gates_ci_on_doctor() {
    let cache = tempfile::tempdir().unwrap();
    let app = Journey::cached(
        &[
            (
                "package.json",
                "{\n  \"name\": \"storefront\",\n  \"private\": true,\n  \"dependencies\": {\n    \"next\": \"15.0.0\",\n    \"react\": \"19.0.0\",\n    \"react-dom\": \"19.0.0\"\n  },\n  \"devDependencies\": {\n    \"eslint\": \"8.57.0\",\n    \"eslint-plugin-react\": \"7.35.0\",\n    \"prettier\": \"3.3.0\"\n  }\n}\n",
            ),
            (
                ".eslintrc.json",
                "{\n  \"extends\": [\"eslint:recommended\", \"plugin:react/recommended\", \"prettier\"],\n  \"plugins\": [\"react\"],\n  \"rules\": { \"no-debugger\": \"error\", \"react/jsx-key\": \"error\" }\n}\n",
            ),
            (
                ".prettierrc",
                "{\n  \"singleQuote\": true,\n  \"semi\": false\n}\n",
            ),
            (".gitignore", "node_modules/\n.next/\n"),
            ("app/page.tsx", STOREFRONT_PAGE),
        ],
        cache.path(),
    );

    let migrated = app.rasp(&["config", "migrate"], 0);
    assert!(
        migrated.contains(
            ".eslintrc.json -> .oxlintrc.json\n  imported rules no-debugger, react/jsx-key, plugins react\n"
        ),
        "{migrated}"
    );
    assert!(
        migrated.contains(
            "not imported extends plugin:react/recommended: the preset's rules are not expanded"
        ),
        "{migrated}"
    );
    let formatted = app.rasp(&["fmt", "--check"], 0);
    assert!(
        formatted.contains("✓ 0 files need formatting"),
        "config migrate wrote a file rasp fmt rewrites:\n{formatted}"
    );

    removes_the_eslint_config_once_nothing_is_left_behind(&app);
    drop(app.commit("move to rasp", 0));

    let lint = app.rasp(&["lint"], 1);
    assert!(
        lint.contains("error  `debugger` statement is not allowed: Remove the debugger statement  oxlint/eslint/no-debugger"),
        "{lint}"
    );
    assert!(lint.contains("✗ 1 error and 1 warning in 1 file"), "{lint}");

    let doctor = app.rasp(&["doctor"], 0);
    assert!(
        doctor.contains("rasp doctor  storefront  66/100 Needs work"),
        "{doctor}"
    );
    assert!(doctor.contains("Correctness         86"), "{doctor}");
    assert!(
        doctor.contains("rasp/react 1.0.0 (built-in), rasp/next 1.0.0 (built-in)"),
        "{doctor}"
    );
    for rule in [
        "eslint/no-debugger",
        "react/set-state-in-effect",
        "react/no-array-index-key",
    ] {
        assert!(doctor.contains(rule), "{doctor}");
    }

    let gate = [("CI", "1")];
    let unlocked = app.rasp_with(&["doctor"], &gate, 2);
    assert!(
        unlocked.contains("rasp doctor needs .rasp/doctor.lock in CI and with --locked; run rasp doctor update and commit it"),
        "{unlocked}"
    );
    app.lock_doctor_packs();
    drop(app.commit("lock the doctor packs", 0));
    let comment = app.rasp_with(
        &["doctor", "--min-score", "80", "--format", "markdown"],
        &gate,
        1,
    );
    assert!(
        comment.starts_with("<!-- rasp-doctor -->\n## rasp doctor: 66/100 Needs work"),
        "{comment}"
    );
    assert!(
        comment.contains("| Correctness | 86 | 1 error |"),
        "{comment}"
    );
    assert!(
        comment.contains("rasp doctor: gate failed: 3 errors; score 66 is below 80"),
        "{comment}"
    );

    app.write(
        "app/page.tsx",
        "export default function Page({ items }: { items: string[] }) {\n  return (\n    <ul>\n      {items.map((item) => (\n        <li key={item}>{item}</li>\n      ))}\n      <li>{items.length}</li>\n    </ul>\n  )\n}\n",
    );
    let passed = app.rasp_with(&["doctor", "--min-score", "80"], &gate, 0);
    assert!(
        passed.contains("rasp doctor  storefront  100/100 Great"),
        "{passed}"
    );

    let first = [
        steady(&app.rasp(&["fmt", "--check"], 0)),
        steady(&app.rasp(&["lint"], 0)),
    ];
    let second = [
        steady(&app.rasp(&["fmt", "--check"], 0)),
        steady(&app.rasp(&["lint"], 0)),
    ];
    assert_eq!(
        first, second,
        "a run served from the cache changed the output"
    );
    let stats = app.rasp(&["cache", "stats"], 0);
    assert!(!stat(&stats, "fmt").is_empty(), "{stats}");
}

fn numbered(prefix: &str, count: usize) -> String {
    (0..count).fold(String::new(), |mut text, index| {
        _ = writeln!(text, "{prefix}{index}");
        text
    })
}

#[test]
fn a_python_service_moves_from_black_isort_and_flake8_in_setup_cfg() {
    let cache = tempfile::tempdir().unwrap();
    let older = Journey::cached(
        &[("notes/plan.md", "# Plan\n\nShip the ledger.\n")],
        cache.path(),
    );
    drop(older.rasp(&["check"], 0));

    let legacy = format!(
        "\"\"\"Rates.\"\"\"\n\n{}",
        numbered("RATE_", 820).replace('\n', " = 1\n")
    );
    let ledger = Journey::cached(
        &[
            (
                "pyproject.toml",
                "[project]\nname = \"ledger\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\n\n[tool.black]\nline-length = 100\n",
            ),
            (
                "setup.cfg",
                "[metadata]\nname = ledger\n\n[flake8]\nmax-line-length = 100\nextend-ignore = E203\n\n[isort]\nprofile = black\n",
            ),
            ("src/ledger/__init__.py", "\"\"\"Ledger.\"\"\"\n"),
            (
                "src/ledger/book.py",
                "import sys\nimport os\n\n\ndef total(entries, currency=\"EUR\", rounding=2, include_pending=False, include_void=False):\n    breakpoint()\n    return round(sum(e.amount for e in entries if include_pending or not e.pending), rounding)\n",
            ),
            ("src/ledger/rates.py", &legacy),
            ("src/ledger/rates.csv", &numbered("EUR,", 900)),
            (
                "tests/test_book.py",
                "from ledger.book import total\n\n\ndef test_total():\n    assert total([]) == 0\n",
            ),
        ],
        cache.path(),
    );

    let migrated = ledger.rasp(&["config", "migrate"], 0);
    for line in [
        "[tool.black] in pyproject.toml -> pyproject.toml\n  imported line-length = 100\n",
        "[flake8] in setup.cfg -> pyproject.toml\n",
        "lint.ignore = [\"E203\"]",
        "[isort] in setup.cfg -> pyproject.toml\n  left out profile = black: ruff sorts imports the way the black profile does\n",
    ] {
        assert!(migrated.contains(line), "{migrated}");
    }
    assert!(
        ledger
            .read("pyproject.toml")
            .contains("[tool.ruff]\nline-length = 100\n\n[tool.ruff.lint]\nselect = [\"E\", \"F\", \"W\"]\nignore = [\"E203\"]\n"),
        "{}",
        ledger.read("pyproject.toml")
    );
    let removed = ledger.rasp(&["config", "migrate", "--remove-sources"], 0);
    assert!(
        removed.contains("removed [flake8] from setup.cfg"),
        "{removed}"
    );
    assert!(
        removed.contains("removed [isort] from setup.cfg"),
        "{removed}"
    );
    assert_eq!(ledger.read("setup.cfg"), "[metadata]\nname = ledger\n");
    assert!(!ledger.read("pyproject.toml").contains("[tool.black]"));

    let formatted = ledger.rasp(&["fmt", "--check"], 0);
    assert!(
        formatted.contains("✓ 0 files need formatting"),
        "{formatted}"
    );
    let lint = ledger.rasp(&["lint"], 1);
    assert!(lint.contains("F401"), "{lint}");

    let doctor = ledger.rasp(&["doctor"], 0);
    assert!(
        doctor.contains("packs rasp/strict 1.1.0 (built-in)\n"),
        "{doctor}"
    );
    assert!(doctor.contains("ruff/T100"), "{doctor}");
    assert!(
        !doctor.contains("debug-leftovers"),
        "rasp/strict 1.1.0 leaves Python debug calls to ruff:\n{doctor}"
    );
    assert!(doctor.contains("src/ledger/rates.py"), "{doctor}");
    assert!(doctor.contains("max-lines"), "{doctor}");
    assert!(
        !doctor.contains("src/ledger/rates.csv"),
        "rasp/strict 1.1.0 turns max-lines off for data files:\n{doctor}"
    );

    let all = ledger.rasp(&["cache", "stats", "--all"], 0);
    assert_eq!(stat(&all, "repos"), "2", "{all}");
    let capped = cache.path().join("results").join(".capped");
    std::fs::File::options()
        .write(true)
        .open(&capped)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200))
        .unwrap();
    ledger.write("src/ledger/fees.py", "FEE = 2\n");
    drop(ledger.rasp_with(&["check"], &[("RASP_CACHE_MAX_SIZE", "1 KB")], 0));
    let left = ledger.rasp_with(
        &["cache", "stats", "--all"],
        &[("RASP_CACHE_MAX_SIZE", "1 KB")],
        0,
    );
    assert_eq!(stat(&left, "repos"), "1", "{left}");
    assert!(
        stat(&left, "limit").contains(", all projects use "),
        "{left}"
    );
    let older_stats = older.rasp(&["cache", "stats"], 0);
    assert_eq!(stat(&older_stats, "total"), "0 files, 0 B", "{older_stats}");
}

#[test]
fn a_repo_with_shell_scripts_and_a_dockerfile_lints_from_the_cache() {
    let cache = tempfile::tempdir().unwrap();
    let repo = Journey::cached(
        &[
            (
                "scripts/deploy.sh",
                "#!/bin/bash\n# shellcheck source=lib/env.sh\nsource ./lib/env.sh\necho \"deploying to $region\"\n",
            ),
            ("lib/env.sh", "#!/bin/bash\nexport region=eu-west-1\n"),
            (
                "Dockerfile",
                "FROM debian:12\nRUN apt-get update && apt-get install -y curl\n",
            ),
        ],
        cache.path(),
    );
    let first = repo.command(RASP, &["lint"]);
    if first.out.contains("could not be installed") || first.out.contains("is not installed") {
        return;
    }
    assert_eq!(first.code, Some(1), "{}", first.out);
    assert!(first.out.contains("hadolint/DL3008"), "{}", first.out);
    assert!(!first.out.contains("shellcheck/"), "{}", first.out);

    let second = repo.rasp(&["lint"], 1);
    assert_eq!(
        steady(&second),
        steady(&first.out),
        "the cached run changed the output"
    );
    let fresh = repo.rasp_with(&["lint"], &[("RASP_NO_CACHE", "1")], 1);
    assert_eq!(
        steady(&fresh),
        steady(&first.out),
        "the cache changed the findings"
    );
    let stats = repo.rasp(&["cache", "stats"], 0);
    assert!(
        stat(&stats, "lint-hadolint").starts_with("1 file, "),
        "{stats}"
    );
    assert!(
        stat(&stats, "lint-shellcheck").starts_with("2 files, "),
        "{stats}"
    );

    repo.write("lib/env.sh", "#!/bin/bash\nexport REGION=eu-west-1\n");
    let edited = repo.rasp(&["lint"], 1);
    assert!(
        edited.contains("region is referenced but not assigned"),
        "editing the sourced file did not reach deploy.sh:\n{edited}"
    );
    assert!(edited.contains("shellcheck/SC2154"), "{edited}");
    assert!(edited.contains("hadolint/DL3008"), "{edited}");
}
