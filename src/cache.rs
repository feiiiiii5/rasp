use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

#[derive(Debug, Default)]
struct State {
    namespace: u128,
    entries: HashMap<String, Entry>,
}

#[derive(Debug)]
pub(crate) struct ResultCache {
    file: Option<PathBuf>,
    root: PathBuf,
    state: Mutex<State>,
    dirty: AtomicBool,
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

impl ResultCache {
    pub(crate) fn off() -> Self {
        Self {
            file: None,
            root: PathBuf::new(),
            state: Mutex::default(),
            dirty: AtomicBool::new(false),
        }
    }

    pub(crate) fn open(root: &Path, tool: &str, namespace: u128) -> Self {
        if disabled() {
            return Self::off();
        }
        let Some(file) = repo_dir(root).map(|dir| dir.join(format!("{tool}.bin"))) else {
            return Self::off();
        };
        let entries = std::fs::read(&file)
            .ok()
            .and_then(|bytes| decode(&bytes))
            .unwrap_or_default();
        Self {
            file: Some(file),
            root: root.to_path_buf(),
            state: Mutex::new(State { namespace, entries }),
            dirty: AtomicBool::new(false),
        }
    }

    #[cfg(test)]
    fn at(file: PathBuf, namespace: u128) -> Self {
        let entries = std::fs::read(&file)
            .ok()
            .and_then(|bytes| decode(&bytes))
            .unwrap_or_default();
        Self {
            file: Some(file),
            root: PathBuf::new(),
            state: Mutex::new(State { namespace, entries }),
            dirty: AtomicBool::new(false),
        }
    }

    pub(crate) const fn enabled(&self) -> bool {
        self.file.is_some()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn get_or_compute<T, F>(&self, path: &Path, rel: &str, compute: F) -> Option<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce(Option<Vec<u8>>) -> Option<Computed<T>>,
    {
        if !self.enabled() {
            return compute(std::fs::read(path).ok()).map(|computed| computed.value);
        }
        let (namespace, known) = {
            let state = self.lock();
            (state.namespace, state.entries.get(rel).cloned())
        };
        let Ok(meta) = std::fs::metadata(path) else {
            return compute(None).map(|computed| computed.value);
        };
        let stamp = Stamp::of(path, &meta);
        if let Some(entry) = &known
            && entry.namespace == namespace
            && stamp.known()
            && entry.stamp == stamp
            && let Some(value) = self.hit(rel, entry, stamp)
        {
            return Some(value);
        }
        let Ok(bytes) = std::fs::read(path) else {
            return compute(None).map(|computed| computed.value);
        };
        let content = XxHash3_128::oneshot(&bytes);
        if let Some(entry) = &known
            && entry.namespace == namespace
            && entry.content == content
            && let Some(value) = self.hit(rel, entry, stamp)
        {
            return Some(value);
        }
        let computed = compute(Some(bytes))?;
        if computed.cacheable
            && let Ok(payload) = serde_json::to_vec(&computed.value)
        {
            drop(self.lock().entries.insert(
                rel.to_owned(),
                Entry {
                    stamp,
                    content,
                    namespace,
                    payload: payload.into(),
                    used: now_secs(),
                },
            ));
            self.dirty.store(true, Ordering::Relaxed);
        }
        Some(computed.value)
    }

    fn hit<T: DeserializeOwned>(&self, rel: &str, entry: &Entry, stamp: Stamp) -> Option<T> {
        let value = serde_json::from_slice(&entry.payload).ok()?;
        if let Some(stored) = self.lock().entries.get_mut(rel) {
            let now = now_secs();
            if stored.stamp != stamp || now.saturating_sub(stored.used) >= USE_GRANULARITY.as_secs()
            {
                stored.stamp = stamp;
                stored.used = now;
                self.dirty.store(true, Ordering::Relaxed);
            }
        }
        Some(value)
    }

    pub(crate) fn save(&self) -> Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if !self.dirty.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let bytes = {
            let mut state = self.lock();
            let oldest = now_secs().saturating_sub(MAX_UNUSED.as_secs());
            state.entries.retain(|_, entry| entry.used >= oldest);
            let bytes = encode(&state.entries);
            drop(state);
            bytes
        };
        let dir = file.parent().context("cache file has no parent")?;
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        if !self.root.as_os_str().is_empty() {
            if dir_inside(&self.root).is_some()
                && let Some(configured) = configured_dir(&self.root)
            {
                let ignore = configured.join(".gitignore");
                if !ignore.exists() {
                    std::fs::write(&ignore, "*\n")
                        .with_context(|| format!("cannot write {}", ignore.display()))?;
                }
            }
            let marker = dir.join(ROOT_FILE);
            if let Some(root) = self.root.to_str()
                && !marker.exists()
            {
                write_atomic(dir, &marker, root.as_bytes())?;
            }
        }
        write_atomic(dir, file, &bytes)
    }
}

fn write_atomic(dir: &Path, file: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("cannot create a temporary file in {}", dir.display()))?;
    temp.write_all(bytes)?;
    drop(temp.persist(file)?);
    Ok(())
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

pub(crate) fn stats(root: &Path, all: bool) -> Stats {
    let mut stats = Stats::default();
    let Some(base) = base_dir(root) else {
        return stats;
    };
    let every = repo_dirs(&base);
    stats.stale = every.iter().filter(|repo| is_stale(repo)).count();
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
                .and_then(|n| n.strip_suffix(".bin"))
                .filter(|n| !n.starts_with('.'))
            else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let count = decode(&bytes).map_or(0, |entries| entries.len());
            stats.entries += count;
            stats.bytes += bytes.len() as u64;
            let slot = tools.entry(tool.to_owned()).or_default();
            slot.0 += count;
            slot.1 += bytes.len() as u64;
        }
    }
    stats.tools = tools.into_iter().map(|(k, (n, b))| (k, n, b)).collect();
    stats.tools.sort();
    stats
}

pub(crate) struct Cleaned {
    pub(crate) removed: Option<PathBuf>,
    pub(crate) stale: usize,
}

pub(crate) fn clean(root: &Path, all: bool) -> Result<Cleaned> {
    let mut cleaned = Cleaned {
        removed: None,
        stale: 0,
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
                cleaned.stale += 1;
            }
        }
    }
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("cannot remove {}", target.display()))?;
        cleaned.removed = Some(target);
    }
    drop(std::fs::remove_dir(&base));
    if let Some(configured) = configured_dir(root) {
        drop(std::fs::remove_dir(configured));
    }
    Ok(cleaned)
}

#[cfg(test)]
mod tests;
