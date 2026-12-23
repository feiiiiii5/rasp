#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const ORIGINAL: &str = "fn original() {}\n";

struct Toolchains {
    _dir: tempfile::TempDir,
    state: PathBuf,
    bin: PathBuf,
}

fn executable(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn toolchains() -> Toolchains {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().canonicalize().unwrap();
    let bin = state.join("bin");
    for name in ["pinned", "default"] {
        executable(
            &state.join(name).join("rustfmt"),
            &format!(
                "#!/bin/sh\ncat >/dev/null\necho {name} >>'{}/calls'\nprintf 'fn {name}() {{}}\\n'\n",
                state.display()
            ),
        );
    }
    let state_text = state.display();
    executable(
        &bin.join("rustup"),
        &format!(
            r#"#!/bin/sh
[ "$RUSTUP_AUTO_INSTALL" = 0 ] || {{ echo "error: rasp let rustup install a toolchain" >&2; exit 3; }}
case "$*" in
  "which rustfmt")
    [ -f '{state_text}/pinned-installed' ] && {{ echo '{state_text}/pinned/rustfmt'; exit 0; }}
    echo "error: toolchain '9.9.9-test' is not installed" >&2; exit 1 ;;
  "default") echo "stable-test (default)" ;;
  "which rustfmt --toolchain stable-test")
    [ -f '{state_text}/no-default' ] && {{ echo "error: 'rustfmt' is not installed for the toolchain 'stable-test'" >&2; exit 1; }}
    echo '{state_text}/default/rustfmt' ;;
  *) echo "error: unexpected rustup $*" >&2; exit 2 ;;
esac
"#
        ),
    );
    Toolchains {
        _dir: dir,
        state,
        bin,
    }
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"9.9.9\"\n",
    )
    .unwrap();
    std::fs::write(root.join("src/lib.rs"), ORIGINAL).unwrap();
    (dir, root)
}

fn calls(toolchains: &Toolchains) -> String {
    std::fs::read_to_string(toolchains.state.join("calls"))
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn fmt(root: &Path, toolchains: &Toolchains, cache: &Path) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", "src/lib.rs"])
        .current_dir(root)
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", toolchains.bin.display()),
        )
        .env("RUSTUP_HOME", toolchains.state.join("rustup-home"))
        .env("RASP_CACHE_DIR", cache)
        .env("NO_COLOR", "1")
        .env_remove("RASP_NO_CACHE")
        .env_remove("RASP_RUSTFMT")
        .env_remove("RASP_RUSTUP")
        .env_remove("RUSTUP_TOOLCHAIN")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(root.join("src/lib.rs")).unwrap();
    std::fs::write(root.join("src/lib.rs"), ORIGINAL).unwrap();
    (text, printed)
}

#[test]
fn a_missing_pinned_toolchain_falls_back_to_the_default_without_installing() {
    let toolchains = toolchains();
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project();
    let (text, printed) = fmt(&root, &toolchains, cache.path());
    assert_eq!(text, "fn default() {}\n", "{printed}");
    assert!(printed.contains("rustfmt from stable-test"), "{printed}");
    assert!(printed.contains("9.9.9-test"), "{printed}");
    assert_eq!(
        printed.matches("rustfmt from stable-test").count(),
        1,
        "{printed}"
    );
}

#[test]
fn results_from_the_default_toolchain_are_not_reused_once_the_pin_is_installed() {
    let toolchains = toolchains();
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project();
    assert_eq!(fmt(&root, &toolchains, cache.path()).0, "fn default() {}\n");
    assert_eq!(fmt(&root, &toolchains, cache.path()).0, "fn default() {}\n");
    assert_eq!(calls(&toolchains), "default default");
    std::fs::write(toolchains.state.join("pinned-installed"), "").unwrap();
    let (text, printed) = fmt(&root, &toolchains, cache.path());
    assert_eq!(text, "fn pinned() {}\n", "{printed}");
    assert!(!printed.contains("rustfmt from"), "{printed}");
    assert_eq!(fmt(&root, &toolchains, cache.path()).0, "fn pinned() {}\n");
    assert_eq!(calls(&toolchains), "default default pinned pinned");
    std::fs::remove_file(toolchains.state.join("pinned-installed")).unwrap();
    assert_eq!(fmt(&root, &toolchains, cache.path()).0, "fn default() {}\n");
}

#[test]
fn without_any_rustfmt_the_file_fails_with_the_install_hint() {
    let toolchains = toolchains();
    std::fs::write(toolchains.state.join("no-default"), "").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (_dir, root) = project();
    let (text, printed) = fmt(&root, &toolchains, cache.path());
    assert_eq!(text, ORIGINAL, "{printed}");
    assert!(
        printed.contains("rustup component add rustfmt"),
        "{printed}"
    );
}
