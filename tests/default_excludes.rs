use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

const MARKED: &str = "x\n<<<<<<< HEAD\n";

fn tree(root: &Path, files: &[&str]) {
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    for rel in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let manifest = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ["json", "toml", "xml", "kts", "mod"].contains(&ext));
        let text = if manifest { "" } else { MARKED };
        std::fs::write(path, text).unwrap();
    }
}

fn checked(dir: &Path, args: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["check", "--format", "json"])
        .args(args)
        .current_dir(dir)
        .env("RASP_CACHE_DIR", dir.join(".git").join("rasp-cache"))
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "rasp printed no JSON: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["rule"] == "conflict-markers")
        .map(|diagnostic| diagnostic["path"].as_str().unwrap().replace('\\', "/"))
        .collect()
}

fn assert_only(root: &Path, args: &[&str], sources: &[&str]) {
    let want: BTreeSet<String> = sources.iter().map(|rel| (*rel).to_owned()).collect();
    assert_eq!(checked(root, args), want);
}

#[test]
fn gradle_output_is_skipped_and_build_packages_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        "app/src/main/java/org/demo/build/Task.java",
        "app/src/main/kotlin/org/demo/out/Writer.kt",
        "app/src/test/java/org/demo/build/TaskTest.java",
        "buildSrc/src/main/java/org/demo/build/Plugin.java",
    ];
    let output = [
        "build/classes/java/main/Generated.java",
        "app/build/generated/sources/Generated.java",
        "app/build/tmp/kotlin/Generated.kt",
        "buildSrc/build/generated/Generated.java",
        "app/out/production/Generated.java",
    ];
    let markers = ["settings.gradle.kts", "app/build.gradle.kts"];
    tree(dir.path(), &[&sources[..], &output, &markers].concat());
    assert_only(dir.path(), &[], &sources);
}

#[test]
fn maven_target_is_skipped_and_target_packages_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        "core/src/main/java/org/demo/aop/target/HotSwappable.java",
        "core/src/test/java/org/demo/dist/DistTest.java",
        "core/src/main/resources/org/demo/coverage/report.txt",
    ];
    let output = [
        "target/classes/Generated.java",
        "core/target/generated-sources/Generated.java",
        "core/target/site/coverage/report.txt",
    ];
    tree(
        dir.path(),
        &[&sources[..], &output, &["pom.xml", "core/pom.xml"]].concat(),
    );
    assert_only(dir.path(), &[], &sources);
}

#[test]
fn js_output_and_dependencies_are_skipped_and_src_build_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        "packages/next/src/build/index.ts",
        "packages/ui/src/out/render.ts",
        "packages/ui/src/dist/paths.ts",
        "src/coverage/merge.ts",
    ];
    let output = [
        "dist/index.js",
        "build/static/main.js",
        "out/index.js",
        "coverage/lcov-report/prettify.js",
        "packages/ui/dist/index.js",
        "packages/next/build/index.js",
        "packages/ui/coverage/report.js",
        "node_modules/pkg/src/build/index.js",
        "packages/ui/node_modules/pkg/src/dist/index.js",
        "src/vendor/jquery.js",
    ];
    let markers = [
        "package.json",
        "packages/next/package.json",
        "packages/ui/package.json",
    ];
    tree(dir.path(), &[&sources[..], &output, &markers].concat());
    assert_only(dir.path(), &[], &sources);
}

#[test]
fn rust_and_go_output_is_skipped_and_same_named_modules_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        "src/build/mod.rs",
        "crates/core/src/target/mod.rs",
        "cmd/tool/src/dist/main.go",
    ];
    let output = [
        "target/debug/build/demo/out/generated.rs",
        "crates/core/target/release/build/core/out/generated.rs",
        "vendor/github.com/pkg/errors/errors.go",
        "cmd/tool/vendor/golang.org/x/sys/unix.go",
    ];
    let markers = ["Cargo.toml", "crates/core/Cargo.toml", "go.mod"];
    tree(dir.path(), &[&sources[..], &output, &markers].concat());
    assert_only(dir.path(), &[], &sources);
}

#[test]
fn a_walk_that_starts_inside_src_still_checks_build_packages() {
    let dir = tempfile::tempdir().unwrap();
    let sources = ["app/src/main/java/org/demo/build/Task.java"];
    tree(
        dir.path(),
        &[sources[0], "app/build/generated/Generated.java"],
    );
    assert_only(dir.path(), &["app/src/main/java"], &sources);
    assert_only(dir.path(), &["app/src/main/java/org/demo/build"], &sources);
}

#[test]
fn a_project_inside_a_folder_named_src_still_skips_its_output() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("src").join("demo");
    std::fs::create_dir_all(&project).unwrap();
    let sources = ["lib/Main.java", "src/main/java/org/demo/build/Task.java"];
    tree(
        &project,
        &[
            &sources[..],
            &["build/classes/Generated.java", "dist/index.js"],
        ]
        .concat(),
    );
    assert_only(&project, &[], &sources);
}

#[test]
fn out_and_target_folders_tracked_by_git_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sources = ["target/arm/cpu.c", "video/out/gpu.c", "video/out/wl.c"];
    let output = [
        "audio/out/generated.c",
        "docs/video/out/generated.c",
        "extension/out/main.js",
    ];
    tree(
        root,
        &[&sources[..], &output, &["extension/package.json"]].concat(),
    );
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
    };
    std::fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    git(&["add", "target/arm/cpu.c", "video", "extension"]);
    assert_only(root, &[], &sources);
    git(&["rm", "-rq", "--cached", "target"]);
    assert_only(root, &[], &sources[1..]);
}

#[test]
fn build_and_coverage_folders_tracked_by_git_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sources = [
        "build/release.mjs",
        "build/lib/build/steps.ts",
        "packages/app/build/index.ts",
        "tools/coverage/merge.py",
    ];
    let output = [
        "dist/index.js",
        "packages/app/dist/index.js",
        "packages/ui/build/index.js",
        "packages/ui/coverage/index.js",
    ];
    tree(root, &[&sources[..], &output, &["package.json"]].concat());
    assert!(
        Command::new("git")
            .arg("add")
            .args([&sources[..], &output[..2]].concat())
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    assert_only(root, &[], &sources);
    assert_only(root, &["packages"], &["packages/app/build/index.ts"]);
}

#[test]
fn a_build_folder_is_checked_with_every_version_of_the_git_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sources = [
        "build/steps.mjs",
        "packages/app/build/index.ts",
        "packages/app/index.ts",
    ];
    tree(
        root,
        &[&sources[..], &["packages/ui/build/index.js"]].concat(),
    );
    let git = |args: &[&str]| {
        let status = Command::new("git").args(args).current_dir(root).status();
        assert!(status.unwrap().success(), "{args:?}");
    };
    git(&["add", "-N", "build", "packages/app"]);
    assert_only(root, &[], &sources);
    git(&["update-index", "--index-version", "4"]);
    assert_only(root, &[], &sources);
    git(&["add", "build", "packages/app"]);
    assert_only(root, &[], &sources);
    git(&["update-index", "--index-version", "2"]);
    assert_only(root, &[], &sources);
    git(&["-c", "index.threads=2", "update-index", "--split-index"]);
    assert_only(root, &[], &sources);
    git(&["rm", "-q", "--cached", "packages/app/index.ts"]);
    assert_only(root, &[], &sources);
    git(&["rm", "-q", "-r", "--cached", "build"]);
    assert_only(root, &[], &sources[1..]);
}

#[test]
fn a_tracked_build_folder_that_the_package_publishes_is_output() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    tree(
        root,
        &["index.js", "build/bundle.js", "coverage/prettify.js"],
    );
    for (manifest, checked) in [
        ("{ \"main\": \"./build/bundle.js\" }", &["index.js"][..]),
        ("{ \"files\": [\"build\"] }", &["index.js"]),
        (
            "{ \"scripts\": { \"build\": \"node build/bundle.js\" } }",
            &["index.js", "build/bundle.js"],
        ),
    ] {
        std::fs::write(root.join("package.json"), manifest).unwrap();
        let status = Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .status();
        assert!(status.unwrap().success());
        assert_only(root, &[], checked);
    }
}

#[test]
fn python_packages_named_like_output_folders_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = Vec::new();
    let mut output = Vec::new();
    for name in ["build", "coverage", "dist", "out", "target"] {
        sources.push(format!("tool/{name}/__init__.py"));
        sources.push(format!("tool/{name}/steps/run.py"));
        output.push(format!("{name}/generated.py"));
        output.push(format!("{name}/lib/tool/__init__.py"));
        output.push(format!("tool/{name}/node_modules/pkg/index.js"));
    }
    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    let output: Vec<&str> = output.iter().map(String::as_str).collect();
    tree(
        dir.path(),
        &[&sources[..], &output, &["tool/package.json"]].concat(),
    );
    assert_only(dir.path(), &[], &sources);
    assert_only(dir.path(), &["tool"], &sources);
}
