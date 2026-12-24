use std::path::{Path, PathBuf};
use std::process::Command;

const JAVA: &str = "package demo;\npublic class App{void go( ){int x=1;}}\n";
const KOTLIN: &str = "package demo\n\nclass  App {\n  val x=1\n}\n";

const POM_SPOTLESS_ECLIPSE: &str = "<project><build><plugins><plugin>\n<artifactId>spotless-maven-plugin</artifactId>\n<configuration><java><eclipse><file>style.xml</file></eclipse></java></configuration>\n</plugin></plugins></build></project>\n";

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

fn fmt(root: &Path, path: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .args(["fmt", path])
        .current_dir(root)
        .env_remove("GITHUB_ACTIONS")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

#[test]
fn java_is_left_alone_when_the_build_names_another_formatter() {
    let builds: &[(&[(&str, &str)], &str)] = &[
        (&[("pom.xml", POM_SPOTLESS_ECLIPSE)], "pom.xml"),
        (
            &[(
                "pom.xml",
                "<project><plugin><artifactId>spotless-maven-plugin</artifactId><java><palantirJavaFormat/></java></plugin></project>\n",
            )],
            "pom.xml",
        ),
        (
            &[(
                "pom.xml",
                "<project><plugin>\n<artifactId>formatter-maven-plugin</artifactId>\n</plugin></project>\n",
            )],
            "pom.xml",
        ),
        (
            &[(
                "pom.xml",
                "<project><plugin>\n<artifactId>spring-javaformat-maven-plugin</artifactId>\n</plugin></project>\n",
            )],
            "pom.xml",
        ),
        (
            &[(
                "build.gradle",
                "plugins {\n  id 'com.diffplug.spotless'\n}\nspotless {\n  java {\n    palantirJavaFormat()\n  }\n}\n",
            )],
            "build.gradle",
        ),
        (
            &[(
                "build.gradle",
                "plugins {\n  id 'io.spring.javaformat'\n}\n",
            )],
            "build.gradle",
        ),
        (
            &[
                ("settings.gradle.kts", "rootProject.name = \"demo\"\n"),
                (
                    "gradle/plugins/src/main/kotlin/style.gradle.kts",
                    "plugins {\n  id(\"com.diffplug.spotless\")\n}\nspotless {\n  java {\n    eclipse(version).configFile(file)\n  }\n}\n",
                ),
            ],
            "gradle/plugins/src/main/kotlin/style.gradle.kts",
        ),
        (
            &[
                (
                    "settings.gradle.kts",
                    "pluginManagement {\n  includeBuild(\"conventions\")\n}\n",
                ),
                (
                    "conventions/src/main/kotlin/style.gradle.kts",
                    "spotless { java { palantirJavaFormat() } }\n",
                ),
            ],
            "conventions/src/main/kotlin/style.gradle.kts",
        ),
        (
            &[
                ("parent/pom.xml", POM_SPOTLESS_ECLIPSE),
                (
                    "core/pom.xml",
                    "<project><parent><artifactId>parent</artifactId><relativePath>../parent/pom.xml</relativePath></parent></project>\n",
                ),
            ],
            "parent/pom.xml",
        ),
    ];
    for (build, named) in builds {
        let mut files = build.to_vec();
        files.push(("core/src/main/java/demo/App.java", JAVA));
        let (_dir, root) = project(&files);
        for _ in 0..2 {
            let stderr = fmt(&root, ".");
            assert_eq!(
                read(&root, "core/src/main/java/demo/App.java"),
                JAVA,
                "{build:?}\n{stderr}"
            );
            assert_eq!(
                stderr.matches("left the Java files").count(),
                1,
                "{build:?}\n{stderr}"
            );
            assert!(stderr.contains(named), "{build:?}\n{stderr}");
        }
    }
}

#[test]
fn kotlin_is_left_alone_when_the_build_names_ktfmt() {
    let builds: &[(&str, &str)] = &[
        (
            "build.gradle.kts",
            "spotless {\n  kotlin {\n    ktfmt(libs.ktfmt.get().version).googleStyle()\n  }\n}\n",
        ),
        (
            "build.gradle.kts",
            "plugins {\n  id(\"com.ncorti.ktfmt.gradle\") version \"0.26.0\"\n}\n",
        ),
        (
            "pom.xml",
            "<project><plugin><artifactId>spotless-maven-plugin</artifactId><kotlin><ktfmt></ktfmt></kotlin></plugin></project>\n",
        ),
    ];
    for (rel, build) in builds {
        let (_dir, root) = project(&[(rel, build), ("src/main/kotlin/App.kt", KOTLIN)]);
        let stderr = fmt(&root, "src");
        assert_eq!(read(&root, "src/main/kotlin/App.kt"), KOTLIN, "{stderr}");
    }
}
