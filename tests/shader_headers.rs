use std::path::Path;
use std::process::{Command, Output};

const SHADERS: &[(&str, &str)] = &[
    (
        "shaders/uniforms.sh",
        "/*\n * Shared parameters.\n */\n\nuniform vec4 u_params[2];\n\n#define u_time   u_params[0].x\n#define u_scale  u_params[1].x\n",
    ),
    (
        "shaders/common.sh",
        "#ifndef COMMON_SH\n#define COMMON_SH\nuniform vec4 u_color;\n\n#endif\n\n",
    ),
    (
        "shaders/noise.sh",
        "\n// Value noise.\nuniform vec4 u_seed;\n",
    ),
];

const SCRIPT: &str = "build() {\n  cat >probe.c <<EOF\n#include <stdio.h>\n#define A 1\nEOF\n}\n";

fn rasp(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_NO_CACHE", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

#[test]
fn shader_headers_named_like_shell_scripts_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("shaders")).unwrap();
    for (rel, text) in SHADERS {
        std::fs::write(root.join(rel), text).unwrap();
    }
    std::fs::write(root.join("probe.sh"), SCRIPT).unwrap();
    let lint = rasp(root, &["lint", "--output-format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&lint.stdout).unwrap();
    let mut found: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["path"].as_str().unwrap())
        .collect();
    found.dedup();
    assert_eq!(found, ["probe.sh"], "{report}");
    let fmt = rasp(root, &["fmt"]);
    assert!(
        fmt.status.success(),
        "{}{}",
        String::from_utf8_lossy(&fmt.stdout),
        String::from_utf8_lossy(&fmt.stderr)
    );
    for (rel, text) in SHADERS {
        assert_eq!(&std::fs::read_to_string(root.join(rel)).unwrap(), text);
    }
    assert_eq!(
        std::fs::read_to_string(root.join("probe.sh")).unwrap(),
        SCRIPT.replace("  cat", "\tcat")
    );
}
