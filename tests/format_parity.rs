use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn official(env: &str, name: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(env) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none()
            || (name == "google-java-format"
                && cfg!(target_os = "macos")
                && cfg!(target_arch = "x86_64")),
        "{env} must point at the official {name} binary in CI"
    );
    None
}

fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    _ = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .unwrap();
    for (rel, text) in files {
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
        .env_remove("RASP_CLANG_FORMAT")
        .env_remove("RASP_GOOGLE_JAVA_FORMAT")
        .env_remove("RASP_BUF")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap()
}

fn piped(program: &Path, args: &[String], dir: &Path, text: &str) -> String {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{} failed", program.display());
    String::from_utf8(output.stdout).unwrap()
}

fn check(files: &[(&str, &str)], official: &Path, args: impl Fn(&Path, &str) -> Vec<String>) {
    let (_dir, root) = project(files);
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let (_expected_dir, expected) = project(files);
    let mut changed = 0;
    for (rel, original) in files {
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        let Some(dir) = expected.join(rel).parent().map(Path::to_path_buf) else {
            continue;
        };
        if args(&expected, rel).is_empty() {
            assert_eq!(got, *original, "{rel} is left alone");
            continue;
        }
        changed += usize::from(got != *original);
        assert_eq!(
            got,
            piped(official, &args(&expected, rel), &dir, original),
            "{rel} differs from {}",
            official.display()
        );
    }
    assert!(changed > 0, "the corpus needed formatting");
    let output = rasp(&root, &["fmt", "--check", "."]);
    assert!(
        output.status.success(),
        "rasp failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn c_family_matches_clang_format() {
    let Some(clang_format) = official("RASP_PARITY_CLANG_FORMAT", "clang-format") else {
        return;
    };
    let files = [
        (
            "src/main.c",
            "#include <stdio.h>\nint main(int argc,char**argv){if(argc>1){printf(\"%s\\n\",argv[1]);}return 0;}\n",
        ),
        (
            "src/vec.hpp",
            "#pragma once\n#include <vector>\nnamespace demo{template<typename T>class Vec{public:Vec(){}std::vector<T> items;};}\n",
        ),
        (
            "lib/widget.cc",
            "#include \"widget.h\"\nvoid Widget::draw( int x , int y ){ for(int i=0;i<x;++i){ paint(i,y); } }\n",
        ),
        (
            "lib/.clang-format",
            "BasedOnStyle: Google\nIndentWidth: 4\n",
        ),
        (
            "lib/widget.h",
            "class Widget{public:void draw(int x,int y);void paint(int,int);};\n",
        ),
    ];
    check(&files, &clang_format, |root, rel| {
        if rel.ends_with(".clang-format") {
            return Vec::new();
        }
        vec![format!("--assume-filename={}", root.join(rel).display())]
    });
}

#[test]
fn java_matches_google_java_format() {
    let Some(gjf) = official("RASP_PARITY_GOOGLE_JAVA_FORMAT", "google-java-format") else {
        return;
    };
    let files = [
        (
            "src/main/java/demo/App.java",
            "package demo;\nimport java.util.List;\nimport java.util.ArrayList;\nimport java.util.Map;\npublic class App{public static void main(String[] args){List<String> names=new ArrayList<>();names.add(\"a\");System.out.println(names);}}\n",
        ),
        (
            "src/main/java/demo/Model.java",
            "package demo;\n\n/** a model */\npublic record Model(String name,int age){public String greet(){return \"hello \"+name;}}\n",
        ),
    ];
    check(&files, &gjf, |_, _| vec!["-".to_owned()]);
    let (_dir, root) = project(&files);
    std::fs::write(
        root.join("rasp.toml"),
        "[fmt.java]\nstyle = \"aosp\"\nremove_unused_imports = false\n",
    )
    .unwrap();
    let output = rasp(&root, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in files {
        let want = piped(
            &gjf,
            &[
                "--aosp".to_owned(),
                "--skip-removing-unused-imports".to_owned(),
                "-".to_owned(),
            ],
            &root,
            original,
        );
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            want,
            "{rel} with [fmt.java]"
        );
    }
}

#[test]
fn java_follows_the_google_java_format_style_of_the_build() {
    let Some(gjf) = official("RASP_PARITY_GOOGLE_JAVA_FORMAT", "google-java-format") else {
        return;
    };
    let source = "package demo;\npublic class App{void go( ){int x=1;}}\n";
    let formatted = |flags: &[&str], root: &Path| {
        let mut args: Vec<String> = flags.iter().map(|flag| (*flag).to_owned()).collect();
        args.push("-".to_owned());
        piped(&gjf, &args, root, source)
    };
    let palantir = "spotless { java { palantirJavaFormat() } }\n";
    let files = [
        (
            "gradle/build.gradle",
            "spotless {\n  java {\n    googleJavaFormat('1.22.0')\n      .aosp()\n  }\n}\n",
            true,
        ),
        (
            "maven/pom.xml",
            "<project><artifactId>spotless-maven-plugin</artifactId><googleJavaFormat>\n<version>1.7</version>\n<style>AOSP</style>\n</googleJavaFormat></project>\n",
            true,
        ),
        (
            "custom/build.gradle.kts",
            "spotless {\n  java {\n    custom(\"google-java-format\") { Formatter(JavaFormatterOptions.builder().style(JavaFormatterOptions.Style.AOSP).build()) }\n  }\n}\n",
            true,
        ),
        (
            "google/build.gradle",
            "spotless {\n  java {\n    googleJavaFormat()\n  }\n}\n",
            false,
        ),
        (
            "mentions/build.gradle",
            "apply plugin: 'eclipse'\neclipse {\n  project { name = 'demo' }\n}\n// spotless { java { palantirJavaFormat() } }\ndependencies {\n  implementation(libs.palantirJavaFormat)\n  checkstyle 'io.spring.javaformat:spring-javaformat-checkstyle:0.0.47'\n}\n",
            false,
        ),
        ("set/build.gradle", palantir, false),
    ];
    let (_dir, root) = project(&[("plain/App.java", source)]);
    for (build, text, _) in files {
        let build = root.join(build);
        std::fs::create_dir_all(build.parent().unwrap()).unwrap();
        std::fs::write(&build, text).unwrap();
        std::fs::write(build.with_file_name("App.java"), source).unwrap();
    }
    std::fs::write(
        root.join("set/rasp.toml"),
        "[fmt.java]\nstyle = \"google\"\n",
    )
    .unwrap();
    let output = rasp(&root, &["fmt", "."]);
    let set = rasp(&root.join("set"), &["fmt", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && set.status.success(), "{stderr}");
    for (build, _, aosp) in files.iter().copied().chain([("plain/pom.xml", "", false)]) {
        let flags: &[&str] = if aosp { &["--aosp"] } else { &[] };
        assert_eq!(
            std::fs::read_to_string(root.join(build).with_file_name("App.java")).unwrap(),
            formatted(flags, &root),
            "{build}\n{stderr}"
        );
    }
}

#[test]
fn java_in_many_batches_matches_google_java_format_file_by_file() {
    let Some(gjf) = official("RASP_PARITY_GOOGLE_JAVA_FORMAT", "google-java-format") else {
        return;
    };
    let templates = [
        "package demo;\nimport java.util.List;\nimport java.util.ArrayList;\npublic class NAME{public List<String> names(){List<String> out=new ArrayList<>();out.add(\"a\");return out;}}\n",
        "package demo;\n\npublic class NAME {\n  int x = 1;\n}\n",
    ];
    let broken = "package demo;\nclass Broken {\n  int x = ;\n}\n";
    let deep = "src/main/java/a_rather_long_package_directory_name/another_long_directory_segment/yet_another_directory_segment";
    let sources: Vec<(String, String)> = (0..4_000)
        .map(|index| {
            let name = format!("Generated{index}");
            let text = templates[index % templates.len()].replace("NAME", &name);
            (format!("{deep}/{name}.java"), text)
        })
        .chain([(format!("{deep}/Broken.java"), broken.to_owned())])
        .collect();
    let files: Vec<(&str, &str)> = sources
        .iter()
        .map(|(rel, text)| (rel.as_str(), text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let broken_path = deep
        .split('/')
        .fold(root.clone(), |path, segment| path.join(segment))
        .join("Broken.java");
    let output = rasp(&root, &["fmt", "--check", "."]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("2,000 files need formatting, 1 file could not be formatted"),
        "{stdout}"
    );
    let mut child = Command::new(&gjf)
        .arg("-")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(broken.as_bytes())
        .unwrap();
    let failed = child.wait_with_output().unwrap();
    let message = String::from_utf8_lossy(&failed.stderr)
        .trim()
        .replace("<stdin>", &broken_path.display().to_string());
    assert!(
        stdout.contains(&format!("failed {deep}/Broken.java  {message}")),
        "{stdout}"
    );
    assert_eq!(rasp(&root, &["fmt", "."]).status.code(), Some(2));
    let expected: Vec<String> = templates
        .iter()
        .map(|template| {
            piped(
                &gjf,
                &["-".to_owned()],
                &root,
                &template.replace("NAME", "Generated"),
            )
        })
        .collect();
    for (index, (rel, _)) in sources.iter().take(4_000).enumerate() {
        let want =
            expected[index % templates.len()].replace("Generated", &format!("Generated{index}"));
        assert_eq!(
            std::fs::read_to_string(root.join(rel)).unwrap(),
            want,
            "{rel}"
        );
    }
    assert_eq!(std::fs::read_to_string(broken_path).unwrap(), broken);
}

#[test]
fn proto_matches_buf_format() {
    let Some(buf) = official("RASP_PARITY_BUF", "buf") else {
        return;
    };
    let files = [
        (
            "proto/demo/v1/user.proto",
            "syntax=\"proto3\";\npackage demo.v1;\nimport \"google/protobuf/timestamp.proto\";\nmessage User{string name=1;google.protobuf.Timestamp created=2;\nenum Kind{KIND_UNSPECIFIED=0;KIND_ADMIN=1;}}\n",
        ),
        (
            "proto/demo/v1/service.proto",
            "syntax = \"proto3\";\npackage demo.v1;\nservice Users {   rpc Get(GetRequest) returns (GetResponse);}\nmessage GetRequest{string id=1;}\nmessage GetResponse{string name=1;}\n",
        ),
    ];
    check(&files, &buf, |_, rel| {
        vec![
            "format".to_owned(),
            format!(
                "--stdin-filepath={}",
                Path::new(rel).file_name().unwrap().to_string_lossy()
            ),
        ]
    });
}

type ProtoFinding = (String, u64, u64, String);

fn buf_lint(buf: &Path, dir: &Path) -> Vec<ProtoFinding> {
    let output = Command::new(buf)
        .args(["lint", "--error-format=json"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            (
                v["path"].as_str().unwrap().replace('\\', "/"),
                v["start_line"].as_u64().unwrap().max(1),
                v["start_column"].as_u64().unwrap().max(1),
                format!("buf/{}", v["type"].as_str().unwrap()),
            )
        })
        .collect()
}

fn proto_findings(root: &Path) -> Vec<ProtoFinding> {
    let output = rasp(root, &["lint", "--output-format", "json", "."]);
    assert!(
        output.status.code().is_some_and(|code| code < 2),
        "rasp lint failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "rasp lint printed invalid JSON ({e}): {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut got: Vec<ProtoFinding> = value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    got.sort();
    got
}

#[test]
fn a_failing_buf_module_leaves_the_findings_of_the_others() {
    let Some(buf) = official("RASP_PARITY_BUF", "buf") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let message = "syntax = \"proto3\";\npackage demo.v1;\nmessage bad_name {}\n";
    for (module, rule) in [("broken", "NO_SUCH_RULE"), ("good", "MESSAGE_PASCAL_CASE")] {
        let module = dir.path().join(module);
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("a.proto"), message).unwrap();
        std::fs::write(
            module.join("buf.yaml"),
            format!("version: v2\nlint:\n  use:\n    - {rule}\n"),
        )
        .unwrap();
    }
    let expected: Vec<ProtoFinding> = buf_lint(&buf, &dir.path().join("good"))
        .into_iter()
        .map(|(path, line, column, rule)| (format!("good/{path}"), line, column, rule))
        .collect();
    assert_eq!(expected.len(), 1);
    assert_eq!(proto_findings(dir.path()), expected);
    let output = rasp(dir.path(), &["lint", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("buf could not lint broken: "), "{stderr}");
}

#[test]
fn proto_lint_matches_buf_lint() {
    let Some(buf) = official("RASP_PARITY_BUF", "buf") else {
        return;
    };
    let files = [
        (
            "buf.yaml",
            "version: v2\nmodules:\n  - path: proto\nlint:\n  use:\n    - STANDARD\n  except:\n    - PACKAGE_VERSION_SUFFIX\n",
        ),
        (
            "proto/demo/v1/user.proto",
            "syntax = \"proto3\";\n\npackage demo.v1;\n\nmessage user_info {\n  string Name = 1;\n}\n\nenum Kind {\n  ADMIN = 0;\n}\n",
        ),
        (
            "proto/other.proto",
            "syntax = \"proto3\";\n\npackage other;\n\nmessage Thing {\n  string id = 1;\n}\n",
        ),
    ];
    let (_dir, root) = project(&files);
    let mut want = buf_lint(&buf, &root);
    want.sort();
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(proto_findings(&root), want);
}

#[test]
fn proto_files_of_a_maven_or_gradle_module_match_buf_lint_in_their_source_folder() {
    let Some(buf) = official("RASP_PARITY_BUF", "buf") else {
        return;
    };
    let address =
        "syntax = \"proto3\";\n\npackage demo;\n\nmessage Address {\n  string streetName = 1;\n}\n";
    let person = "syntax = \"proto3\";\n\npackage demo;\n\nimport \"demo/address.proto\";\nimport \"google/protobuf/timestamp.proto\";\n\nmessage Person {\n  Address homeAddress = 1;\n  google.protobuf.Timestamp born = 2;\n}\n";
    let flat = "syntax = \"proto3\";\n\npackage com.acme.orders;\n\nimport \"item.proto\";\n\nmessage Order {\n  Item firstItem = 1;\n}\n";
    let item = "syntax = \"proto3\";\n\npackage com.acme.orders;\n\nmessage Item {\n  string itemName = 1;\n}\n";
    let rooted = "syntax = \"proto3\";\n\npackage acme.v1;\n\nimport \"protos/acme/v1/kind.proto\";\n\nmessage Shape {\n  Kind shapeKind = 1;\n}\n";
    let kind =
        "syntax = \"proto3\";\n\npackage acme.v1;\n\nmessage Kind {\n  string kindName = 1;\n}\n";
    let folders: &[(&str, &[(&str, &str)])] = &[
        (
            "api/src/main/proto",
            &[
                ("demo/address.proto", address),
                ("demo/person.proto", person),
            ],
        ),
        (
            "store/src/main/proto",
            &[
                ("demo/address.proto", address),
                ("demo/person.proto", person),
            ],
        ),
        (
            "orders/src/test/protobuf",
            &[("item.proto", item), ("order.proto", flat)],
        ),
        (
            "definitions",
            &[
                ("demo/address.proto", address),
                ("demo/person.proto", person),
            ],
        ),
    ];
    let files: Vec<(String, &str)> = folders
        .iter()
        .flat_map(|(folder, files)| {
            files
                .iter()
                .map(move |(rel, text)| (format!("{folder}/{rel}"), *text))
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(rel, text)| (rel.as_str(), *text))
        .collect();
    let (_dir, root) = project(&files);
    let mut want = Vec::new();
    for (folder, _) in folders {
        want.extend(
            buf_lint(&buf, &root.join(folder))
                .into_iter()
                .map(|(path, line, column, rule)| (format!("{folder}/{path}"), line, column, rule)),
        );
    }
    want.sort();
    assert!(want.iter().all(|(_, _, _, rule)| rule != "buf/COMPILE"));
    assert_eq!(proto_findings(&root), want);

    let (_dir, root) = project(&[
        ("protos/acme/v1/kind.proto", kind),
        ("protos/acme/v1/shape.proto", rooted),
    ]);
    let found = proto_findings(&root);
    assert!(
        found.iter().all(|(_, _, _, rule)| rule != "buf/COMPILE"),
        "{found:?}"
    );
}

#[test]
fn a_proto_import_that_only_the_build_provides_is_a_warning() {
    if official("RASP_PARITY_BUF", "buf").is_none() {
        return;
    }
    let broken = "syntax = \"proto3\";\n\npackage demo;\n\nimport \"validate/validate.proto\";\n\nmessage Person {\n  validate.Rules rules = 1;\n}\n";
    let (_dir, root) = project(&[
        ("pom.xml", "<project></project>\n"),
        ("src/main/proto/demo/person.proto", broken),
    ]);
    let output = rasp(&root, &["lint", "."]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(proto_findings(&root), []);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains(
            "buf could not lint src/main/proto/demo/person.proto: line 5 imports a file that is not in src/main/proto"
        ),
        "{stderr}"
    );
    std::fs::write(
        root.join("buf.yaml"),
        "version: v2\nmodules:\n  - path: src/main/proto\n",
    )
    .unwrap();
    assert!(
        proto_findings(&root)
            .iter()
            .any(|(_, line, _, rule)| *line == 5 && rule == "buf/COMPILE")
    );
}

#[test]
fn a_missing_proto_import_is_an_error_without_a_build_that_provides_it() {
    let Some(buf) = official("RASP_PARITY_BUF", "buf") else {
        return;
    };
    let broken = "syntax = \"proto3\";\n\npackage demo;\n\nimport \"demo/missing.proto\";\n\nmessage Person {\n  demo.Gone gone = 1;\n}\n";
    let (_dir, root) = project(&[("demo/person.proto", broken)]);
    let mut want = buf_lint(&buf, &root);
    want.sort();
    assert!(
        want.iter()
            .any(|(_, line, _, rule)| *line == 5 && rule == "buf/COMPILE"),
        "{want:?}"
    );
    assert_eq!(proto_findings(&root), want);
}
