use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use etcetera::BaseStrategy as _;
use serde::Serialize;
use serde::de::DeserializeOwned;
use twox_hash::{XxHash3_64, XxHash3_128};

const MAGIC: &[u8; 8] = b"RASPRC04";
const RACY_WINDOW: Duration = Duration::from_secs(2);
const MAX_UNUSED: Duration = Duration::from_hours(30 * 24);
const USE_GRANULARITY: Duration = Duration::from_hours(24);
const ROOT_FILE: &str = "root";
const SHARDS: usize = 256;
const PERSIST_ATTEMPTS: usize = 5;
const PERSIST_PAUSE: Duration = Duration::from_millis(5);
const DEFAULT_MAX_BYTES: u64 = 1 << 30;
const CAP_EVERY: Duration = Duration::from_hours(1);
const CAP_FILE: &str = ".capped";
const USED_FILE: &str = "used";
const USE_STAMP_EVERY: Duration = Duration::from_secs(60);
pub(crate) const MAX_SIZE_ENV: &str = "RASP_CACHE_MAX_SIZE";

pub(crate) fn max_bytes() -> Result<Option<u64>> {
    let Some(value) = std::env::var_os(MAX_SIZE_ENV).filter(|value| !value.is_empty()) else {
        return Ok(Some(DEFAULT_MAX_BYTES));
    };
    let text = value.to_string_lossy();
    if matches!(text.trim(), "0" | "off" | "none" | "unlimited") {
        return Ok(None);
    }
    crate::audit::config::parse_size(&text)
        .map(|bytes| Some(bytes.0))
        .with_context(|| format!("{MAX_SIZE_ENV} is invalid"))
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

fn older_than(path: &Path, age: Duration) -> bool {
    modified(path)
        .and_then(|time| time.elapsed().ok())
        .is_none_or(|elapsed| elapsed >= age)
}

fn last_used(repo: &Path) -> SystemTime {
    modified(&repo.join(USED_FILE))
        .or_else(|| modified(&repo.join(ROOT_FILE)))
        .unwrap_or(UNIX_EPOCH)
}

fn stamp_use(repo: &Path) {
    let used = repo.join(USED_FILE);
    if repo.is_dir() && older_than(&used, USE_STAMP_EVERY) {
        drop(std::fs::write(used, b""));
    }
}

pub(crate) fn enforce_cap(base: &Path, keep: &Path) {
    let checked = base.join(CAP_FILE);
    if !older_than(&checked, CAP_EVERY) {
        return;
    }
    if std::fs::write(&checked, b"").is_err() {
        return;
    }
    let Some(max) = max_bytes().unwrap_or(Some(DEFAULT_MAX_BYTES)) else {
        return;
    };
    _ = trim(base, keep, max);
}

fn shard_bytes(repo: &Path) -> u64 {
    repo_dirs(repo)
        .iter()
        .filter_map(|tool| std::fs::read_dir(tool).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bin"))
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum()
}

#[expect(
    clippy::integer_division,
    reason = "nine tenths of the cap, rounded down"
)]
fn trim(base: &Path, keep: &Path, max: u64) -> u64 {
    let mut repos: Vec<(SystemTime, u64, PathBuf)> = repo_dirs(base)
        .into_iter()
        .map(|repo| (last_used(&repo), shard_bytes(&repo), repo))
        .collect();
    let mut total: u64 = repos.iter().map(|(_, size, _)| size).sum();
    if total <= max {
        return total;
    }
    let goal = max / 10 * 9;
    repos.sort();
    for (_, size, repo) in repos {
        if total <= goal {
            break;
        }
        if repo != keep && std::fs::remove_dir_all(&repo).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    total
}

pub(crate) fn disabled() -> bool {
    std::env::var_os("RASP_NO_CACHE").is_some_and(|value| !value.is_empty() && value != "0")
}

pub(crate) fn configured_dir(root: &Path) -> Option<PathBuf> {
    std::env::var_os("RASP_CACHE_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| root.join(dir))
}

pub(crate) fn dir_inside(root: &Path) -> Option<String> {
    let dir = configured_dir(root)?;
    let dir = dir.canonicalize().unwrap_or(dir);
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let rel = dir.strip_prefix(&root).ok()?;
    (!rel.as_os_str().is_empty()).then(|| rel.to_string_lossy().replace('\\', "/"))
}

pub(crate) fn base_dir(root: &Path) -> Option<PathBuf> {
    if let Some(dir) = configured_dir(root) {
        return Some(dir.join("results"));
    }
    etcetera::choose_base_strategy()
        .ok()
        .map(|base| base.cache_dir().join("rasp").join("results"))
}

pub(crate) const CARGO_TARGET: &str = "cargo-target";
pub(crate) const RUFF_CACHE: &str = "ruff";

fn named_base(root: &Path, name: &str) -> Option<PathBuf> {
    if let Some(dir) = configured_dir(root) {
        return Some(dir.join(name));
    }
    etcetera::choose_base_strategy()
        .ok()
        .map(|base| base.cache_dir().join("rasp").join(name))
}

pub(crate) fn cargo_base(root: &Path) -> Option<PathBuf> {
    named_base(root, CARGO_TARGET)
}

pub(crate) fn ruff_base(root: &Path) -> Option<PathBuf> {
    named_base(root, RUFF_CACHE)
}

pub(crate) fn cargo_target(root: &Path, workspace: &Path) -> Option<PathBuf> {
    let repo = project_dir(&cargo_base(root)?, root)?;
    Some(repo.join(format!(
        "{:016x}",
        XxHash3_64::oneshot(workspace.as_os_str().as_encoded_bytes())
    )))
}

pub(crate) fn ruff_cache(root: &Path) -> Option<PathBuf> {
    project_dir(&ruff_base(root)?, root)
}

fn project_dir(base: &Path, root: &Path) -> Option<PathBuf> {
    let repo = base.join(repo_key(root));
    std::fs::create_dir_all(&repo).ok()?;
    if dir_inside(root).is_some()
        && let Some(configured) = configured_dir(root)
    {
        let ignore = configured.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(&ignore, "*\n").ok()?;
        }
    }
    let marker = repo.join(ROOT_FILE);
    if !marker.exists() {
        write_atomic(&repo, &marker, root.to_str()?.as_bytes()).ok()?;
    }
    Some(repo)
}

fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| tree_size(&entry.path()))
            .sum()
    })
}

pub(crate) fn repo_key(root: &Path) -> String {
    format!(
        "{:016x}",
        XxHash3_64::oneshot(root.as_os_str().as_encoded_bytes())
    )
}

pub(crate) fn repo_dir(root: &Path) -> Option<PathBuf> {
    base_dir(root).map(|dir| dir.join(repo_key(root)))
}

fn build_id() -> u128 {
    static ID: std::sync::LazyLock<u128> = std::sync::LazyLock::new(|| {
        let mut hasher = XxHash3_128::new();
        hasher.write(env!("CARGO_PKG_VERSION").as_bytes());
        let exe = std::env::current_exe().map(|exe| exe.canonicalize().unwrap_or(exe));
        if let Ok(exe) = &exe {
            hasher.write(exe.as_os_str().as_encoded_bytes());
        }
        if let Ok(meta) = exe.and_then(std::fs::metadata) {
            hasher.write(&meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified() {
                hasher.write(&nanos(modified).to_le_bytes());
            }
        }
        hasher.finish_128()
    });
    *ID
}

pub(crate) fn fingerprint(path: &Path) -> Option<u64> {
    let stamp = Stamp::of(path, &std::fs::metadata(path).ok()?);
    if !stamp.known() {
        return None;
    }
    let mut bytes = Vec::with_capacity(56);
    bytes.extend_from_slice(&stamp.size.to_le_bytes());
    bytes.extend_from_slice(&stamp.modified.to_le_bytes());
    bytes.extend_from_slice(&stamp.changed.to_le_bytes());
    bytes.extend_from_slice(&stamp.file.to_le_bytes());
    Some(XxHash3_64::oneshot(&bytes))
}

pub(crate) fn content(bytes: &[u8]) -> u128 {
    XxHash3_128::oneshot(bytes)
}

pub(crate) fn namespace(tool: &str, parts: &[&str]) -> u128 {
    let mut hasher = XxHash3_128::new();
    hasher.write(&build_id().to_le_bytes());
    hasher.write(tool.as_bytes());
    for part in parts {
        hasher.write(&(part.len() as u64).to_le_bytes());
        hasher.write(part.as_bytes());
    }
    hasher.finish_128()
}

fn nanos(time: SystemTime) -> i128 {
    time.duration_since(UNIX_EPOCH).map_or_else(
        |before| -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        |after| i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: i128,
    changed: i128,
    file: u128,
}

impl Stamp {
    const UNKNOWN: Self = Self {
        size: u64::MAX,
        modified: i128::MIN,
        changed: i128::MIN,
        file: u128::MAX,
    };

    fn of(path: &Path, meta: &std::fs::Metadata) -> Self {
        let Ok(modified) = meta.modified() else {
            return Self::UNKNOWN;
        };
        let Some((changed, file)) = identity(path, meta) else {
            return Self::UNKNOWN;
        };
        let latest = nanos(modified).max(changed);
        let now = nanos(SystemTime::now());
        if now.saturating_sub(latest) < i128::try_from(RACY_WINDOW.as_nanos()).unwrap_or(i128::MAX)
        {
            return Self::UNKNOWN;
        }
        Self {
            size: meta.len(),
            modified: nanos(modified),
            changed,
            file,
        }
    }

    fn known(self) -> bool {
        self != Self::UNKNOWN
    }
}

#[cfg(unix)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "matches the Windows lookup, which can fail"
)]
fn identity(_path: &Path, meta: &std::fs::Metadata) -> Option<(i128, u128)> {
    use std::os::unix::fs::MetadataExt as _;
    let changed = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    Some((
        changed,
        (u128::from(meta.dev()) << 64) | u128::from(meta.ino()),
    ))
}

#[cfg(windows)]
fn identity(path: &Path, meta: &std::fs::Metadata) -> Option<(i128, u128)> {
    use std::os::windows::fs::MetadataExt as _;
    let handle = winapi_util::Handle::from_path_any(path).ok()?;
    let info = winapi_util::file::information(&handle).ok()?;
    Some((
        i128::from(meta.creation_time()),
        (u128::from(info.volume_serial_number()) << 64) | u128::from(info.file_index()),
    ))
}

#[cfg(not(any(unix, windows)))]
fn identity(_path: &Path, _meta: &std::fs::Metadata) -> Option<(i128, u128)> {
    None
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[derive(Debug, Clone)]
struct Entry {
    stamp: Stamp,
    content: u128,
    namespace: u128,
    payload: Arc<[u8]>,
    used: u64,
}

type Covers<'a, T> = &'a dyn Fn(&T, u128) -> bool;

impl Entry {
    fn value<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.payload).ok()
    }
}

#[derive(Debug, Default)]
struct Shard {
    loaded: bool,
    dirty: bool,
    entries: HashMap<String, Entry>,
}

#[derive(Debug)]
pub(crate) struct ResultCache {
    dir: Option<PathBuf>,
    root: PathBuf,
    namespace: u128,
    shards: Box<[Mutex<Shard>]>,
}

pub(crate) enum Lookup<T> {
    Hit(T),
    Miss(Option<Pending>),
}

pub(crate) struct Pending {
    index: usize,
    rel: String,
    stamp: Stamp,
    content: u128,
    bytes: Vec<u8>,
}

impl Pending {
    pub(crate) fn release_bytes(&mut self) {
        self.bytes = Vec::new();
    }
}

pub(crate) struct Computed<T> {
    pub(crate) value: T,
    pub(crate) cacheable: bool,
}

impl<T> Computed<T> {
    pub(crate) const fn keep(value: T) -> Self {
        Self {
            value,
            cacheable: true,
        }
    }

    pub(crate) const fn skip(value: T) -> Self {
        Self {
            value,
            cacheable: false,
        }
    }
}

fn shard_of(rel: &str) -> usize {
    usize::from(XxHash3_64::oneshot(rel.as_bytes()).to_le_bytes()[0])
}

fn shard_file(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("{index:02x}.bin"))
}

impl ResultCache {
    fn new(dir: Option<PathBuf>, root: PathBuf, namespace: u128) -> Self {
        Self {
            dir,
            root,
            namespace,
            shards: (0..SHARDS).map(|_| Mutex::default()).collect(),
        }
    }

    pub(crate) fn off() -> Self {
        Self::new(None, PathBuf::new(), 0)
    }

    pub(crate) fn open(root: &Path, tool: &str, namespace: u128) -> Self {
        if disabled() {
            return Self::off();
        }
        let Some(dir) = repo_dir(root).map(|dir| dir.join(tool)) else {
            return Self::off();
        };
        Self::new(Some(dir), root.to_path_buf(), namespace)
    }

    #[cfg(test)]
    fn at(dir: PathBuf, namespace: u128) -> Self {
        Self::new(Some(dir), PathBuf::new(), namespace)
    }

    pub(crate) const fn enabled(&self) -> bool {
        self.dir.is_some()
    }

    fn shard(&self, index: usize) -> Option<MutexGuard<'_, Shard>> {
        let mut shard = self
            .shards
            .get(index)?
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !shard.loaded {
            shard.loaded = true;
            if let Some(dir) = &self.dir {
                shard.entries = std::fs::read(shard_file(dir, index))
                    .ok()
                    .and_then(|bytes| decode(&bytes))
                    .unwrap_or_default();
            }
        }
        Some(shard)
    }

    pub(crate) fn lookup<T, V>(&self, path: &Path, rel: &str, valid: V) -> Lookup<T>
    where
        T: DeserializeOwned,
        V: Fn(&T) -> bool,
    {
        match self.find(path, rel, valid, None) {
            Lookup::Hit((value, _)) => Lookup::Hit(value),
            Lookup::Miss(pending) => Lookup::Miss(pending),
        }
    }

    pub(crate) fn lookup_covering<T: DeserializeOwned>(
        &self,
        path: &Path,
        rel: &str,
        covers: Covers<'_, T>,
    ) -> Lookup<(T, u128)> {
        self.find(path, rel, |_| true, Some(covers))
    }

    pub(crate) fn lookup_text<T: DeserializeOwned>(
        &self,
        rel: &str,
        text: &str,
        covers: Covers<'_, T>,
    ) -> Lookup<(T, u128)> {
        if !self.enabled() {
            return Lookup::Miss(None);
        }
        let index = shard_of(rel);
        let content = content(text.as_bytes());
        let known = self
            .shard(index)
            .and_then(|shard| shard.entries.get(rel).cloned());
        if let Some(entry) = &known
            && entry.namespace == self.namespace
            && let Some(value) = entry
                .value()
                .filter(|value| entry.content == content || covers(value, content))
        {
            return Lookup::Hit((value, content));
        }
        Lookup::Miss(Some(Pending {
            index,
            rel: rel.to_owned(),
            stamp: Stamp::UNKNOWN,
            content,
            bytes: Vec::new(),
        }))
    }

    fn find<T, V>(
        &self,
        path: &Path,
        rel: &str,
        valid: V,
        covers: Option<Covers<'_, T>>,
    ) -> Lookup<(T, u128)>
    where
        T: DeserializeOwned,
        V: Fn(&T) -> bool,
    {
        if !self.enabled() {
            return Lookup::Miss(None);
        }
        let index = shard_of(rel);
        let known = self
            .shard(index)
            .and_then(|shard| shard.entries.get(rel).cloned());
        let Ok(meta) = std::fs::metadata(path) else {
            return Lookup::Miss(None);
        };
        let stamp = Stamp::of(path, &meta);
        if let Some(entry) = &known
            && entry.namespace == self.namespace
            && stamp.known()
            && entry.stamp == stamp
            && let Some(value) = entry.value().filter(&valid)
        {
            self.touch(index, rel, entry.content, stamp);
            return Lookup::Hit((value, entry.content));
        }
        let Ok(bytes) = std::fs::read(path) else {
            return Lookup::Miss(None);
        };
        let content = XxHash3_128::oneshot(&bytes);
        if let Some(entry) = &known
            && entry.namespace == self.namespace
            && (entry.content == content || covers.is_some())
            && let Some(value) = entry.value().filter(&valid).filter(|value| {
                entry.content == content || covers.is_some_and(|covers| covers(value, content))
            })
        {
            self.touch(index, rel, content, stamp);
            return Lookup::Hit((value, content));
        }
        Lookup::Miss(Some(Pending {
            index,
            rel: rel.to_owned(),
            stamp,
            content,
            bytes,
        }))
    }

    pub(crate) fn store<T: Serialize>(&self, pending: Pending, value: &T) {
        let Ok(payload) = serde_json::to_vec(value) else {
            return;
        };
        let Some(mut shard) = self.shard(pending.index) else {
            return;
        };
        drop(shard.entries.insert(
            pending.rel,
            Entry {
                stamp: pending.stamp,
                content: pending.content,
                namespace: self.namespace,
                payload: payload.into(),
                used: now_secs(),
            },
        ));
        shard.dirty = true;
    }

    pub(crate) fn get_or_compute<T, F>(&self, path: &Path, rel: &str, compute: F) -> Option<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce(Option<Vec<u8>>) -> Option<Computed<T>>,
    {
        match self.lookup(path, rel, |_: &T| true) {
            Lookup::Hit(value) => Some(value),
            Lookup::Miss(None) => {
                compute(crate::engine::read_bytes(path)).map(|computed| computed.value)
            }
            Lookup::Miss(Some(mut pending)) => {
                let computed = compute(Some(std::mem::take(&mut pending.bytes)))?;
                if computed.cacheable {
                    self.store(pending, &computed.value);
                }
                Some(computed.value)
            }
        }
    }

    fn touch(&self, index: usize, rel: &str, content: u128, stamp: Stamp) {
        let Some(mut shard) = self.shard(index) else {
            return;
        };
        let now = now_secs();
        if let Some(stored) = shard.entries.get_mut(rel)
            && (stored.stamp != stamp
                || stored.content != content
                || now.saturating_sub(stored.used) >= USE_GRANULARITY.as_secs())
        {
            stored.stamp = stamp;
            stored.content = content;
            stored.used = now;
            shard.dirty = true;
        }
    }

    pub(crate) fn save(&self) -> Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let oldest = now_secs().saturating_sub(MAX_UNUSED.as_secs());
        let mut prepared = false;
        for (index, shard) in self.shards.iter().enumerate() {
            let mut shard = shard
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !shard.dirty {
                continue;
            }
            if !prepared {
                self.prepare(dir)?;
                prepared = true;
            }
            shard.entries.retain(|_, entry| entry.used >= oldest);
            let bytes = encode(&shard.entries);
            write_atomic(dir, &shard_file(dir, index), &bytes)?;
            shard.dirty = false;
        }
        if let Some(repo) = dir.parent() {
            stamp_use(repo);
            if prepared && let Some(base) = repo.parent() {
                enforce_cap(base, repo);
            }
        }
        Ok(())
    }

    fn prepare(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        if self.root.as_os_str().is_empty() {
            return Ok(());
        }
        if dir_inside(&self.root).is_some()
            && let Some(configured) = configured_dir(&self.root)
        {
            let ignore = configured.join(".gitignore");
            if !ignore.exists() {
                std::fs::write(&ignore, "*\n")
                    .with_context(|| format!("cannot write {}", ignore.display()))?;
            }
        }
        let repo = dir.parent().context("cache dir has no parent")?;
        if let Some(name) = dir.file_name() {
            let mut legacy = name.to_os_string();
            legacy.push(".bin");
            drop(std::fs::remove_file(repo.join(legacy)));
        }
        let marker = repo.join(ROOT_FILE);
        if let Some(root) = self.root.to_str()
            && !marker.exists()
        {
            write_atomic(repo, &marker, root.as_bytes())?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = (0..SHARDS)
            .filter_map(|index| self.shard(index))
            .flat_map(|shard| shard.entries.keys().cloned().collect::<Vec<_>>())
            .collect();
        keys.sort();
        keys
    }

    #[cfg(test)]
    fn entry(&self, rel: &str) -> Option<Entry> {
        self.shard(shard_of(rel))?.entries.get(rel).cloned()
    }

    #[cfg(test)]
    fn put(&self, rel: &str, entry: Entry) {
        if let Some(mut shard) = self.shard(shard_of(rel)) {
            drop(shard.entries.insert(rel.to_owned(), entry));
            shard.dirty = true;
        }
    }

    #[cfg(test)]
    fn loaded(&self) -> usize {
        self.shards
            .iter()
            .filter(|shard| {
                shard
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .loaded
            })
            .count()
    }
}

fn write_atomic(dir: &Path, file: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("cannot create a temporary file in {}", dir.display()))?;
    temp.write_all(bytes)?;
    for _ in 1..PERSIST_ATTEMPTS {
        match temp.persist(file) {
            Ok(persisted) => {
                drop(persisted);
                return Ok(());
            }
            Err(error) if lost_race(&error.error, file) => {
                temp = error.file;
                std::thread::sleep(PERSIST_PAUSE);
            }
            Err(error) => return Err(error.into()),
        }
    }
    match temp.persist(file) {
        Ok(persisted) => drop(persisted),
        Err(error) if lost_race(&error.error, file) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn lost_race(error: &std::io::Error, file: &Path) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied && !file.is_dir()
}

impl Drop for ResultCache {
    fn drop(&mut self) {
        drop(self.save());
    }
}

fn encode(entries: &HashMap<String, Entry>) -> Vec<u8> {
    let mut sorted: Vec<(&String, &Entry)> = entries.iter().collect();
    sorted.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut out = Vec::with_capacity(16 + sorted.len() * 96);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(sorted.len() as u64).to_le_bytes());
    for (rel, entry) in sorted {
        out.extend_from_slice(&(rel.len() as u64).to_le_bytes());
        out.extend_from_slice(rel.as_bytes());
        out.extend_from_slice(&entry.stamp.size.to_le_bytes());
        out.extend_from_slice(&entry.stamp.modified.to_le_bytes());
        out.extend_from_slice(&entry.stamp.changed.to_le_bytes());
        out.extend_from_slice(&entry.stamp.file.to_le_bytes());
        out.extend_from_slice(&entry.used.to_le_bytes());
        out.extend_from_slice(&entry.content.to_le_bytes());
        out.extend_from_slice(&entry.namespace.to_le_bytes());
        out.extend_from_slice(&(entry.payload.len() as u64).to_le_bytes());
        out.extend_from_slice(&entry.payload);
    }
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn len(&mut self) -> Option<usize> {
        usize::try_from(u64::from_le_bytes(self.array()?)).ok()
    }
}

fn decode(bytes: &[u8]) -> Option<HashMap<String, Entry>> {
    let mut reader = Reader { bytes };
    if reader.take(MAGIC.len())? != MAGIC {
        return None;
    }
    let count = reader.len()?;
    let mut entries = HashMap::with_capacity(count.min(1 << 20));
    for _ in 0..count {
        let len = reader.len()?;
        let rel = std::str::from_utf8(reader.take(len)?).ok()?.to_owned();
        let size = u64::from_le_bytes(reader.array()?);
        let modified = i128::from_le_bytes(reader.array()?);
        let changed = i128::from_le_bytes(reader.array()?);
        let file = u128::from_le_bytes(reader.array()?);
        let used = u64::from_le_bytes(reader.array()?);
        let content = u128::from_le_bytes(reader.array()?);
        let namespace = u128::from_le_bytes(reader.array()?);
        let len = reader.len()?;
        let payload: Arc<[u8]> = reader.take(len)?.into();
        drop(entries.insert(
            rel,
            Entry {
                stamp: Stamp {
                    size,
                    modified,
                    changed,
                    file,
                },
                content,
                namespace,
                payload,
                used,
            },
        ));
    }
    Some(entries)
}

#[derive(Debug, Default)]
pub(crate) struct Stats {
    pub(crate) repos: usize,
    pub(crate) entries: usize,
    pub(crate) bytes: u64,
    pub(crate) tools: Vec<(String, usize, u64)>,
    pub(crate) stale: usize,
    pub(crate) cargo_builds: usize,
    pub(crate) cargo_bytes: u64,
    pub(crate) ruff_bytes: u64,
    pub(crate) every_repo_bytes: u64,
}

fn repo_dirs(base: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(base).map_or_else(
        |_| Vec::new(),
        |dir| {
            dir.filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        },
    )
}

fn is_stale(repo: &Path) -> bool {
    std::fs::read_to_string(repo.join(ROOT_FILE)).is_ok_and(|root| !Path::new(&root).exists())
}

fn stale_keys(bases: &[PathBuf]) -> std::collections::BTreeSet<std::ffi::OsString> {
    bases
        .iter()
        .flat_map(|base| repo_dirs(base))
        .filter(|repo| is_stale(repo))
        .filter_map(|repo| repo.file_name().map(std::ffi::OsStr::to_os_string))
        .collect()
}

fn bases(root: &Path) -> Vec<PathBuf> {
    base_dir(root)
        .into_iter()
        .chain(cargo_base(root))
        .chain(ruff_base(root))
        .collect()
}

pub(crate) fn stats(root: &Path, all: bool) -> Stats {
    let mut stats = Stats {
        stale: stale_keys(&bases(root)).len(),
        ..Stats::default()
    };
    if let Some(cargo) = cargo_base(root) {
        let repos = if all {
            repo_dirs(&cargo)
        } else {
            vec![cargo.join(repo_key(root))]
        };
        for build in repos.iter().flat_map(|repo| repo_dirs(repo)) {
            stats.cargo_builds += 1;
            stats.cargo_bytes += tree_size(&build);
        }
    }
    if let Some(ruff) = ruff_base(root) {
        let repos = if all {
            repo_dirs(&ruff)
        } else {
            vec![ruff.join(repo_key(root))]
        };
        stats.ruff_bytes = repos
            .iter()
            .flat_map(|repo| std::fs::read_dir(repo).into_iter().flatten())
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name() != ROOT_FILE)
            .map(|entry| tree_size(&entry.path()))
            .sum();
    }
    let Some(base) = base_dir(root) else {
        return stats;
    };
    let every = repo_dirs(&base);
    stats.every_repo_bytes = every.iter().map(|repo| shard_bytes(repo)).sum();
    let repos = if all {
        every
    } else {
        vec![base.join(repo_key(root))]
    };
    let mut tools: HashMap<String, (usize, u64)> = HashMap::new();
    for repo in repos.into_iter().filter(|r| r.is_dir()) {
        stats.repos += 1;
        let Ok(dir) = std::fs::read_dir(&repo) else {
            continue;
        };
        for item in dir.filter_map(Result::ok) {
            let path = item.path();
            let Some(tool) = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.starts_with('.') && path.is_dir())
            else {
                continue;
            };
            let Ok(shards) = std::fs::read_dir(&path) else {
                continue;
            };
            let slot = tools.entry(tool.to_owned()).or_default();
            for shard in shards.filter_map(Result::ok).map(|entry| entry.path()) {
                if shard.extension().is_none_or(|ext| ext != "bin") {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&shard) else {
                    continue;
                };
                let count = decode(&bytes).map_or(0, |entries| entries.len());
                stats.entries += count;
                stats.bytes += bytes.len() as u64;
                slot.0 += count;
                slot.1 += bytes.len() as u64;
            }
        }
    }
    stats.tools = tools.into_iter().map(|(k, (n, b))| (k, n, b)).collect();
    stats.tools.sort();
    stats
}

pub(crate) struct Cleaned {
    pub(crate) removed: Option<PathBuf>,
    pub(crate) cargo: Option<PathBuf>,
    pub(crate) ruff: Option<PathBuf>,
    pub(crate) stale: usize,
}

fn clean_named(
    base: Option<PathBuf>,
    root: &Path,
    all: bool,
    stale: &std::collections::BTreeSet<std::ffi::OsString>,
) -> Result<Option<PathBuf>> {
    let Some(named) = base else {
        return Ok(None);
    };
    let target = if all {
        named.clone()
    } else {
        named.join(repo_key(root))
    };
    if !all {
        for repo in repo_dirs(&named) {
            if repo != target && repo.file_name().is_some_and(|name| stale.contains(name)) {
                std::fs::remove_dir_all(&repo)
                    .with_context(|| format!("cannot remove {}", repo.display()))?;
            }
        }
    }
    let removed = if target.exists() {
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("cannot remove {}", target.display()))?;
        Some(target)
    } else {
        None
    };
    drop(std::fs::remove_dir(&named));
    Ok(removed)
}

pub(crate) fn clean(root: &Path, all: bool) -> Result<Cleaned> {
    let stale = stale_keys(&bases(root));
    let mut cleaned = Cleaned {
        removed: None,
        cargo: clean_named(cargo_base(root), root, all, &stale)?,
        ruff: clean_named(ruff_base(root), root, all, &stale)?,
        stale: if all { 0 } else { stale.len() },
    };
    let Some(base) = base_dir(root) else {
        return Ok(cleaned);
    };
    let target = if all {
        base.clone()
    } else {
        base.join(repo_key(root))
    };
    if !all {
        for repo in repo_dirs(&base) {
            if repo != target && is_stale(&repo) {
                std::fs::remove_dir_all(&repo)
                    .with_context(|| format!("cannot remove {}", repo.display()))?;
            }
        }
    }
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("cannot remove {}", target.display()))?;
        cleaned.removed = Some(target);
    }
    if repo_dirs(&base).is_empty() {
        drop(std::fs::remove_file(base.join(CAP_FILE)));
    }
    drop(std::fs::remove_dir(&base));
    if let Some(configured) = configured_dir(root) {
        drop(std::fs::remove_dir(configured));
    }
    Ok(cleaned)
}

#[cfg(test)]
mod tests;
