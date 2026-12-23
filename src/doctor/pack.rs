use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context as _, Result, bail};
use semver::{Version, VersionReq};
use serde::Deserialize;
use serde_json::Value;

use super::config::{PackEntry, UrlPack};
use super::index::{Index, entry_url};
use super::lock::{self, LOCAL_SIGNER, Lock, Locked};
use super::remote;
use super::store::{Store, sha256_hex};
use crate::diagnostic::Severity;
use crate::schema::document::{DocumentJson, DocumentNode};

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
    Cache,
    Locked,
    Index,
    Local(String),
    Url(String),
}

impl Source {
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::BuiltIn => "built-in".to_owned(),
            Self::Cache => "cache".to_owned(),
            Self::Locked => "locked".to_owned(),
            Self::Index => "index".to_owned(),
            Self::Local(spec) | Self::Url(spec) => spec.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Loaded {
    pub(crate) pack: Pack,
    pub(crate) source: Source,
}

static VALIDATOR: LazyLock<Result<jsonschema::Validator<DocumentJson>, String>> =
    LazyLock::new(|| {
        let schema: Value = serde_json::from_str(SCHEMA).map_err(|error| error.to_string())?;
        jsonschema::ValidationOptions::<_, DocumentJson>::default()
            .build(&schema)
            .map_err(|error| error.to_string())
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
        .iter_errors(DocumentNode::json(&value))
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

#[derive(Debug, Clone)]
pub(crate) struct Built {
    pub(crate) pack: Pack,
    pub(crate) body: String,
    pub(crate) sha256: String,
}

pub(crate) fn compact(text: &str) -> Result<String> {
    let value: Value = serde_json::from_str(text)?;
    Ok(format!("{}\n", serde_json::to_string(&value)?))
}

pub(crate) fn snapshot() -> Result<Vec<Built>> {
    SNAPSHOT
        .iter()
        .map(|(origin, text)| {
            let body = compact(text)?;
            Ok(Built {
                pack: parse(text, origin)?,
                sha256: sha256_hex(body.as_bytes()),
                body,
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Spec {
    Official { name: String, range: VersionReq },
    Local(PathBuf),
    Url,
}

fn spec(text: &str, root: &Path) -> Result<Spec> {
    if remote::is_url(text) {
        remote::check(text)?;
        return Ok(Spec::Url);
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

#[derive(Debug, Clone, Copy)]
pub(crate) enum Mode<'a> {
    Run {
        lock: Option<&'a Lock>,
        locked: bool,
    },
    Update {
        index: &'a Index,
    },
}

#[derive(Debug)]
pub(crate) struct Resolution {
    pub(crate) packs: Vec<Loaded>,
    pub(crate) locks: Vec<Locked>,
}

#[derive(Debug)]
pub(crate) struct Resolver<'a> {
    root: &'a Path,
    snapshot: Vec<Built>,
    mode: Mode<'a>,
    store: Option<&'a Store>,
    cached_index: std::cell::OnceCell<Option<Index>>,
    resolved: Vec<Loaded>,
    locks: Vec<Locked>,
    seen: BTreeSet<String>,
    stack: Vec<String>,
    pinned_only: bool,
}

fn current() -> Result<Version> {
    Ok(Version::parse(env!("CARGO_PKG_VERSION"))?)
}

fn needs_rasp(pack: &Pack) -> Result<()> {
    if pack.min_rasp > current()? {
        bail!(
            "pack {} {} needs rasp {} or newer",
            pack.name,
            pack.version,
            pack.min_rasp
        );
    }
    Ok(())
}

fn not_in_lock(text: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "pack {text} is not in {}; run rasp doctor update and commit the lock",
        lock::PATH
    )
}

impl<'a> Resolver<'a> {
    #[cfg(test)]
    pub(crate) fn new(root: &'a Path) -> Result<Self> {
        Self::with(
            root,
            Mode::Run {
                lock: None,
                locked: false,
            },
            None,
        )
    }

    pub(crate) fn with(root: &'a Path, mode: Mode<'a>, store: Option<&'a Store>) -> Result<Self> {
        Ok(Self {
            root,
            snapshot: snapshot()?,
            mode,
            store,
            cached_index: std::cell::OnceCell::new(),
            resolved: Vec::new(),
            locks: Vec::new(),
            seen: BTreeSet::new(),
            stack: Vec::new(),
            pinned_only: false,
        })
    }

    pub(crate) const fn pinned_only(mut self) -> Self {
        self.pinned_only = true;
        self
    }

    pub(crate) fn resolve(self, specs: &[PackEntry]) -> Result<Vec<Loaded>> {
        Ok(self.resolution(specs)?.packs)
    }

    pub(crate) fn resolution(mut self, specs: &[PackEntry]) -> Result<Resolution> {
        for entry in specs {
            self.add(entry.spec(), entry.options(), 0)?;
        }
        Ok(Resolution {
            packs: self.resolved,
            locks: self.locks,
        })
    }

    fn check_cycle(&self, name: &str) -> Result<()> {
        if let Some(start) = self.stack.iter().position(|open| open == name) {
            let mut chain = self.stack.get(start..).unwrap_or_default().to_vec();
            chain.push(name.to_owned());
            bail!("pack {name} extends itself: {}", chain.join(" -> "));
        }
        Ok(())
    }

    fn add(&mut self, text: &str, options: Option<&UrlPack>, depth: usize) -> Result<()> {
        if depth > 8 {
            bail!("pack {text}: extends is nested more than 8 levels deep");
        }
        let loaded = match spec(text, self.root)? {
            Spec::Official { name, range } => {
                self.check_cycle(&name)?;
                if self.seen.contains(&name) {
                    return Ok(());
                }
                self.official(text, &name, &range)?
            }
            Spec::Local(path) => match self.local(text, &path)? {
                Some(loaded) => loaded,
                None => return Ok(()),
            },
            Spec::Url => match self.url(text, options)? {
                Some(loaded) => loaded,
                None => return Ok(()),
            },
        };
        _ = self.seen.insert(loaded.pack.name.clone());
        self.stack.push(loaded.pack.name.clone());
        for parent in &loaded.pack.extends {
            self.add(parent, None, depth + 1)?;
        }
        drop(self.stack.pop());
        self.resolved.push(loaded);
        Ok(())
    }

    fn local(&mut self, text: &str, path: &Path) -> Result<Option<Loaded>> {
        let body = crate::engine::read_text(path)
            .with_context(|| format!("cannot read pack {}", path.display()))?;
        let pack = parse(&body, text)?;
        self.check_cycle(&pack.name)?;
        if self.seen.contains(&pack.name) {
            return Ok(None);
        }
        let sha256 = sha256_hex(body.as_bytes());
        if let Mode::Run { lock, locked: true } = self.mode {
            match lock.and_then(|lock| lock.find(text)) {
                None => return Err(not_in_lock(text)),
                Some(entry) if entry.sha256 != sha256 => bail!(
                    "pack {text} changed since {} was written; run rasp doctor update and commit the lock",
                    lock::PATH
                ),
                Some(_) => {}
            }
        }
        needs_rasp(&pack)?;
        self.locks.push(Locked {
            spec: text.to_owned(),
            name: pack.name.clone(),
            version: pack.version.to_string(),
            url: text.to_owned(),
            sha256,
            signer: LOCAL_SIGNER.to_owned(),
        });
        Ok(Some(Loaded {
            pack,
            source: Source::Local(text.to_owned()),
        }))
    }

    fn fetch_url(
        &self,
        text: &str,
        options: Option<&UrlPack>,
        key: Option<&remote::Key>,
    ) -> Result<(Vec<u8>, Locked)> {
        if self.store.is_some_and(|store| store.offline) {
            bail!(
                "pack {text} is not in {} and RASP_OFFLINE is set",
                lock::PATH
            );
        }
        let token = remote::token(text, options)?;
        let bytes = remote::download(text, token.as_ref())?;
        let sha256 = sha256_hex(&bytes);
        let signer = match key {
            None => remote::UNSIGNED.to_owned(),
            Some(key) => {
                let signature = remote::download(&remote::signature_url(text)?, token.as_ref())
                    .with_context(|| format!("pack {text}: cannot download its signature"))?;
                key.verify(text, &bytes, &signature)?;
                if let Some(store) = self.store {
                    store.keep_signature(&sha256, &signature)?;
                }
                key.signer.clone()
            }
        };
        if let Some(store) = self.store {
            store.keep(&sha256, &bytes)?;
        }
        Ok((
            bytes,
            Locked {
                spec: text.to_owned(),
                name: String::new(),
                version: String::new(),
                url: text.to_owned(),
                sha256,
                signer,
            },
        ))
    }

    fn locked_url(
        &self,
        text: &str,
        options: Option<&UrlPack>,
        key: Option<&remote::Key>,
        entry: &Locked,
    ) -> Result<Vec<u8>> {
        let expected = key.map_or(remote::UNSIGNED, |key| key.signer.as_str());
        if entry.signer != expected {
            bail!(
                "pack {text} is locked as {}, but rasp.toml now gives {expected}; run rasp doctor update and commit the lock",
                entry.signer
            );
        }
        let store = self
            .store
            .context("there is no pack cache to download into")?;
        let bytes = match store.cached_body(&entry.sha256) {
            Some(bytes) => bytes,
            None => store.remote_body(
                &entry.url,
                &entry.sha256,
                remote::token(text, options)?.as_ref(),
            )?,
        };
        Ok(bytes)
    }

    fn url(&mut self, text: &str, options: Option<&UrlPack>) -> Result<Option<Loaded>> {
        let key = remote::key(self.root, text, options)?;
        let (bytes, mut entry, pinned) = match self.mode {
            Mode::Update { .. } => {
                let (bytes, entry) = self.fetch_url(text, options, key.as_ref())?;
                (bytes, entry, false)
            }
            Mode::Run { lock, locked } => match lock.and_then(|lock| lock.find(text)) {
                Some(entry) => {
                    let bytes = self
                        .locked_url(text, options, key.as_ref(), entry)
                        .with_context(|| format!("cannot load pack {text}"))?;
                    (bytes, entry.clone(), true)
                }
                None if locked => return Err(not_in_lock(text)),
                None if self.pinned_only => return Ok(None),
                None => {
                    super::store::warn(&format!(
                        "pack {text} is not pinned yet; run rasp doctor update and commit {}",
                        lock::PATH
                    ));
                    let (bytes, entry) = self.fetch_url(text, options, key.as_ref())?;
                    (bytes, entry, false)
                }
            },
        };
        let body = String::from_utf8(bytes).with_context(|| format!("pack {text} is not UTF-8"))?;
        let pack = parse(&body, text)?;
        if pinned && (pack.name != entry.name || pack.version.to_string() != entry.version) {
            bail!(
                "{} lists {} {} for {text}, but its bytes hold {} {}",
                lock::PATH,
                entry.name,
                entry.version,
                pack.name,
                pack.version
            );
        }
        self.check_cycle(&pack.name)?;
        if self.seen.contains(&pack.name) {
            return Ok(None);
        }
        needs_rasp(&pack)?;
        entry.name.clone_from(&pack.name);
        entry.version = pack.version.to_string();
        self.locks.push(entry);
        Ok(Some(Loaded {
            pack,
            source: Source::Url(text.to_owned()),
        }))
    }

    fn official(&mut self, text: &str, name: &str, range: &VersionReq) -> Result<Loaded> {
        match self.mode {
            Mode::Update { index } => self.indexed_pack(text, name, range, index),
            Mode::Run { lock, locked } => {
                if let Some(entry) = lock.and_then(|lock| lock.find(text)) {
                    return self.locked_pack(text, name, entry);
                }
                if locked {
                    return Err(not_in_lock(text));
                }
                self.unlocked(text, name, range)
            }
        }
    }

    fn body(&self, url: &str, sha256: &str, size: Option<u64>) -> Result<String> {
        if let Some(bytes) = self.store.and_then(|store| store.cached_body(sha256)) {
            return String::from_utf8(bytes).context("the cached pack is not UTF-8");
        }
        if let Some(built) = self.snapshot.iter().find(|built| built.sha256 == sha256) {
            return Ok(built.body.clone());
        }
        let store = self
            .store
            .context("there is no pack cache to download into")?;
        String::from_utf8(store.body(url, sha256, size)?).context("the pack is not UTF-8")
    }

    fn locked_pack(&mut self, text: &str, name: &str, entry: &Locked) -> Result<Loaded> {
        if entry.name != name {
            bail!(
                "{} lists {} for {text}; run rasp doctor update",
                lock::PATH,
                entry.name
            );
        }
        let body = self
            .body(&entry.url, &entry.sha256, None)
            .with_context(|| {
                format!(
                    "cannot load {} {} from {}; run rasp doctor update while online",
                    entry.name,
                    entry.version,
                    lock::PATH
                )
            })?;
        let pack = parse(&body, &format!("{}@{}", entry.name, entry.version))?;
        if pack.name != entry.name || pack.version.to_string() != entry.version {
            bail!(
                "{} lists {} {}, but its bytes hold {} {}",
                lock::PATH,
                entry.name,
                entry.version,
                pack.name,
                pack.version
            );
        }
        if !self
            .snapshot
            .iter()
            .any(|built| built.sha256 == entry.sha256)
        {
            needs_rasp(&pack)?;
        }
        self.locks.push(entry.clone());
        Ok(Loaded {
            pack,
            source: Source::Locked,
        })
    }

    fn indexed_pack(
        &mut self,
        text: &str,
        name: &str,
        range: &VersionReq,
        index: &Index,
    ) -> Result<Loaded> {
        let current = current()?;
        let entry = index.pick(name, range, &current).with_context(|| {
            let published = index
                .packs
                .get(name)
                .is_some_and(|all| all.iter().any(|entry| range.matches(&entry.version)));
            if published {
                format!("pack {text}: every matching version needs a newer rasp than {current}")
            } else {
                format!("pack {text}: no published pack matches")
            }
        })?;
        let base = self
            .store
            .map_or(super::index::INDEX_URL, |store| store.url.as_str());
        let url = entry_url(base, &entry.path);
        let body = self
            .body(&url, &entry.sha256, Some(entry.size))
            .with_context(|| format!("cannot download {name} {}", entry.version))?;
        let pack = parse(&body, &url)?;
        if pack.name != name || pack.version != entry.version {
            bail!(
                "{url} holds {} {}, not {name} {}",
                pack.name,
                pack.version,
                entry.version
            );
        }
        self.locks.push(Locked {
            spec: text.to_owned(),
            name: name.to_owned(),
            version: entry.version.to_string(),
            url,
            sha256: entry.sha256.clone(),
            signer: index.key_id.clone(),
        });
        Ok(Loaded {
            pack,
            source: Source::Index,
        })
    }

    fn cached_index(&self) -> Option<&Index> {
        let store = self.store?;
        self.cached_index
            .get_or_init(|| {
                let index = store.cached_index()?;
                if index.expired(jiff::Timestamp::now()) {
                    super::store::warn(&format!(
                        "the cached pack index expired at {}; using the packs built into rasp until rasp doctor update runs",
                        index.expires
                    ));
                    return None;
                }
                Some(index)
            })
            .as_ref()
    }

    fn cached(&self, name: &str, range: &VersionReq) -> Option<(Pack, Locked)> {
        let store = self.store?;
        let index = self.cached_index()?;
        let entry = index.pick(name, range, &current().ok()?)?;
        let body = String::from_utf8(store.cached_body(&entry.sha256)?).ok()?;
        let pack = parse(&body, name).ok()?;
        (pack.name == name && pack.version == entry.version).then(|| {
            let locked = Locked {
                spec: String::new(),
                name: name.to_owned(),
                version: entry.version.to_string(),
                url: entry_url(&store.url, &entry.path),
                sha256: entry.sha256.clone(),
                signer: index.key_id.clone(),
            };
            (pack, locked)
        })
    }

    fn unlocked(&mut self, text: &str, name: &str, range: &VersionReq) -> Result<Loaded> {
        let built = self
            .snapshot
            .iter()
            .filter(|built| built.pack.name == name && range.matches(&built.pack.version))
            .max_by(|a, b| a.pack.version.cmp(&b.pack.version))
            .cloned();
        let cached = self
            .cached(name, range)
            .filter(|(pack, _)| built.as_ref().is_none_or(|b| pack.version > b.pack.version));
        let (pack, mut locked, source) = match (cached, built) {
            (Some((pack, locked)), _) => (pack, locked, Source::Cache),
            (None, Some(built)) => {
                let locked = Locked {
                    spec: String::new(),
                    name: name.to_owned(),
                    version: built.pack.version.to_string(),
                    url: entry_url(
                        super::index::INDEX_URL,
                        &format!("packs/{name}/{}.json", built.pack.version),
                    ),
                    sha256: built.sha256,
                    signer: "built-in".to_owned(),
                };
                (built.pack, locked, Source::BuiltIn)
            }
            (None, None) => bail!("pack {text}: no built-in pack matches"),
        };
        text.clone_into(&mut locked.spec);
        self.locks.push(locked);
        Ok(Loaded { pack, source })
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
            .map(|built| (built.pack.name, built.pack.version))
            .collect();
        assert_eq!(built_in, newest);
    }

    #[test]
    fn compact_bodies_hash_like_the_published_ones() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pinned: BTreeMap<String, Value> = serde_json::from_str(
            &std::fs::read_to_string(root.join("tests/fixtures/doctor/published.json")).unwrap(),
        )
        .unwrap();
        let mut built = BTreeMap::new();
        for entry in walkdir(&root.join("data/doctor/packs")) {
            let text = std::fs::read_to_string(&entry).unwrap();
            let pack = parse(&text, "pack").unwrap();
            let body = compact(&text).unwrap();
            drop(built.insert(
                format!("{}@{}", pack.name, pack.version),
                serde_json::json!({"sha256": sha256_hex(body.as_bytes()), "size": body.len()}),
            ));
        }
        assert_eq!(built, pinned);
        for built in snapshot().unwrap() {
            let key = format!("{}@{}", built.pack.name, built.pack.version);
            assert_eq!(pinned[&key]["sha256"], built.sha256.as_str(), "{key}");
        }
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
            .resolve(&[PackEntry::Spec("rasp/next@^1".to_owned())])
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
        let mut resolver = Resolver::new(Path::new(".")).unwrap();
        resolver.snapshot = [pack("acme/a", "acme/b@^1"), pack("acme/b", "acme/a@^1")]
            .into_iter()
            .map(|pack| Built {
                pack,
                body: String::new(),
                sha256: String::new(),
            })
            .collect();
        let error = resolver
            .resolve(&[PackEntry::Spec("acme/a@^1".to_owned())])
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "pack acme/a extends itself: acme/a -> acme/b -> acme/a"
        );
    }

    #[test]
    fn a_range_no_built_in_pack_matches_is_an_error() {
        let error = Resolver::new(Path::new("."))
            .unwrap()
            .resolve(&[PackEntry::Spec("rasp/strict@^9".to_owned())])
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
