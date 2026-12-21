use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Run {
    fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

fn rasp(dir: &Path, args: &[&str]) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("RASP_NO_CACHE", "1")
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("HTTP_PROXY")
        .env_remove("http_proxy")
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .env_remove("RASP_CACHE_DIR")
        .output()
        .unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

#[test]
fn lint_add_ignore_writes_ruff_ignore_comments_with_an_optional_reason() {
    let dir = project(&[
        ("a.py", "import os\nimport sys\n\nprint(sys.argv)\n"),
        ("b.py", "import os\n"),
    ]);
    let run = rasp(dir.path(), &["lint", "--add-ignore", "a.py"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.both().contains("Added 1 ignore comment."),
        "{}",
        run.both()
    );
    assert_eq!(
        read(dir.path(), "a.py"),
        "import os  # ruff: ignore[F401]\nimport sys\n\nprint(sys.argv)\n"
    );
    let run = rasp(
        dir.path(),
        &["lint", "--add-ignore=kept for side effects", "b.py"],
    );
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert_eq!(
        read(dir.path(), "b.py"),
        "import os  # ruff: ignore[F401] kept for side effects\n"
    );
    let run = rasp(dir.path(), &["lint", "a.py", "b.py"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
}

#[test]
fn deadcode_strict_counts_only_each_workspaces_own_dependencies() {
    let dir = project(&[
        (
            "package.json",
            "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"packages/*\"],\"dependencies\":{\"lodash\":\"4.17.21\"}}\n",
        ),
        (
            "packages/app/package.json",
            "{\"name\":\"app\",\"version\":\"1.0.0\",\"main\":\"src/index.ts\"}\n",
        ),
        (
            "packages/app/src/index.ts",
            "import { chunk } from \"lodash\";\nexport const parts = chunk([1, 2, 3], 2);\n",
        ),
    ]);
    let run = rasp(dir.path(), &["deadcode"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    let run = rasp(dir.path(), &["deadcode", "--strict"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout
            .contains("Unlisted dependencies (1)\nlodash  packages/app/src/index.ts:1:23"),
        "{}",
        run.both()
    );
}

#[test]
fn deadcode_production_drops_test_entries_and_reports_code_only_tests_use() {
    let dir = project(&[
        (
            "package.json",
            "{\"name\":\"shop\",\"private\":true,\"main\":\"src/index.ts\",\"scripts\":{\"test\":\"vitest\"},\"devDependencies\":{\"vitest\":\"1.0.0\"}}\n",
        ),
        (
            "node_modules/vitest/package.json",
            "{\"name\":\"vitest\",\"version\":\"1.0.0\",\"bin\":{\"vitest\":\"vitest.mjs\"}}\n",
        ),
        ("src/index.ts", "export const a = 1;\n"),
        (
            "src/index.test.ts",
            "import { a } from \"./index\";\nimport { helper } from \"./helper\";\nconsole.log(a, helper);\n",
        ),
        ("src/helper.ts", "export const helper = 2;\n"),
    ]);
    let run = rasp(dir.path(), &["deadcode"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(!run.stdout.contains("src/helper.ts"), "{}", run.both());
    let run = rasp(dir.path(), &["deadcode", "--production"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.lines().any(|line| line == "src/helper.ts"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("vitest"), "{}", run.both());
}

fn formatting_project() -> tempfile::TempDir {
    project(&[
        (
            ".prettierrc",
            "{ \"singleQuote\": true, \"semi\": false }\n",
        ),
        (".prettierignore", "src/a.ts\n"),
        (".fmtignore", "src/b.ts\n"),
        ("src/a.ts", "const a = \"x\";\n"),
        ("src/b.ts", "const b = \"y\";\n"),
    ])
}

#[test]
fn fmt_no_config_ignores_the_prettier_config_but_keeps_the_ignore_file() {
    let dir = formatting_project();
    let run = rasp(dir.path(), &["fmt", "--check"]);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains("would reformat src/b.ts  +1 -1"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("src/a.ts"), "{}", run.both());
    let run = rasp(dir.path(), &["fmt", "--check", "--no-config"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.stdout.contains("0 files need formatting"),
        "{}",
        run.both()
    );
    let run = rasp(dir.path(), &["fmt", "--no-config"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert_eq!(read(dir.path(), "src/b.ts"), "const b = \"y\";\n");
}

#[test]
fn fmt_ignore_path_replaces_prettierignore() {
    let dir = formatting_project();
    let run = rasp(
        dir.path(),
        &["fmt", "--check", "--ignore-path", ".fmtignore"],
    );
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains("would reformat src/a.ts  +1 -1"),
        "{}",
        run.both()
    );
    assert!(!run.stdout.contains("src/b.ts"), "{}", run.both());
    let run = rasp(dir.path(), &["fmt", "--ignore-path", ".fmtignore"]);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert_eq!(read(dir.path(), "src/a.ts"), "const a = 'x'\n");
    assert_eq!(read(dir.path(), "src/b.ts"), "const b = \"y\";\n");
}

fn serve(body: Arc<Mutex<String>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => request.extend_from_slice(&buffer[..count]),
                }
            }
            let text = body.lock().unwrap().clone();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            drop(stream.write_all(response.as_bytes()));
        }
    }));
    port
}

#[test]
fn schema_validate_refresh_fetches_a_cached_remote_schema_again() {
    let body = Arc::new(Mutex::new(
        "{\"type\":\"object\",\"properties\":{\"a\":{\"type\":\"integer\"}}}".to_owned(),
    ));
    let port = serve(Arc::clone(&body));
    let document = format!("{{\"$schema\":\"http://127.0.0.1:{port}/s.json\",\"a\":\"x\"}}\n");
    let dir = project(&[("x.json", document.as_str())]);
    let args = ["schema", "validate", "x.json", "--format", "compact"];
    let run = rasp(dir.path(), &args);
    assert_eq!(run.code, Some(1), "{}", run.both());
    assert!(
        run.stdout.contains("is not of type \"integer\""),
        "{}",
        run.both()
    );
    "{\"type\":\"object\",\"properties\":{\"a\":{\"type\":\"string\"}}}"
        .clone_into(&mut body.lock().unwrap());
    let run = rasp(dir.path(), &args);
    assert_eq!(
        run.code,
        Some(1),
        "the cached schema is used: {}",
        run.both()
    );
    let mut refreshed = args.to_vec();
    refreshed.push("--refresh");
    let run = rasp(dir.path(), &refreshed);
    assert_eq!(run.code, Some(0), "{}", run.both());
    assert!(
        run.stdout.contains("0 errors, 0 warnings, 1 file"),
        "{}",
        run.both()
    );
}
