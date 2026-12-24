use std::path::Path;
use std::process::Command;

use regex::Regex;

const RASP: &str = env!("CARGO_BIN_EXE_rasp");

struct Step {
    command: &'static str,
    code: i32,
    says: &'static str,
}

const fn step(command: &'static str, code: i32, says: &'static str) -> Step {
    Step {
        command,
        code,
        says,
    }
}

fn skill(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("plugin/skills/{name}/SKILL.md"));
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

fn blocks(skill: &str, lang: &str) -> Vec<String> {
    let block = Regex::new(&format!(r"(?s)```{lang}\n(.*?)```")).unwrap();
    block
        .captures_iter(skill)
        .map(|found| found[1].to_owned())
        .collect()
}

fn commands(skill: &str) -> Vec<String> {
    let inline = Regex::new("`(rasp [a-z-]+ [^`]+)`").unwrap();
    let mut commands: Vec<String> = blocks(skill, "sh")
        .iter()
        .flat_map(|block| block.lines())
        .map(str::to_owned)
        .chain(inline.captures_iter(skill).map(|found| found[1].to_owned()))
        .collect();
    commands.sort();
    commands.dedup();
    commands
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=dev", "-c", "user.email=dev@example.com"])
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (file, text) in files {
        write(dir.path(), file, text);
    }
    git(dir.path(), &["add", "-A"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "start"],
    );
    dir
}

fn run(root: &Path, steps: &[Step]) {
    for Step {
        command,
        code,
        says,
    } in steps
    {
        let output = Command::new(RASP)
            .args(command.split(' ').skip(1))
            .current_dir(root)
            .env_remove("GITHUB_ACTIONS")
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(*code), "`{command}`: {said}");
        assert!(
            said.contains(says),
            "`{command}` did not say {says:?}: {said}"
        );
    }
}

fn assert_covered(name: &str, steps: &[Step]) {
    for command in commands(&skill(name)) {
        assert!(
            steps.iter().any(|step| step.command == command),
            "no test runs `{command}` from the {name} skill"
        );
    }
}

#[test]
fn every_skill_is_short_and_named_after_its_folder() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin/skills");
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["rasp", "rasp-config", "rasp-setup"], "skills");
    for name in names {
        let text = skill(&name);
        assert!(
            text.starts_with(&format!("---\nname: {name}\ndescription: ")),
            "{name} front matter"
        );
        assert!(text.split_whitespace().count() < 450, "{name} is too long");
    }
}

#[test]
fn commands_in_the_rasp_skill_find_and_fix_what_changed() {
    let steps = [
        step("rasp lint --fix --changed", 0, "oxlint/eslint/no-debugger"),
        step("rasp check --fix --changed", 0, "debug-leftovers"),
        step("rasp fmt --changed", 0, "formatted 2 files"),
        step("rasp fmt --check --changed", 0, "0 files need formatting"),
        step("rasp lint --changed", 0, "1 warning"),
        step("rasp check --changed", 0, "src/app.js"),
        step("rasp lint --explain F401", 0, "unused-import"),
        step(
            "rasp explain debug-leftovers",
            0,
            "Finds console.log, debugger",
        ),
    ];
    assert_covered("rasp", &steps);
    let project = project(&[]);
    write(
        project.path(),
        "src/app.js",
        "export const a = 'x'\ndebugger   \n",
    );
    write(project.path(), "src/app.py", "import os\nx = 'a'\n");
    run(project.path(), &steps);
    let python = std::fs::read_to_string(project.path().join("src/app.py")).unwrap();
    assert_eq!(python, "x = \"a\"\n", "the unused import is gone");
}

#[test]
fn exceptions_in_the_rasp_skill_silence_one_line() {
    let text = skill("rasp");
    let ignore = "rasp-ignore debug-leftovers";
    let noqa = "# noqa: F401";
    let disable = "// oxlint-disable-next-line no-debugger";
    for comment in [ignore, noqa, disable] {
        assert!(text.contains(&format!("`{comment}`")), "{comment}");
    }
    let project = project(&[
        (
            "app.js",
            &format!("{disable}\ndebugger; // {ignore}\ndebugger;\n"),
        ),
        (
            "app.py",
            &format!("import os  {noqa}\nimport sys\n\nx = 1\n"),
        ),
    ]);
    run(
        project.path(),
        &[
            step("rasp lint app.js", 0, "3:1"),
            step("rasp lint app.js", 0, "0 errors and 1 warning"),
            step("rasp lint app.py", 1, "2:8"),
            step("rasp lint app.py", 1, "1 error and 0 warnings"),
            step("rasp check app.js", 0, "3:1"),
            step("rasp check app.js", 0, "0 errors and 1 warning"),
        ],
    );
}

#[test]
fn commands_and_keys_in_the_config_skill_work() {
    let steps = [
        step("rasp rules", 0, "max-lines"),
        step("rasp explain max-lines", 0, "line budget"),
        step("rasp schema validate rasp.toml", 0, "no problems"),
        step("rasp tasks", 0, "check, fmt, lint, test"),
        step("rasp check", 0, "no problems"),
        step("rasp hooks install", 0, "pre-commit"),
    ];
    assert_covered("rasp-config", &steps);
    let project = project(&[
        ("generated/api.js", "debugger;\n"),
        ("scripts/build.js", "debugger;\n"),
    ]);
    let [config] = blocks(&skill("rasp-config"), "toml").try_into().unwrap();
    write(project.path(), "rasp.toml", &config);
    run(project.path(), &steps);
}

#[test]
fn commands_in_the_setup_skill_move_a_project_to_rasp() {
    let steps = [
        step("rasp check", 0, "no problems"),
        step("rasp lint", 0, "no problems"),
        step("rasp fmt --check", 0, "0 files need formatting"),
        step("rasp config migrate --dry-run", 0, "+++ b/.oxlintrc.json"),
        step("rasp config migrate", 0, "imported rules eqeqeq"),
        step("rasp lint", 1, "oxlint/eslint/eqeqeq"),
        step(
            "rasp hooks migrate --dry-run",
            0,
            "run = \"rasp lint {staged_files}\"",
        ),
        step(
            "rasp hooks migrate --remove-sources",
            0,
            "imported lefthook.yml",
        ),
        step("rasp hooks install", 0, "installed pre-commit"),
        step("rasp hooks list", 0, "pre-commit (installed"),
        step("rasp run ci", 1, "lint failed"),
        step("rasp init --ci github", 0, ".github/workflows/rasp.yml"),
        step("rasp config migrate --remove-sources", 0, ".eslintrc.json"),
    ];
    assert_covered("rasp-setup", &steps);
    let project = project(&[
        (".prettierrc", "{ \"semi\": false }\n"),
        (
            ".eslintrc.json",
            "{ \"rules\": { \"eqeqeq\": \"error\" } }\n",
        ),
        (
            "lefthook.yml",
            "pre-commit:\n  commands:\n    lint:\n      glob: \"*.js\"\n      run: npx eslint {staged_files}\n",
        ),
        ("src/app.js", "export const same = (a, b) => a == b\n"),
    ]);
    run(project.path(), &steps);
    for gone in [".eslintrc.json", "lefthook.yml"] {
        assert!(!project.path().join(gone).exists(), "{gone} is removed");
    }
    assert!(
        project.path().join(".prettierrc").is_file(),
        "the config rasp reads stays"
    );
    let config = std::fs::read_to_string(project.path().join("rasp.toml")).unwrap();
    assert_eq!(
        config.matches("rasp lint {staged_files}").count(),
        1,
        "hooks are imported once: {config}"
    );
}
