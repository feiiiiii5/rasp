use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context as _, Result, bail};
use semver::{Version, VersionReq};
use serde::Deserialize;
use serde_json::Value;

use crate::diagnostic::Severity;

const SCHEMA: &str = include_str!("../../schema/doctor-pack-v1.json");

const SNAPSHOT: &[(&str, &str)] = &[
    (
        "rasp/strict/1.1.0.json",
        include_str!("../../data/doctor/packs/rasp/strict/1.1.0.json"),
    ),
    (
        "rasp/react/1.0.0.json",
        include_str!("../../data/doctor/packs/rasp/react/1.0.0.json"),
    ),
    (
        "rasp/next/1.0.0.json",
        include_str!("../../data/doctor/packs/rasp/next/1.0.0.json"),
    ),
    (
        "rasp/swift/1.0.0.json",
        include_str!("../../data/doctor/packs/rasp/swift/1.0.0.json"),
    ),
];

pub(crate) const OFFICIAL: &[&str] = &[
    "rasp/strict@^1",
    "rasp/react@^1",
    "rasp/next@^1",
    "rasp/swift@^1",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pack {
    pub(crate) name: String,
    pub(crate) version: Version,
    pub(crate) min_rasp: Version,
    #[serde(default)]
    pub(crate) extends: Vec<String>,
    pub(crate) when: Option<Condition>,
    pub(crate) oxlint: Option<Value>,
    pub(crate) ruff: Option<Ruff>,
    pub(crate) swiftlint: Option<Value>,
    #[serde(default)]
    pub(crate) native: BTreeMap<String, Value>,
    #[serde(default)]
    pub(crate) overrides: Vec<NativeOverride>,
    #[serde(default)]
    pub(crate) ignore_patterns: Vec<String>,
    #[serde(default)]
    pub(crate) deadcode: BTreeMap<String, Severity>,
    #[serde(default)]
    pub(crate) custom: Vec<Custom>,
    #[serde(default)]
    pub(crate) patterns: Vec<Value>,
    #[serde(default)]
    pub(crate) meta: BTreeMap<String, Meta>,
    pub(crate) score: Option<Score>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct NativeOverride {
    pub(crate) files: Vec<String>,
    pub(crate) rules: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Ruff {
    #[serde(default)]
    pub(crate) select: Vec<String>,
    #[serde(default)]
    pub(crate) ignore: Vec<String>,
    #[serde(default)]
    pub(crate) levels: BTreeMap<String, Severity>,
    #[serde(default)]
    pub(crate) settings: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Custom {
    pub(crate) id: String,
    pub(crate) pattern: String,
    pub(crate) message: String,
    #[serde(default)]
    pub(crate) files: Vec<String>,
    pub(crate) level: Option<Severity>,
    pub(crate) replace: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct Meta {
    pub(crate) category: Option<Category>,
    pub(crate) hint: Option<String>,
    pub(crate) docs: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Score {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) weights: BTreeMap<Category, f64>,
    #[serde(default)]
    pub(crate) severity: Option<SeverityWeights>,
    pub(crate) k: Option<f64>,
    #[serde(default)]
    pub(crate) caps: BTreeMap<Category, f64>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct SeverityWeights {
    pub(crate) error: Option<f64>,
    pub(crate) warn: Option<f64>,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    serde::Serialize,
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Category {
    Security,
    Correctness,
    StateEffects,
    Accessibility,
    Performance,
    Architecture,
    Maintainability,
    DeadCode,
}

impl Category {
    pub(crate) const ALL: [Self; 8] = [
        Self::Security,
        Self::Correctness,
        Self::StateEffects,
        Self::Accessibility,
        Self::Performance,
        Self::Architecture,
        Self::Maintainability,
        Self::DeadCode,
    ];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Security => "security",
            Self::Correctness => "correctness",
            Self::StateEffects => "state-effects",
            Self::Accessibility => "accessibility",
            Self::Performance => "performance",
            Self::Architecture => "architecture",
            Self::Maintainability => "maintainability",
            Self::DeadCode => "dead-code",
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Security => "Security",
            Self::Correctness => "Correctness",
            Self::StateEffects => "State and effects",
            Self::Accessibility => "Accessibility",
            Self::Performance => "Performance",
            Self::Architecture => "Architecture",
            Self::Maintainability => "Maintainability",
            Self::DeadCode => "Dead code",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Condition {
    Any(Vec<Self>),
    All(Vec<Self>),
    Not(Box<Self>),
    Dependency(String),
    File(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    BuiltIn,
    Local(String),
}

impl Source {
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::BuiltIn => "built-in".to_owned(),
            Self::Local(spec) => spec.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Loaded {
    pub(crate) pack: Pack,
    pub(crate) source: Source,
}

static VALIDATOR: LazyLock<Result<jsonschema::Validator, String>> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema).map_err(|error| error.to_string())
});

pub(crate) fn parse(text: &str, origin: &str) -> Result<Pack> {
    let value: Value = if Path::new(origin)
        .extension()
        .is_some_and(|ext| ext == "yaml" || ext == "yml")
    {
        serde_yaml_ng::from_str(text).with_context(|| format!("{origin} is not valid YAML"))?
    } else {
        serde_json::from_str(text).with_context(|| format!("{origin} is not valid JSON"))?
    };
    let validator = VALIDATOR
        .as_ref()
        .map_err(|error| anyhow::anyhow!("the doctor pack schema is invalid: {error}"))?;
    let problems: Vec<String> = validator
        .iter_errors(&value)
        .take(5)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    if !problems.is_empty() {
        bail!(
            "{origin} is not a valid doctor pack: {}",
            problems.join("; ")
        );
    }
    serde_json::from_value(value).with_context(|| format!("{origin} is not a valid doctor pack"))
}

fn snapshot() -> Result<Vec<Pack>> {
    SNAPSHOT
        .iter()
        .map(|(origin, text)| parse(text, origin))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Spec {
    Official { name: String, range: VersionReq },
    Local(PathBuf),
}

fn spec(text: &str, root: &Path) -> Result<Spec> {
    if text.starts_with("http://") || text.starts_with("https://") {
        bail!("pack {text}: packs from a URL need rasp doctor update, which is not available yet");
    }
    let looks_local = text.starts_with("./")
        || text.starts_with("../")
        || text.starts_with('/')
        || [".json", ".yaml", ".yml"]
            .iter()
            .any(|ext| text.ends_with(ext));
    if looks_local {
        return Ok(Spec::Local(root.join(text)));
    }
    let (name, range) = text.split_once('@').unwrap_or((text, "*"));
    if !name
        .split_once('/')
        .is_some_and(|(scope, rest)| !scope.is_empty() && !rest.is_empty() && !rest.contains('/'))
    {
        bail!(
            "pack {text}: expected scope/name@range, like rasp/strict@^1, or a path to a .json or .yaml file"
        );
    }
    let range = VersionReq::parse(range)
        .with_context(|| format!("pack {text}: {range} is not a version range"))?;
    Ok(Spec::Official {
        name: name.to_owned(),
        range,
    })
}

#[derive(Debug)]
pub(crate) struct Resolver<'a> {
    root: &'a Path,
    snapshot: Vec<Pack>,
    resolved: Vec<Loaded>,
    seen: BTreeSet<String>,
    stack: Vec<String>,
}

impl<'a> Resolver<'a> {
    pub(crate) fn new(root: &'a Path) -> Result<Self> {
        Ok(Self {
            root,
            snapshot: snapshot()?,
            resolved: Vec::new(),
            seen: BTreeSet::new(),
            stack: Vec::new(),
        })
    }

    pub(crate) fn resolve(mut self, specs: &[String]) -> Result<Vec<Loaded>> {
        for text in specs {
            self.add(text, 0)?;
        }
        Ok(self.resolved)
    }

    fn check_cycle(&self, name: &str) -> Result<()> {
        if let Some(start) = self.stack.iter().position(|open| open == name) {
            let mut chain = self.stack.get(start..).unwrap_or_default().to_vec();
            chain.push(name.to_owned());
            bail!("pack {name} extends itself: {}", chain.join(" -> "));
        }
        Ok(())
    }

    fn add(&mut self, text: &str, depth: usize) -> Result<()> {
        if depth > 8 {
            bail!("pack {text}: extends is nested more than 8 levels deep");
        }
        let loaded = match spec(text, self.root)? {
            Spec::Official { name, range } => {
                self.check_cycle(&name)?;
                if self.seen.contains(&name) {
                    return Ok(());
                }
                let pack = self
                    .snapshot
                    .iter()
                    .filter(|pack| pack.name == name && range.matches(&pack.version))
                    .max_by(|a, b| a.version.cmp(&b.version))
                    .cloned()
                    .with_context(|| format!("pack {text}: no built-in pack matches"))?;
                Loaded {
                    pack,
                    source: Source::BuiltIn,
                }
            }
            Spec::Local(path) => {
                let body = crate::engine::read_text(&path)
                    .with_context(|| format!("cannot read pack {}", path.display()))?;
                let pack = parse(&body, text)?;
                self.check_cycle(&pack.name)?;
                if self.seen.contains(&pack.name) {
                    return Ok(());
                }
                let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
                if pack.min_rasp > current {
                    bail!(
                        "pack {} {} needs rasp {} or newer",
                        pack.name,
                        pack.version,
                        pack.min_rasp
                    );
                }
                Loaded {
                    pack,
                    source: Source::Local(text.to_owned()),
                }
            }
        };
        _ = self.seen.insert(loaded.pack.name.clone());
        self.stack.push(loaded.pack.name.clone());
        for parent in &loaded.pack.extends {
            self.add(parent, depth + 1)?;
        }
        drop(self.stack.pop());
        self.resolved.push(loaded);
        Ok(())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Project {
    dependencies: BTreeSet<String>,
    paths: Vec<String>,
}

impl Project {
    pub(crate) fn detect(root: &Path) -> Self {
        let mut project = Self::default();
        for entry in crate::engine::walk(&[root.to_path_buf()], false) {
            if !entry.is_dir
                && entry
                    .path
                    .file_name()
                    .is_some_and(|name| name == "package.json")
            {
                project.read_manifest(&entry.path);
            }
            project
                .paths
                .push(crate::engine::relative(root, &entry.path));
        }
        project
    }

    fn read_manifest(&mut self, path: &Path) {
        let Some(manifest) = crate::engine::read_text(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        else {
            return;
        };
        for field in [
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ] {
            if let Some(table) = manifest.get(field).and_then(Value::as_object) {
                self.dependencies.extend(table.keys().cloned());
            }
        }
    }

    pub(crate) fn matches(&self, condition: &Condition) -> bool {
        match condition {
            Condition::Any(all) => all.iter().any(|c| self.matches(c)),
            Condition::All(all) => all.iter().all(|c| self.matches(c)),
            Condition::Not(inner) => !self.matches(inner),
            Condition::Dependency(name) => self.dependencies.contains(name),
            Condition::File(pattern) => globset::GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map(|glob| glob.compile_matcher())
                .is_ok_and(|glob| self.paths.iter().any(|path| glob.is_match(path))),
        }
    }
}

pub(crate) fn applies(loaded: &Loaded, project: &Project) -> bool {
    loaded
        .pack
        .when
        .as_ref()
        .is_none_or(|condition| project.matches(condition))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snapshot_holds_the_newest_version_of_every_pack_in_the_repository() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/doctor/packs");
        let mut newest: BTreeMap<String, Version> = BTreeMap::new();
        for entry in walkdir(&dir) {
            let text = std::fs::read_to_string(&entry).unwrap();
            let pack = parse(&text, &entry.display().to_string()).unwrap();
            let expected = format!("{}.json", pack.version);
            assert!(
                entry.ends_with(Path::new(&pack.name).join(&expected)),
                "{} must live at {}/{expected}",
                entry.display(),
                pack.name
            );
            let slot = newest
                .entry(pack.name)
                .or_insert_with(|| pack.version.clone());
            if pack.version > *slot {
                *slot = pack.version;
            }
        }
        let built_in: BTreeMap<String, Version> = snapshot()
            .unwrap()
            .into_iter()
            .map(|pack| (pack.name, pack.version))
            .collect();
        assert_eq!(built_in, newest);
    }

    fn walkdir(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(walkdir(&path));
            } else {
                files.push(path);
            }
        }
        files
    }

    #[test]
    fn extends_resolve_before_the_pack_that_names_them() {
        let root = Path::new(".");
        let resolved = Resolver::new(root)
            .unwrap()
            .resolve(&["rasp/next@^1".to_owned()])
            .unwrap();
        let names: Vec<&str> = resolved.iter().map(|l| l.pack.name.as_str()).collect();
        assert_eq!(names, ["rasp/strict", "rasp/react", "rasp/next"]);
    }

    #[test]
    fn packs_that_extend_each_other_are_an_error_naming_the_cycle() {
        let pack = |name: &str, parent: &str| {
            parse(
                &serde_json::json!({
                    "schemaVersion": 1,
                    "name": name,
                    "version": "1.0.0",
                    "minRasp": "0.1.0",
                    "extends": [parent],
                })
                .to_string(),
                "pack.json",
            )
            .unwrap()
        };
        let resolver = Resolver {
            root: Path::new("."),
            snapshot: vec![pack("acme/a", "acme/b@^1"), pack("acme/b", "acme/a@^1")],
            resolved: Vec::new(),
            seen: BTreeSet::new(),
            stack: Vec::new(),
        };
        let error = resolver.resolve(&["acme/a@^1".to_owned()]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "pack acme/a extends itself: acme/a -> acme/b -> acme/a"
        );
    }

    #[test]
    fn a_range_no_built_in_pack_matches_is_an_error() {
        let error = Resolver::new(Path::new("."))
            .unwrap()
            .resolve(&["rasp/strict@^9".to_owned()])
            .unwrap_err();
        assert!(
            error.to_string().contains("no built-in pack matches"),
            "{error}"
        );
    }

    #[test]
    fn a_pack_with_a_command_field_is_rejected() {
        let error = parse(
            r#"{"schemaVersion":1,"name":"a/b","version":"1.0.0","minRasp":"0.1.0","run":"rm -rf /"}"#,
            "evil.json",
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("not a valid doctor pack"),
            "{error}"
        );
    }

    #[test]
    fn conditions_match_dependencies_and_files() {
        let project = Project {
            dependencies: ["react".to_owned()].into(),
            paths: vec!["next.config.mjs".to_owned(), "ios/App.swift".to_owned()],
        };
        let parse = |text: &str| serde_json::from_str::<Condition>(text).unwrap();
        assert!(project.matches(&parse(r#"{"dependency":"react"}"#)));
        assert!(!project.matches(&parse(r#"{"dependency":"next"}"#)));
        assert!(project.matches(&parse(r#"{"file":"next.config.*"}"#)));
        assert!(!project.matches(&parse(r#"{"file":"*.swift"}"#)));
        assert!(project.matches(&parse(r#"{"file":"**/*.swift"}"#)));
        assert!(project.matches(&parse(
            r#"{"all":[{"dependency":"react"},{"not":{"dependency":"vue"}}]}"#
        )));
    }
}
