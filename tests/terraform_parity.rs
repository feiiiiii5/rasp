use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

fn official() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RASP_PARITY_TERRAFORM") {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "RASP_PARITY_TERRAFORM must point at the official terraform binary in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "main.tf",
        "terraform {\nrequired_version=\">= 1.5\"\n}\n\nresource \"aws_s3_bucket\" \"logs\" {\nbucket=\"demo-logs\"\n  tags = {\n  team=\"platform\"\n  environment = \"dev\"\n}\n}\n\nvariable \"region\" {\n    type=string\n    default    = \"eu-west-1\"\n}\n",
    ),
    (
        "modules/net/outputs.tf",
        "output \"id\" {\n value=aws_vpc.main.id\n  description=\"the vpc\"\n}\n",
    ),
    ("dev.tfvars", "region=\"us-east-1\"\nreplicas    =   3\n"),
    (
        "tests/main.tftest.hcl",
        "run \"plan\" {\ncommand=plan\n  assert {\n  condition=var.region!=\"\"\n  error_message=\"region\"\n  }\n}\n",
    ),
    (
        "tests/aws.tfmock.hcl",
        "mock_resource \"aws_s3_bucket\" {\ndefaults={\n  arn=\"arn:aws:s3:::name\"\n}\n}\n",
    ),
    (
        "find.tfquery.hcl",
        "list \"aws_instance\" \"all\" {\nprovider=aws\n}\n",
    ),
];

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env_remove("RASP_TERRAFORM")
        .output()
        .unwrap()
}

#[test]
fn fmt_matches_terraform_fmt() {
    let Some(terraform) = official() else {
        return;
    };
    let (_expected_dir, expected) = project();
    let status = Command::new(&terraform)
        .args(["fmt", "-recursive"])
        .current_dir(&expected)
        .status()
        .unwrap();
    assert!(status.success(), "terraform fmt failed");
    let (_dir, root) = project();
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in FILES {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(
            got,
            std::fs::read_to_string(expected.join(rel)).unwrap(),
            "{rel} differs from terraform fmt"
        );
    }
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert!(
        output.status.success(),
        "rasp failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fmt_adds_no_final_newline_that_terraform_fmt_leaves_out() {
    let Some(terraform) = official() else {
        return;
    };
    let cases = [
        ("empty.tf", "", ""),
        ("clean.tf", "a = 1", "a = 1"),
        ("untidy.tf", "a=1\nbb = 2", "a  = 1\nbb = 2"),
        ("blank.tf", "\n", "\n"),
        ("crlf.tf", "a=1\r\nb=2", "a = 1\r\nb = 2"),
    ];
    let write = |root: &Path| {
        for (rel, text, _) in cases {
            std::fs::write(root.join(rel), text).unwrap();
        }
    };
    let (_expected_dir, expected) = project();
    write(&expected);
    let status = Command::new(&terraform)
        .args(["fmt", "-recursive"])
        .current_dir(&expected)
        .status()
        .unwrap();
    assert!(status.success(), "terraform fmt failed");
    let (_dir, root) = project();
    write(&root);
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, _, want) in cases {
        for (tool, dir) in [("terraform fmt", &expected), ("rasp fmt", &root)] {
            assert_eq!(
                std::fs::read_to_string(dir.join(rel)).unwrap(),
                want,
                "{tool} on {rel}"
            );
        }
    }
}

#[test]
fn fmt_reports_syntax_errors() {
    if official().is_none() {
        return;
    }
    let (_dir, root) = project();
    std::fs::write(root.join("broken.tf"), "resource \"x\" \"y\" {\n").unwrap();
    let output = rasp(&root, &["fmt", "--check", "broken.tf"]);
    assert!(!output.status.success(), "syntax errors fail");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("Unclosed configuration block"), "{text}");
}

#[test]
fn formatting_does_not_ask_hashicorp_for_a_newer_version() {
    let Some(terraform) = official() else {
        return;
    };
    let (_dir, root) = project();
    let home = tempfile::tempdir().unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "--no-cache"])
        .current_dir(&root)
        .env("RASP_TERRAFORM", terraform)
        .env("HOME", home.path())
        .env("APPDATA", home.path())
        .env("HTTPS_PROXY", &address)
        .env("https_proxy", &address)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env_remove("CHECKPOINT_DISABLE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    proxy.set_nonblocking(true).unwrap();
    assert!(proxy.accept().is_err(), "terraform opened a connection");
    for folder in [".terraform.d", "terraform.d"] {
        assert!(!home.path().join(folder).exists(), "{folder}");
    }
}
