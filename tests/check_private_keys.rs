use std::path::Path;
use std::process::Command;

fn check(dir: &Path, format: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--rule", "secrets", "--format", format])
        .current_dir(dir)
        .env("RASP_NO_CACHE", "1")
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

fn header(kind: &str) -> String {
    format!("-----BEGIN {kind}PRIVATE KEY-----")
}

fn body_start(chars: usize) -> String {
    body().chars().take(chars).collect()
}

fn body() -> String {
    (0..8)
        .map(|line| {
            (0..64_u8)
                .map(|at| char::from(b'A' + (at % 26 * 7 + line * 3) % 26))
                .chain(['|'])
                .collect::<String>()
        })
        .collect()
}

#[test]
fn a_report_never_shows_the_body_of_a_private_key() {
    let dir = tempfile::tempdir().unwrap();
    let key = format!(
        "{}\\n{}-----END PRIVATE KEY-----\\n",
        header(""),
        body().replace('|', "\\n")
    );
    let account = format!("{{\n  \"private_key\": \"{key}\", \"id\": \"left alone\"\n}}\n");
    std::fs::write(dir.path().join("account.json"), account).unwrap();
    let start = body_start(12);
    for format in [
        "pretty", "compact", "json", "sarif", "github", "junit", "gitlab",
    ] {
        let report = check(dir.path(), format);
        assert!(
            report.contains("possible private key committed"),
            "{format}: {report}"
        );
        assert!(!report.contains(&start), "{format}: {report}");
    }
}

#[test]
fn every_way_to_write_a_key_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let lines = body().replace('|', "\n");
    let files = [
        ("a.pem", format!("{}\n{lines}-----END\n", header(""))),
        (
            "b.pem",
            format!(
                "{}\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,0123456789ABCDEF0123456789ABCDEF\n\n{lines}",
                header("RSA ")
            ),
        ),
        (
            "c.py",
            format!(
                "KEY = (\n    \"{}\\n\"\n    \"{}\\n\"\n)\n",
                header("EC "),
                body_start(64)
            ),
        ),
        (
            "d.asc",
            format!(
                "-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: GnuPG v2\nComment: mine\n\n{lines}"
            ),
        ),
        (
            "e.yaml",
            format!("key: |\n  {}\n  {}\n", header(""), body_start(64)),
        ),
    ];
    for (file, text) in &files {
        std::fs::write(dir.path().join(file), text).unwrap();
    }
    let report = check(dir.path(), "compact");
    for (file, _) in &files {
        assert!(report.contains(&format!("{file}:")), "{file}: {report}");
    }
}

#[test]
fn a_header_without_a_key_is_no_secret() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (
            "form.tsx",
            format!("x = <input placeholder=\"{}\" />;\n", header("")),
        ),
        (
            "doc.md",
            format!("Look for `{}` in the file.\n", header("RSA ")),
        ),
        (
            "api.md",
            format!("\"private_key\": \"{}\\n...\",\n", header("")),
        ),
        (
            "test.py",
            format!(
                "KEY = \"{}\\nabc\\n-----END PRIVATE KEY-----\"\nHASH = \"{}\"\n",
                header(""),
                body_start(64)
            ),
        ),
    ];
    for (file, text) in &files {
        std::fs::write(dir.path().join(file), text).unwrap();
    }
    let report = check(dir.path(), "compact");
    assert!(!report.contains("private key"), "{report}");
}
