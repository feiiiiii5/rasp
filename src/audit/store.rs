use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::budget::TargetResult;
use super::discover::Folder;
use super::lighthouse::Measurement;
use super::problem::Audits;
use super::runtime::{Engine, Runtime};
use crate::output::hex;

const FORMAT: u32 = 3;
const RESUME_FOR: Duration = Duration::from_hours(6);
const FILE_CLOCK_LAG: Duration = Duration::from_millis(20);
const KEEP_FOR: Duration = Duration::from_hours(24 * 30);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) saved: u64,
    #[serde(skip)]
    pub(crate) touched: bool,
    pub(crate) files: Option<BTreeMap<String, Option<String>>>,
    pub(crate) elsewhere: Option<BTreeMap<String, String>>,
    pub(crate) result: TargetResult,
    pub(crate) samples: Vec<Measurement>,
    pub(crate) audits: Audits,
}

impl Record {
    pub(crate) fn without_files(self) -> Self {
        Self {
            files: None,
            elsewhere: None,
            ..self
        }
    }
}

type Print = Arc<OnceLock<Option<String>>>;

#[derive(Debug)]
pub(crate) struct Store {
    dir: PathBuf,
    settings: String,
    elsewhere: Mutex<HashMap<String, Print>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    hex(&hasher.finalize())
}

fn engine_print(engine: &Engine) -> String {
    match engine {
        Engine::Managed { .. } => super::worker::SCRIPT.to_owned(),
        Engine::Program(program) => std::fs::read(program)
            .map_or_else(|_| String::new(), |bytes| hex(&Sha256::digest(bytes))),
    }
}

fn chrome_print(chrome: &Path) -> String {
    let real = chrome
        .canonicalize()
        .unwrap_or_else(|_| chrome.to_path_buf());
    let beside = real.parent().map(|dir| dir.join("chrome"));
    [Some(real), beside]
        .into_iter()
        .flatten()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let changed = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some(format!(
                "{}:{}:{}",
                path.display(),
                meta.len(),
                changed.as_secs()
            ))
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub(crate) fn file_print(folder: &Folder, address: &str) -> Option<String> {
    let file = folder.file(address)?;
    Some(hex(&Sha256::digest(std::fs::read(file).ok()?)))
}

pub(crate) fn changed_since(folder: &Folder, address: &str, moment: SystemTime) -> bool {
    folder
        .file(address)
        .and_then(|file| std::fs::metadata(file).ok()?.modified().ok())
        .is_some_and(|changed| changed >= moment - FILE_CLOCK_LAG)
}

impl Store {
    pub(crate) fn open(root: &Path, runtime: &Runtime, runs: usize) -> Self {
        let dir = crate::cache::configured_dir(root)
            .unwrap_or_else(|| root.join(crate::pipeline::cache::DIR))
            .join("audit");
        Self {
            dir,
            settings: digest(&[
                &FORMAT.to_string(),
                env!("CARGO_PKG_VERSION"),
                &runtime.lighthouse_label,
                &engine_print(&runtime.engine),
                &chrome_print(&runtime.chrome),
                &runs.to_string(),
            ]),
            elsewhere: Mutex::default(),
        }
    }

    pub(crate) fn print_of(&self, url: &str) -> Option<String> {
        let print = Arc::clone(
            self.elsewhere
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(url.to_owned())
                .or_default(),
        );
        print.get_or_init(|| super::live::print(url)).clone()
    }

    pub(crate) fn key(&self, address: &str, form_factor: &str) -> String {
        digest(&[&self.settings, address, form_factor])
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.json"))
    }

    pub(crate) fn load(&self, key: &str, folder: Option<&Folder>) -> Option<Record> {
        let text = std::fs::read_to_string(self.path(key)).ok()?;
        let record: Record = serde_json::from_str(&text).ok()?;
        let age = Duration::from_secs(now().saturating_sub(record.saved));
        let usable = match (&record.files, folder) {
            (Some(files), Some(folder)) => {
                age < KEEP_FOR
                    && files
                        .iter()
                        .all(|(file, print)| file_print(folder, file) == *print)
                    && record
                        .elsewhere
                        .iter()
                        .flatten()
                        .all(|(url, print)| self.print_of(url).as_ref() == Some(print))
            }
            (None, None) => age < RESUME_FOR,
            _ => false,
        };
        usable.then_some(record)
    }

    pub(crate) fn save(&self, key: &str, mut record: Record) -> Result<()> {
        record.saved = now();
        std::fs::create_dir_all(&self.dir)
            .with_context(|| format!("cannot create {}", self.dir.display()))?;
        let ignore = self.dir.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(&ignore, "*\n")?;
        }
        let path = self.path(key);
        crate::write::replace(&path, serde_json::to_string(&record)?)
            .with_context(|| format!("cannot write {}", path.display()))
    }

    pub(crate) fn forget(&self, key: &str) {
        drop(std::fs::remove_file(self.path(key)));
    }

    pub(crate) fn tidy(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let old = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .is_ok_and(|changed| changed.elapsed().is_ok_and(|age| age > KEEP_FOR));
            if old && path.extension().is_some_and(|e| e == "json") {
                drop(std::fs::remove_file(path));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::{Duration, SystemTime};

    use super::{KEEP_FOR, Record, Store, changed_since, file_print, now};
    use crate::audit::discover::Folder;
    use crate::audit::runtime::{Engine, Runtime};

    fn runtime() -> Runtime {
        Runtime {
            chrome: "/no/chrome".into(),
            chrome_label: "Chrome".to_owned(),
            engine: Engine::Program("lighthouse".into()),
            lighthouse_label: "Lighthouse 1".to_owned(),
        }
    }

    #[test]
    fn a_result_lasts_until_a_file_or_a_setting_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let site = root.join("dist");
        std::fs::create_dir_all(&site).unwrap();
        let folder = Folder {
            dir: site.clone(),
            mount: "/docs".to_owned(),
        };
        std::fs::write(site.join("index.html"), "one").unwrap();
        let store = Store::open(&root, &runtime(), 3);
        let key = store.key("dist/", "mobile");
        assert!(store.load(&key, Some(&folder)).is_none(), "empty");
        let print = |path: &str| (path.to_owned(), file_print(&folder, path));
        let record = Record {
            files: Some(BTreeMap::from([
                print("/docs/"),
                print("/docs/favicon.ico"),
            ])),
            ..Record::default()
        };
        store.save(&key, record).unwrap();
        assert!(store.load(&key, Some(&folder)).is_some(), "unchanged");
        assert!(store.load(&key, None).is_none(), "another kind of site");
        std::fs::write(site.join("favicon.ico"), "new").unwrap();
        assert!(
            store.load(&key, Some(&folder)).is_none(),
            "a missing file came"
        );
        std::fs::remove_file(site.join("favicon.ico")).unwrap();
        assert!(store.load(&key, Some(&folder)).is_some(), "back again");
        std::fs::write(site.join("index.html"), "two").unwrap();
        assert!(
            store.load(&key, Some(&folder)).is_none(),
            "the page changed"
        );
        let more = Store::open(&root, &runtime(), 5);
        assert_ne!(more.key("dist/", "mobile"), key, "runs");
        assert_ne!(store.key("dist/", "desktop"), key, "form factor");
    }

    #[test]
    fn a_file_stamped_by_a_clock_that_lags_counts_as_changed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder {
            dir: dir.path().canonicalize().unwrap(),
            mount: String::new(),
        };
        let file = std::fs::File::create(dir.path().join("index.html")).unwrap();
        let start = SystemTime::now();
        let written = |before: u64| {
            file.set_modified(start - Duration::from_millis(before))
                .unwrap();
            changed_since(&folder, "/", start)
        };
        assert!(written(0), "at the start");
        assert!(written(4), "one tick of the file clock behind");
        assert!(!written(1000), "before the start");
    }

    #[test]
    fn using_a_result_does_not_make_it_younger() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("index.html"), "one").unwrap();
        let folder = Folder {
            dir: root.clone(),
            mount: String::new(),
        };
        let store = Store::open(&root, &runtime(), 1);
        let record = Record {
            files: Some(BTreeMap::from([("/".to_owned(), file_print(&folder, "/"))])),
            ..Record::default()
        };
        store.save("k", record.clone()).unwrap();
        assert!(store.load("k", Some(&folder)).is_some());
        let old = Record {
            saved: now() - KEEP_FOR.as_secs(),
            ..record
        };
        std::fs::write(store.path("k"), serde_json::to_string(&old).unwrap()).unwrap();
        assert!(store.load("k", Some(&folder)).is_none());
    }

    #[test]
    fn another_lighthouse_at_the_same_place_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("lighthouse");
        let mut runtime = runtime();
        runtime.engine = Engine::Program(program.clone());
        let key = |text: &str| {
            std::fs::write(&program, text).unwrap();
            Store::open(dir.path(), &runtime, 1).key("/", "mobile")
        };
        assert_ne!(key("one"), key("two"));
        assert_eq!(key("one"), key("one"));
    }

    #[test]
    fn live_results_only_serve_an_interrupted_run() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), &runtime(), 1);
        store.save("k", Record::default()).unwrap();
        assert!(store.load("k", None).is_some(), "continue");
        let path = store.path("k");
        let old = Record {
            saved: 1,
            ..Record::default()
        };
        std::fs::write(&path, serde_json::to_string(&old).unwrap()).unwrap();
        assert!(store.load("k", None).is_none(), "too old");
        store.forget("k");
        assert!(!path.exists(), "forgotten");
    }
}
