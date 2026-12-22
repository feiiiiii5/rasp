use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use etcetera::BaseStrategy as _;
use serde::Serialize;
use serde::de::DeserializeOwned;
use twox_hash::{XxHash3_64, XxHash3_128};

mod stamp;
mod table;

pub(crate) use stamp::{FileState, states};
use stamp::{Stamp, nanos};
use table::{Entry, Fresh, OnDisk, Peek, Table};

const STORE_FILE: &str = "results.bin";
const RECENT_FILE: &str = "recent.bin";
const RECENT_SHARE: usize = 16;
const MAX_PEEKS: usize = 256;
const MAX_UNUSED_SECS: u32 = 30 * 24 * 60 * 60;
const USE_GRANULARITY_SECS: u32 = 24 * 60 * 60;
const ROOT_FILE: &str = "root";
const FRESH_SHARDS: usize = 64;
const PERSIST_ATTEMPTS: usize = 5;
const PERSIST_PAUSE: Duration = Duration::from_millis(5);
const DEFAULT_MAX_BYTES: u64 = 1 << 30;
const CAP_EVERY: Duration = Duration::from_hours(1);
const KEEP_UNFINISHED: Duration = Duration::from_hours(1);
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

fn stored_bytes(repo: &Path) -> u64 {
    repo_dirs(repo).iter().map(|tool| store_size(tool)).sum()
}

fn store_size(tool: &Path) -> u64 {
    std::fs::read_dir(tool)
        .into_iter()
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
        .map(|repo| (last_used(&repo), stored_bytes(&repo), repo))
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
        _ = write_atomic(&repo, &marker, root.to_str()?.as_bytes()).ok()?;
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
    let stamp = FileState::of(path, &std::fs::metadata(path).ok()?).stamp;
    if !stamp.known() {
        return None;
    }
    let mut bytes = Vec::with_capacity(40);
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

fn now_secs() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u32::try_from(since.as_secs()).unwrap_or(u32::MAX)
        })
}

type Covers<'a, T> = &'a dyn Fn(&T, u128) -> bool;

fn decoded<T: DeserializeOwned>(entry: &Entry<'_>) -> Option<T> {
    serde_json::from_slice(entry.payload).ok()
}

#[derive(Debug, Default)]
struct Stored {
    file: PathBuf,
    disk: Option<OnDisk>,
    whole: OnceLock<Table>,
    peeks: AtomicUsize,
    recent: Table,
    seen: [Seen; 2],
}

type Seen = Option<(u64, SystemTime)>;

#[expect(
    clippy::verbose_file_reads,
    reason = "the stamp has to come from the file that is read"
)]
fn read(path: &Path) -> std::io::Result<(Stamp, Vec<u8>)> {
    let mut file = File::open(path)?;
    let state = FileState::of(path, &file.metadata()?);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(state.len).unwrap_or(usize::MAX))?;
    _ = file.read_to_end(&mut bytes)?;
    Ok((state.stamp, bytes))
}

fn seen(dir: &Path) -> [Seen; 2] {
    [STORE_FILE, RECENT_FILE].map(|name| {
        let meta = std::fs::metadata(dir.join(name)).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    })
}

fn table(file: &Path) -> Table {
    std::fs::read(file)
        .ok()
        .and_then(Table::parse)
        .unwrap_or_default()
}

impl Stored {
    fn open(dir: &Path) -> Self {
        Self {
            seen: seen(dir),
            recent: table(&dir.join(RECENT_FILE)),
            disk: OnDisk::open(&dir.join(STORE_FILE)),
            file: dir.join(STORE_FILE),
            whole: OnceLock::new(),
            peeks: AtomicUsize::new(0),
        }
    }

    fn whole(&self) -> &Table {
        self.whole.get_or_init(|| {
            self.disk.as_ref().map_or_else(
                || table(&self.file),
                |disk| disk.whole().unwrap_or_default(),
            )
        })
    }

    fn known<R>(
        &self,
        hash: u64,
        rel: &str,
        read: impl FnOnce(Entry<'_>) -> Option<R>,
    ) -> Option<R> {
        if let Some(entry) = self.recent.get(hash, rel) {
            return read(entry);
        }
        if self.whole.get().is_none()
            && let Some(disk) = &self.disk
            && self.peeks.fetch_add(1, Ordering::Relaxed) < MAX_PEEKS
        {
            match disk.peek(hash, rel) {
                Peek::Found(found) => return disk.entry(&found).and_then(read),
                Peek::Absent => return None,
                Peek::Unclear => {}
            }
        }
        self.whole().get(hash, rel).and_then(read)
    }

    fn stored_len(&self) -> usize {
        self.disk
            .as_ref()
            .map_or_else(|| self.whole().len(), OnDisk::len)
    }

    fn len(&self) -> usize {
        let whole = self.whole();
        let added = self
            .recent
            .iter()
            .filter(|(hash, rel, _)| whole.get(*hash, rel).is_none())
            .count();
        whole.iter().count() + added
    }
}

type FreshShard = Mutex<HashMap<String, Fresh>>;

#[derive(Debug)]
pub(crate) struct ResultCache {
    dir: Option<PathBuf>,
    root: PathBuf,
    namespace: u128,
    stored: OnceLock<Stored>,
    fresh: Box<[FreshShard]>,
    any_fresh: AtomicBool,
    dirty: AtomicBool,
}

pub(crate) enum Lookup<T> {
    Hit(T),
    Miss(Option<Pending>),
}

pub(crate) struct Pending {
    hash: u64,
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

fn shard_of(hash: u64) -> usize {
    usize::from(hash.to_le_bytes()[0]) % FRESH_SHARDS
}

impl ResultCache {
    fn new(dir: Option<PathBuf>, root: PathBuf, namespace: u128) -> Self {
        Self {
            dir,
            root,
            namespace,
            stored: OnceLock::new(),
            fresh: (0..FRESH_SHARDS).map(|_| Mutex::default()).collect(),
            any_fresh: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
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

    fn stored(&self) -> &Stored {
        self.stored
            .get_or_init(|| self.dir.as_deref().map_or_default(Stored::open))
    }

    pub(crate) fn preload(&self) {
        _ = self.stored().whole();
    }

    fn fresh_shard(&self, hash: u64) -> Option<MutexGuard<'_, HashMap<String, Fresh>>> {
        self.fresh
            .get(shard_of(hash))
            .map(|shard| shard.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn remember(&self, hash: u64, rel: String, entry: Fresh) {
        if let Some(mut shard) = self.fresh_shard(hash) {
            drop(shard.insert(rel, entry));
            self.any_fresh.store(true, Ordering::Release);
            self.dirty.store(true, Ordering::Release);
        }
    }

    fn known<R>(
        &self,
        hash: u64,
        rel: &str,
        read: impl FnOnce(Entry<'_>) -> Option<R>,
    ) -> Option<R> {
        if self.any_fresh.load(Ordering::Acquire) {
            let shard = self.fresh_shard(hash)?;
            if let Some(entry) = shard.get(rel) {
                return read(entry.entry());
            }
        }
        self.stored().known(hash, rel, read)
    }

    fn hit<T>(
        &self,
        hash: u64,
        rel: &str,
        stamp: Stamp,
        read: impl FnOnce(&Entry<'_>) -> Option<(T, u128)>,
    ) -> Option<(T, u128)> {
        let now = now_secs();
        let (found, moved) = self.known(hash, rel, |entry| {
            if entry.namespace != self.namespace {
                return None;
            }
            let (value, content) = read(&entry)?;
            let moved = (entry.stamp != stamp
                || entry.content != content
                || now.saturating_sub(entry.used) >= USE_GRANULARITY_SECS)
                .then(|| Fresh {
                    stamp,
                    content,
                    namespace: entry.namespace,
                    used: now,
                    payload: entry.payload.into(),
                });
            Some(((value, content), moved))
        })?;
        if let Some(entry) = moved {
            self.remember(hash, rel.to_owned(), entry);
        }
        Some(found)
    }

    pub(crate) fn lookup<T, V>(&self, path: &Path, rel: &str, valid: V) -> Lookup<T>
    where
        T: DeserializeOwned,
        V: Fn(&T) -> bool,
    {
        std::fs::metadata(path).map_or(Lookup::Miss(None), |meta| {
            self.lookup_known(path, rel, &FileState::of(path, &meta), valid)
        })
    }

    fn lookup_known<T, V>(&self, path: &Path, rel: &str, state: &FileState, valid: V) -> Lookup<T>
    where
        T: DeserializeOwned,
        V: Fn(&T) -> bool,
    {
        match self.find((path, state), rel, valid, None) {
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
        std::fs::metadata(path).map_or(Lookup::Miss(None), |meta| {
            self.find(
                (path, &FileState::of(path, &meta)),
                rel,
                |_| true,
                Some(covers),
            )
        })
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
        let hash = table::hash(rel);
        let content = content(text.as_bytes());
        let found = self.known(hash, rel, |entry| {
            if entry.namespace != self.namespace {
                return None;
            }
            decoded(&entry).filter(|value| entry.content == content || covers(value, content))
        });
        if let Some(value) = found {
            return Lookup::Hit((value, content));
        }
        Lookup::Miss(Some(Pending {
            hash,
            rel: rel.to_owned(),
            stamp: Stamp::UNKNOWN,
            content,
            bytes: Vec::new(),
        }))
    }

    fn find<T, V>(
        &self,
        (path, state): (&Path, &FileState),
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
        let hash = table::hash(rel);
        let stamp = state.stamp;
        if stamp.known()
            && let Some(found) = self.hit(hash, rel, stamp, |entry| {
                (entry.stamp == stamp)
                    .then(|| decoded(entry).filter(&valid))
                    .flatten()
                    .map(|value| (value, entry.content))
            })
        {
            return Lookup::Hit(found);
        }
        let Ok((stamp, bytes)) = read(path) else {
            return Lookup::Miss(None);
        };
        let content = content(&bytes);
        let found = self.hit(hash, rel, stamp, |entry| {
            if entry.content != content && covers.is_none() {
                return None;
            }
            decoded(entry)
                .filter(&valid)
                .filter(|value| {
                    entry.content == content || covers.is_some_and(|covers| covers(value, content))
                })
                .map(|value| (value, content))
        });
        if let Some(found) = found {
            return Lookup::Hit(found);
        }
        Lookup::Miss(Some(Pending {
            hash,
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
        self.remember(
            pending.hash,
            pending.rel,
            Fresh {
                stamp: pending.stamp,
                content: pending.content,
                namespace: self.namespace,
                payload: payload.into(),
                used: now_secs(),
            },
        );
    }

    pub(crate) fn get_or_compute<T, F>(&self, path: &Path, rel: &str, compute: F) -> Option<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce(Option<Vec<u8>>) -> Option<Computed<T>>,
    {
        self.settle(path, self.lookup(path, rel, |_| true), compute)
    }

    pub(crate) fn get_or_compute_known<T, F>(
        &self,
        path: &Path,
        rel: &str,
        state: &FileState,
        compute: F,
    ) -> Option<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce(Option<Vec<u8>>) -> Option<Computed<T>>,
    {
        self.settle(path, self.lookup_known(path, rel, state, |_| true), compute)
    }

    fn settle<T, F>(&self, path: &Path, found: Lookup<T>, compute: F) -> Option<T>
    where
        T: Serialize,
        F: FnOnce(Option<Vec<u8>>) -> Option<Computed<T>>,
    {
        match found {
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

    pub(crate) fn save(&self) -> Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let wrote = self.dirty.swap(false, Ordering::AcqRel);
        if wrote && let Err(error) = self.write(dir) {
            self.dirty.store(true, Ordering::Release);
            return Err(error);
        }
        if let Some(repo) = dir.parent() {
            stamp_use(repo);
            if wrote && let Some(base) = repo.parent() {
                enforce_cap(base, repo);
            }
        }
        Ok(())
    }

    fn write(&self, dir: &Path) -> Result<()> {
        self.prepare(dir)?;
        let shards: Vec<MutexGuard<'_, HashMap<String, Fresh>>> = self
            .fresh
            .iter()
            .map(|shard| shard.lock().unwrap_or_else(PoisonError::into_inner))
            .collect();
        let opened = self.stored();
        let reopened = (seen(dir) != opened.seen).then(|| Stored::open(dir));
        let stored = reopened.as_ref().unwrap_or(opened);
        let recent = &stored.recent;
        let mut fresh: Vec<(u64, &str, Entry<'_>)> = shards
            .iter()
            .flat_map(|shard| shard.iter())
            .map(|(rel, entry)| (table::hash(rel), rel.as_str(), entry.entry()))
            .collect();
        let oldest = now_secs().saturating_sub(MAX_UNUSED_SECS);
        if (recent.len() + fresh.len()).saturating_mul(RECENT_SHARE) < stored.stored_len() {
            let merged = recent.merged(&mut fresh, oldest);
            return write_atomic(dir, &dir.join(RECENT_FILE), &merged).map(drop);
        }
        fresh.extend(recent.iter().filter(|(hash, rel, _)| {
            shards
                .get(shard_of(*hash))
                .is_none_or(|shard| !shard.contains_key(*rel))
        }));
        let merged = stored.whole().merged(&mut fresh, oldest);
        if write_atomic(dir, &dir.join(STORE_FILE), &merged)? {
            remove_other_stores(dir);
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
        let marker = repo.join(ROOT_FILE);
        if let Some(root) = self.root.to_str()
            && !marker.exists()
        {
            _ = write_atomic(repo, &marker, root.as_bytes())?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn keys(&self) -> Vec<String> {
        let stored = self.stored();
        let mut keys: Vec<String> = stored
            .whole()
            .iter()
            .chain(stored.recent.iter())
            .map(|(_, rel, _)| rel.to_owned())
            .chain(
                self.fresh
                    .iter()
                    .flat_map(|shard| shard.lock().unwrap().keys().cloned().collect::<Vec<_>>()),
            )
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    #[cfg(test)]
    fn fresh(&self, rel: &str) -> Option<Fresh> {
        let hash = table::hash(rel);
        self.fresh_shard(hash)?.get(rel).cloned()
    }
}

fn remove_other_stores(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let left_over =
            path.extension().is_some_and(|ext| ext == "bin") || older_than(&path, KEEP_UNFINISHED);
        if left_over && !path.ends_with(STORE_FILE) {
            drop(std::fs::remove_file(path));
        }
    }
}

fn write_atomic(dir: &Path, file: &Path, bytes: &[u8]) -> Result<bool> {
    let mut temp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("cannot create a temporary file in {}", dir.display()))?;
    temp.write_all(bytes)?;
    for _ in 1..PERSIST_ATTEMPTS {
        match temp.persist(file) {
            Ok(persisted) => {
                drop(persisted);
                return Ok(true);
            }
            Err(error) if lost_race(&error.error, file) => {
                temp = error.file;
                std::thread::sleep(PERSIST_PAUSE);
            }
            Err(error) => return Err(error.into()),
        }
    }
    match temp.persist(file) {
        Ok(persisted) => {
            drop(persisted);
            Ok(true)
        }
        Err(error) if lost_race(&error.error, file) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn lost_race(error: &std::io::Error, file: &Path) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied && !file.is_dir()
}

impl Drop for ResultCache {
    fn drop(&mut self) {
        drop(self.save());
    }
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
    stats.every_repo_bytes = every.iter().map(|repo| stored_bytes(repo)).sum();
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
            let stored = Stored::open(&path);
            let slot = tools.entry(tool.to_owned()).or_default();
            let bytes = store_size(&path);
            let count = stored.len();
            stats.entries += count;
            stats.bytes += bytes;
            slot.0 += count;
            slot.1 += bytes;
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
