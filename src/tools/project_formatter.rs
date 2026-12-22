use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;

use super::java::Style;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Java {
    GoogleJavaFormat(Style),
    Other(&'static str),
}

#[derive(Debug, Clone, Default)]
struct Build {
    java: Option<(Java, PathBuf)>,
    ktfmt: Option<PathBuf>,
}

const ANCHORS: &[&str] = &[
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
];

const OTHER_JAVA: &[(&str, &str)] = &[
    (
        r#"\bpalantirJavaFormat\s*[("']|<palantirJavaFormat\b|["']com\.palantir\.java-format["']"#,
        "palantir-java-format",
    ),
    (
        r#"["']io\.spring\.javaformat["']|<artifactId>\s*spring-javaformat-maven-plugin\s*<"#,
        "spring-javaformat",
    ),
    (
        r"<eclipse>|<artifactId>\s*formatter-maven-plugin\s*<",
        "the Eclipse formatter",
    ),
    (r"prettier-plugin-java\b", "prettier-plugin-java"),
];

fn compile(pattern: &str) -> Regex {
    #[expect(clippy::expect_used, reason = "every pattern is a literal")]
    Regex::new(pattern).expect("the pattern is valid")
}

static OTHERS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    OTHER_JAVA
        .iter()
        .map(|(pattern, tool)| (compile(pattern), *tool))
        .collect()
});
static SPOTLESS_ECLIPSE: LazyLock<Regex> = LazyLock::new(|| compile(r"\beclipse\s*\("));
static GOOGLE: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r#"\bgoogleJavaFormat\s*[("']|<googleJavaFormat\b|\bJavaFormatterOptions\.|\bfmt-maven-plugin\b"#,
    )
});
static AOSP: LazyLock<Regex> =
    LazyLock::new(|| compile(r"\baosp\(\)|\bStyle\.AOSP\b|(?i)<style>\s*aosp\s*</style>"));
static KTFMT: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"\bktfmt\s*\(|<ktfmt\b|\bcom\.ncorti\.ktfmt\.gradle\b|\bplugins\.ktfmt\b")
});
static XML_COMMENT: LazyLock<Regex> = LazyLock::new(|| compile("(?s)<!--.*?-->"));
static RELATIVE_PATH: LazyLock<Regex> =
    LazyLock::new(|| compile(r"<relativePath>\s*([^<\s]+)\s*</relativePath>"));
static INCLUDED_BUILD: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"\bincludeBuild\s*\(?\s*["']([^"'$]+)["']"#));

fn without_comments(path: &Path, text: &str) -> String {
    if path.extension().is_some_and(|ext| ext == "xml") {
        return XML_COMMENT.replace_all(text, "").into_owned();
    }
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

fn java_formatter(text: &str) -> Option<Java> {
    if let Some((_, tool)) = OTHERS.iter().find(|(pattern, _)| pattern.is_match(text)) {
        return Some(Java::Other(tool));
    }
    if text.contains("spotless") && SPOTLESS_ECLIPSE.is_match(text) {
        return Some(Java::Other("the Eclipse formatter"));
    }
    GOOGLE.is_match(text).then(|| {
        Java::GoogleJavaFormat(if AOSP.is_match(text) {
            Style::Aosp
        } else {
            Style::Google
        })
    })
}

fn is_script(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name == "pom.xml" || name.ends_with(".gradle") || name.ends_with(".gradle.kts")
        })
}

fn scripts_below(dir: &Path) -> Vec<PathBuf> {
    ignore::WalkBuilder::new(dir)
        .filter_entry(|entry| entry.file_name() != "build")
        .sort_by_file_path(Path::cmp)
        .build()
        .filter_map(Result::ok)
        .map(ignore::DirEntry::into_path)
        .filter(|path| is_script(path) && path.is_file())
        .collect()
}

fn scripts_in(dir: &Path) -> Vec<PathBuf> {
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| is_script(path) && path.is_file())
        .collect();
    scripts.sort();
    scripts
}

fn convention_scripts(dir: &Path) -> Vec<PathBuf> {
    let mut names: BTreeSet<String> = ["gradle", "buildSrc"].map(str::to_owned).into();
    for settings in ["settings.gradle", "settings.gradle.kts"] {
        let path = dir.join(settings);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        names.extend(
            INCLUDED_BUILD
                .captures_iter(&without_comments(&path, &text))
                .filter_map(|found| Some(found.get(1)?.as_str().to_owned())),
        );
    }
    names
        .iter()
        .map(Path::new)
        .filter(|name| {
            name.components()
                .all(|part| matches!(part, Component::Normal(_)))
        })
        .map(|name| dir.join(name))
        .filter(|path| path.is_dir())
        .flat_map(|path| scripts_below(&path))
        .collect()
}

fn read_build(scripts: Vec<PathBuf>) -> Build {
    let mut build = Build::default();
    for path in scripts {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let text = without_comments(&path, &text);
        if build.ktfmt.is_none() && KTFMT.is_match(&text) {
            build.ktfmt = Some(path.clone());
        }
        if let Some(found) = java_formatter(&text)
            && build.java.as_ref().is_none_or(|(known, _)| *known < found)
        {
            build.java = Some((found, path));
        }
    }
    build
}

fn parent_poms(dir: &Path) -> Vec<PathBuf> {
    let mut poms = Vec::new();
    let mut pom = dir.join("pom.xml");
    while let Some(parent) = std::fs::read_to_string(&pom).ok().and_then(|text| {
        let found = RELATIVE_PATH.captures(&text)?.get(1)?.as_str().to_owned();
        let parent = pom.parent()?.join(found);
        let parent = if parent.is_dir() {
            parent.join("pom.xml")
        } else {
            parent
        };
        dunce::canonicalize(&parent).ok()
    }) {
        if poms.contains(&parent) {
            break;
        }
        poms.push(parent.clone());
        pom = parent;
    }
    poms
}

fn build_at(dir: &Path) -> Build {
    if !ANCHORS.iter().any(|name| dir.join(name).is_file()) {
        return Build::default();
    }
    [scripts_in, convention_scripts, parent_poms]
        .iter()
        .map(|scripts| read_build(scripts(dir)))
        .fold(Build::default(), Build::or)
}

impl Build {
    fn or(self, other: Self) -> Self {
        Self {
            java: self.java.or(other.java),
            ktfmt: self.ktfmt.or(other.ktfmt),
        }
    }
}

fn build_of(dir: &Path) -> Build {
    static BUILDS: LazyLock<Mutex<HashMap<PathBuf, Build>>> = LazyLock::new(Mutex::default);
    let mut builds = BUILDS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut below = Vec::new();
    let mut known = Build::default();
    for dir in dir.ancestors() {
        if let Some(build) = builds.get(dir) {
            known = build.clone();
            break;
        }
        below.push(dir);
        if dir.join(".git").exists() {
            break;
        }
    }
    for dir in below.into_iter().rev() {
        known = build_at(dir).or(known);
        drop(builds.insert(dir.to_path_buf(), known.clone()));
    }
    known
}

static NOTES: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

pub(crate) fn take_notes() -> BTreeSet<String> {
    std::mem::take(&mut *NOTES.lock().unwrap_or_else(PoisonError::into_inner))
}

fn left_alone(language: &str, build: &Path, tool: &str, how: &str) {
    let cwd = std::env::current_dir().unwrap_or_default();
    let build = crate::engine::relative(&cwd, dunce::simplified(build));
    _ = NOTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(format!(
            "left the {language} files that {build} formats with {tool} as they are; {how}"
        ));
}

fn folder(path: &Path) -> Option<PathBuf> {
    Some(std::path::absolute(path).ok()?.parent()?.to_path_buf())
}

pub(crate) fn java_style(path: &Path, configured: Option<Style>) -> Option<Style> {
    if configured.is_some() {
        return configured;
    }
    let Some((formatter, build)) = folder(path).and_then(|dir| build_of(&dir).java) else {
        return Some(Style::default());
    };
    match formatter {
        Java::GoogleJavaFormat(style) => Some(style),
        Java::Other(tool) => {
            left_alone(
                "Java",
                &build,
                tool,
                "set `style` in `[fmt.java]` to format them with google-java-format",
            );
            None
        }
    }
}

fn sets_up_ktlint(dir: &Path) -> bool {
    dir.ancestors().any(|dir| {
        std::fs::read_to_string(dir.join(".editorconfig")).is_ok_and(|text| {
            text.lines()
                .any(|line| line.trim_start().starts_with("ktlint"))
        })
    })
}

pub(crate) fn formats_kotlin(path: &Path) -> bool {
    let Some(dir) = folder(path) else {
        return true;
    };
    let Some(build) = build_of(&dir).ktfmt else {
        return true;
    };
    if sets_up_ktlint(&dir) {
        return true;
    }
    left_alone(
        "Kotlin",
        &build,
        "ktfmt",
        "set `ktlint_code_style` in .editorconfig to format them with ktlint",
    );
    false
}

pub(crate) fn identity(files: &[PathBuf], treatment: impl Fn(&Path) -> String) -> String {
    let folders: HashMap<Option<&Path>, &PathBuf> =
        files.iter().map(|file| (file.parent(), file)).collect();
    let treated: BTreeSet<(Option<&Path>, String)> = folders
        .into_iter()
        .map(|(folder, file)| (folder, treatment(file)))
        .collect();
    format!("{treated:?}")
}
