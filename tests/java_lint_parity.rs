use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

type Key = (String, u64, u64, String);

fn parity(var: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(var) {
        return Some(PathBuf::from(path));
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "{var} must point at the official tool in CI"
    );
    None
}

const FILES: &[(&str, &str)] = &[
    (
        "src/main/java/demo/App.java",
        "package demo;\nimport java.util.List;\npublic class App {\n  public static void main(String[] args){ int x=1; if(x==1){} System.out.println(\"hi\"); }\n}\n",
    ),
    (
        "src/main/java/demo/Box.java",
        "package demo;\n\nclass Box {\n    private int Value;\n    void set(int v) { try { Value = v; } catch (Exception e) {} }\n}\n",
    ),
];

fn project(config: Option<&str>) -> (tempfile::TempDir, PathBuf) {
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
    if let Some(config) = config {
        std::fs::write(root.join("rasp.toml"), config).unwrap();
    }
    (dir, root)
}

fn rasp(root: &Path, java: &Path, args: &[&str]) -> std::process::Output {
    rasp_with(root, java, args, &[])
}

fn rasp_with(
    root: &Path,
    java: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(args)
        .current_dir(root)
        .env("RASP_JAVA", java)
        .env_remove("RASP_CHECKSTYLE")
        .env_remove("RASP_PMD")
        .env_remove("RASP_GOOGLE_JAVA_FORMAT_JAR")
        .env_remove("GITHUB_ACTIONS")
        .envs(envs.iter().copied())
        .output()
        .unwrap()
}

fn rasp_findings(root: &Path, java: &Path, prefix: &str) -> BTreeSet<Key> {
    findings(
        &rasp(root, java, &["lint", "--output-format", "json", "."]),
        prefix,
    )
}

fn findings(output: &std::process::Output, prefix: &str) -> BTreeSet<Key> {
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
    value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule"].as_str().unwrap().starts_with(prefix))
        .map(|d| {
            (
                d["path"].as_str().unwrap().to_owned(),
                d["line"].as_u64().unwrap(),
                d["column"].as_u64().unwrap(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn relative(root: &Path, path: &str) -> String {
    let path = root.join(path);
    dunce::simplified(&path)
        .strip_prefix(dunce::simplified(root))
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn lint_matches_checkstyle() {
    let (Some(java), Some(jar)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_CHECKSTYLE"))
    else {
        return;
    };
    let (_dir, root) = project(None);
    let output = Command::new(&java)
        .arg("-jar")
        .arg(&jar)
        .args(["-c", "/google_checks.xml"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .current_dir(&root)
        .output()
        .unwrap();
    let pattern =
        regex::Regex::new(r"^\[(?:WARN|ERROR|INFO)\] (.+?):(\d+):(?:(\d+):)? .* \[(\w+)\]$")
            .unwrap();
    let want: BTreeSet<Key> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| pattern.captures(line))
        .map(|caps| {
            (
                relative(&root, &caps[1]),
                caps[2].parse().unwrap(),
                caps.get(3).map_or(1, |m| m.as_str().parse().unwrap()),
                format!("checkstyle/{}", &caps[4]),
            )
        })
        .collect();
    assert!(want.len() >= 5, "{want:?}");
    assert_eq!(rasp_findings(&root, &java, "checkstyle/"), want);
}

#[test]
fn lint_over_many_chunks_matches_one_checkstyle_run() {
    let (Some(java), Some(jar)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_CHECKSTYLE"))
    else {
        return;
    };
    let (_dir, root) = project(None);
    let names: Vec<String> = (0..600)
        .map(|n| format!("src/main/java/demo/many/Item{n}.java"))
        .collect();
    std::fs::create_dir_all(root.join("src/main/java/demo/many")).unwrap();
    for (n, name) in names.iter().enumerate() {
        std::fs::write(
            root.join(name),
            format!(
                "package demo.many;\nimport java.util.List;\npublic class Item{n} {{\n  int Value{n};\n  void set(int v){{ if(v==1){{}} Value{n}=v; }}\n}}\n"
            ),
        )
        .unwrap();
    }
    let output = Command::new(&java)
        .arg("-jar")
        .arg(&jar)
        .args(["-c", "/google_checks.xml"])
        .args(FILES.iter().map(|(rel, _)| *rel))
        .args(&names)
        .current_dir(&root)
        .output()
        .unwrap();
    let pattern =
        regex::Regex::new(r"^\[(?:WARN|ERROR|INFO)\] (.+?):(\d+):(?:(\d+):)? .* \[(\w+)\]$")
            .unwrap();
    let want: BTreeSet<Key> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| pattern.captures(line))
        .map(|caps| {
            (
                relative(&root, &caps[1]),
                caps[2].parse().unwrap(),
                caps.get(3).map_or(1, |m| m.as_str().parse().unwrap()),
                format!("checkstyle/{}", &caps[4]),
            )
        })
        .collect();
    let files: BTreeSet<&str> = want.iter().map(|key| key.0.as_str()).collect();
    assert_eq!(
        files.len(),
        names.len() + FILES.len(),
        "every file has findings"
    );
    assert_eq!(rasp_findings(&root, &java, "checkstyle/"), want);
}

#[test]
fn lint_matches_pmd() {
    let (Some(java), Some(pmd)) = (parity("RASP_PARITY_JAVA"), parity("RASP_PARITY_PMD")) else {
        return;
    };
    let (_dir, root) = project(Some("[lint.java]\nengine = \"pmd\"\n"));
    let output = Command::new(&pmd)
        .args([
            "check",
            "--no-cache",
            "--no-progress",
            "-f",
            "json",
            "-R",
            "rulesets/java/quickstart.xml",
            "-d",
        ])
        .arg(
            FILES
                .iter()
                .map(|(rel, _)| *rel)
                .collect::<Vec<_>>()
                .join(","),
        )
        .current_dir(&root)
        .env("JAVA_HOME", java.parent().unwrap().parent().unwrap())
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "pmd printed invalid JSON ({e}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let mut want = BTreeSet::new();
    for file in report["files"].as_array().unwrap() {
        for violation in file["violations"].as_array().unwrap() {
            _ = want.insert((
                relative(&root, file["filename"].as_str().unwrap()),
                violation["beginline"].as_u64().unwrap(),
                violation["begincolumn"].as_u64().unwrap(),
                format!("pmd/{}", violation["rule"].as_str().unwrap()),
            ));
        }
    }
    assert!(want.len() >= 3, "{want:?}");
    assert_eq!(rasp_findings(&root, &java, "pmd/"), want);
}

#[test]
fn jvm_format_matches_the_native_build() {
    let (Some(java), Some(native)) = (
        parity("RASP_PARITY_JAVA"),
        parity("RASP_PARITY_GOOGLE_JAVA_FORMAT"),
    ) else {
        return;
    };
    let (_dir, root) = project(Some("[fmt.java]\nruntime = \"jvm\"\n"));
    let output = rasp(&root, &java, &["fmt", "."]);
    assert!(
        output.status.success(),
        "rasp fmt failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (rel, original) in FILES {
        let expected = Command::new(&native)
            .arg("-")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write as _;
                child.stdin.take().unwrap().write_all(original.as_bytes())?;
                child.wait_with_output()
            })
            .unwrap();
        let got = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_ne!(got, *original, "{rel} was reformatted");
        assert_eq!(got, String::from_utf8(expected.stdout).unwrap(), "{rel}");
    }
}

const NAMED_RULES: &str = r#"<?xml version="1.0"?>
<!DOCTYPE module PUBLIC "-//Checkstyle//DTD Checkstyle Configuration 1.3//EN" "https://checkstyle.org/dtds/configuration_1_3.dtd">
<module name="Checker">
  <module name="TreeWalker">
    <module name="MemberName"/>
    <module name="EmptyBlock"/>
  </module>
</module>
"#;

const NAMED_SUPPRESSIONS: &str = r#"<?xml version="1.0"?>
<!DOCTYPE suppressions PUBLIC "-//Checkstyle//DTD SuppressionFilter Configuration 1.2//EN" "https://checkstyle.org/dtds/suppressions_1_2.dtd">
<suppressions>
  <suppress checks="MemberName" files="Box\.java"/>
</suppressions>
"#;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn checkstyle_rules(root: &Path, java: &Path) -> BTreeSet<(String, String)> {
    rasp_findings(root, java, "checkstyle/")
        .into_iter()
        .map(|(path, _, _, rule)| (path, rule))
        .collect()
}

fn member_name() -> (String, String) {
    (
        "src/main/java/demo/Box.java".to_owned(),
        "checkstyle/MemberName".to_owned(),
    )
}

fn empty_blocks() -> BTreeSet<(String, String)> {
    BTreeSet::from([(
        "src/main/java/demo/App.java".to_owned(),
        "checkstyle/EmptyBlock".to_owned(),
    )])
}

fn all_named() -> BTreeSet<(String, String)> {
    let mut rules = empty_blocks();
    _ = rules.insert(member_name());
    rules
}

fn pom(plugin: &str) -> String {
    format!(
        "<project>\n  <properties>\n    <style.dir>etc/style</style.dir>\n  </properties>\n  <build><plugins>\n    <plugin><artifactId>maven-surefire-plugin</artifactId><configuration><configLocation>none.xml</configLocation></configuration></plugin>\n    <plugin>\n      <groupId>org.apache.maven.plugins</groupId>\n      <artifactId>maven-checkstyle-plugin</artifactId>\n{plugin}\n    </plugin>\n  </plugins></build>\n</project>\n"
    )
}

#[test]
fn lint_uses_the_checkstyle_config_named_in_the_pom() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let plain =
        "<configuration><configLocation>${style.dir}/rules.xml</configLocation></configuration>";
    let suppressed = "<executions><execution><configuration><configLocation>${project.basedir}/etc/style/rules.xml</configLocation><suppressionsLocation>etc/style/quiet.xml</suppressionsLocation></configuration></execution></executions>";
    for (plugin, want) in [(plain, all_named()), (suppressed, empty_blocks())] {
        let (_dir, root) = project(None);
        write(
            &root,
            &[
                ("pom.xml", &pom(plugin)),
                ("etc/style/rules.xml", NAMED_RULES),
                ("etc/style/quiet.xml", NAMED_SUPPRESSIONS),
            ],
        );
        assert_eq!(checkstyle_rules(&root, &java), want, "{plugin}");
    }
}

#[test]
fn lint_uses_the_checkstyle_config_named_in_a_gradle_file() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    for (script, text) in [
        (
            "build.gradle",
            "checkstyle {\n    configFile = rootProject.file('etc/style/checkstyle.xml')\n}\n",
        ),
        (
            "build.gradle.kts",
            "checkstyle {\n    configFile = file(\"$rootDir/etc/style/checkstyle.xml\")\n}\n",
        ),
        (
            "buildSrc/src/main/kotlin/demo.java-conventions.gradle.kts",
            "checkstyle {\n    configDirectory.set(rootProject.file(\"etc/style\"))\n}\n",
        ),
    ] {
        let (_dir, root) = project(None);
        write(
            &root,
            &[(script, text), ("etc/style/checkstyle.xml", NAMED_RULES)],
        );
        assert_eq!(checkstyle_rules(&root, &java), all_named(), "{script}");
    }
}

#[test]
fn a_checkstyle_config_in_rasp_toml_wins_over_the_build_file() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(Some("[lint.java]\nconfig = \"own.xml\"\n"));
    let own = NAMED_RULES.replace("    <module name=\"MemberName\"/>\n", "");
    write(
        &root,
        &[
            (
                "pom.xml",
                &pom(
                    "<configuration><configLocation>etc/style/rules.xml</configLocation></configuration>",
                ),
            ),
            ("etc/style/rules.xml", NAMED_RULES),
            ("own.xml", &own),
        ],
    );
    assert_eq!(checkstyle_rules(&root, &java), empty_blocks());
}

const OLD_RULES: &str = r#"<?xml version="1.0"?>
<!DOCTYPE module PUBLIC "-//Puppy Crawl//DTD Check Configuration 1.2//EN" "http://www.puppycrawl.com/dtds/configuration_1_2.dtd">
<module name="Checker">
  <property name="cacheFile" value="${style.cache.file}"/>
  <module name="SuppressionFilter">
    <property name="file" value="${style.suppressions}" default="suppressions.xml"/>
  </module>
  <module name="Header">
    <property name="headerFile" value="${style.header.dir}/java.header"/>
  </module>
  <module name="RegexpHeader">
    <property name="headerFile" value="${config_loc}/java.header.regex"/>
  </module>
  <module name="TreeWalker">
    <module name="FileContentsHolder"/>
    <module name="com.example.style.OwnCheck"/>
    <module name="LineLength">
      <property name="max" value="60"/>
      <property name="tabWidth" value="4"/>
    </module>
    <module name="JavadocMethod">
      <property name="allowMissingPropertyJavadoc" value="true"/>
      <property name="tokens" value="CLASS_DEF, METHOD_DEF"/>
    </module>
    <module name="MemberName"/>
    <module name="EmptyBlock"/>
  </module>
</module>
"#;

#[test]
fn an_old_checkstyle_config_keeps_every_rule_that_still_exists() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(None);
    write(
        &root,
        &[
            ("config/checkstyle/checkstyle.xml", OLD_RULES),
            ("config/checkstyle/suppressions.xml", NAMED_SUPPRESSIONS),
        ],
    );
    let found: Vec<(String, u64, String)> = rasp_findings(&root, &java, "checkstyle/")
        .into_iter()
        .map(|(path, line, _, rule)| (path, line, rule))
        .collect();
    let config = |line| {
        (
            "config/checkstyle/checkstyle.xml".to_owned(),
            line,
            "checkstyle/config".to_owned(),
        )
    };
    let app = |rule: &str| {
        (
            "src/main/java/demo/App.java".to_owned(),
            4,
            format!("checkstyle/{rule}"),
        )
    };
    assert_eq!(
        found,
        [
            config(8),
            config(11),
            config(15),
            config(16),
            config(22),
            config(23),
            app("LineLength"),
            app("EmptyBlock"),
            (
                "src/main/java/demo/Box.java".to_owned(),
                5,
                "checkstyle/LineLength".to_owned(),
            ),
        ]
    );
}

#[test]
fn a_java_file_that_cannot_be_parsed_leaves_the_others_linted() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(None);
    let all = rasp_findings(&root, &java, "checkstyle/");
    for (rel, text) in [
        (
            "src/main/java/demo/Ax.java",
            "package demo;\n\nclass Ax {\n",
        ),
        ("src/main/java/demo/Bad.java", "not java\nat all;\n"),
    ] {
        std::fs::write(root.join(rel), text).unwrap();
    }
    assert!(all.iter().any(|(path, ..)| path.ends_with("Box.java")));
    assert_eq!(rasp_findings(&root, &java, "checkstyle/"), all);
    let stderr = rasp(&root, &java, &["lint", "."]).stderr;
    let stderr = String::from_utf8_lossy(&stderr);
    for want in [
        "checkstyle could not lint src/main/java/demo/Ax.java: 4:0: mismatched input",
        "checkstyle could not lint src/main/java/demo/Bad.java: 2:0: no viable alternative",
    ] {
        assert!(stderr.contains(want), "{want}\n{stderr}");
    }
}

#[test]
fn java_files_with_non_ascii_names_are_linted_without_a_utf8_locale() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let source = FILES[1].1;
    let named = "src/main/java/demo/Caf\u{e9}.java";
    for (config, prefix) in [
        ("", "checkstyle/"),
        ("[lint.java]\nengine = \"pmd\"\n", "pmd/"),
    ] {
        let (_dir, root) = project(Some(config));
        std::fs::write(root.join(named), source).unwrap();
        let output = rasp_with(
            &root,
            &java,
            &["lint", "--output-format", "json", "."],
            &[("LC_ALL", "C"), ("RASP_NO_CACHE", "1")],
        );
        let found = findings(&output, prefix);
        let at = |path: &str| -> BTreeSet<(u64, u64, String)> {
            found
                .iter()
                .filter(|key| key.0 == path)
                .map(|key| (key.1, key.2, key.3.clone()))
                .filter(|key| key.2 != "checkstyle/OuterTypeFilename")
                .collect()
        };
        let want = at("src/main/java/demo/Box.java");
        assert!(!want.is_empty(), "{prefix} reports the ASCII path");
        assert_eq!(at(named), want, "{prefix}");
    }
}

#[test]
fn a_gradle_checkstyle_config_can_refer_to_its_own_folder() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(None);
    let config = root.join("config/checkstyle");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("checkstyle.xml"),
        "<?xml version=\"1.0\"?>\n<!DOCTYPE module PUBLIC \"-//Checkstyle//DTD Checkstyle Configuration 1.3//EN\" \"https://checkstyle.org/dtds/configuration_1_3.dtd\">\n<module name=\"Checker\">\n  <module name=\"SuppressionFilter\">\n    <property name=\"file\" value=\"${config_loc}/suppressions.xml\"/>\n  </module>\n  <module name=\"TreeWalker\">\n    <module name=\"MemberName\"/>\n    <module name=\"EmptyBlock\"/>\n  </module>\n</module>\n",
    )
    .unwrap();
    std::fs::write(
        config.join("suppressions.xml"),
        "<?xml version=\"1.0\"?>\n<!DOCTYPE suppressions PUBLIC \"-//Checkstyle//DTD SuppressionFilter Configuration 1.2//EN\" \"https://checkstyle.org/dtds/suppressions_1_2.dtd\">\n<suppressions>\n  <suppress checks=\"MemberName\" files=\"Box\\.java\"/>\n</suppressions>\n",
    )
    .unwrap();
    let rules: BTreeSet<(String, String)> = rasp_findings(&root, &java, "checkstyle/")
        .into_iter()
        .map(|(path, _, _, rule)| (path, rule))
        .collect();
    assert_eq!(
        rules,
        BTreeSet::from([(
            "src/main/java/demo/App.java".to_owned(),
            "checkstyle/EmptyBlock".to_owned()
        )])
    );
}

#[test]
fn pmd_reads_a_path_with_a_comma() {
    let Some(java) = parity("RASP_PARITY_JAVA") else {
        return;
    };
    let (_dir, root) = project(Some("[lint.java]\nengine = \"pmd\"\n"));
    let named = "src/main/java/demo/a,b/Box.java";
    std::fs::create_dir_all(root.join("src/main/java/demo/a,b")).unwrap();
    std::fs::write(root.join(named), FILES[1].1).unwrap();
    let found = rasp_findings(&root, &java, "pmd/");
    let at = |path: &str| -> BTreeSet<(u64, u64, String)> {
        found
            .iter()
            .filter(|key| key.0 == path)
            .map(|key| (key.1, key.2, key.3.clone()))
            .collect()
    };
    let want = at("src/main/java/demo/Box.java");
    assert!(!want.is_empty(), "PMD reports the plain path");
    assert_eq!(at(named), want);
}
