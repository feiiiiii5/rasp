use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{Computed, ResultCache};

fn compute(cache: &ResultCache, path: &Path, calls: &mut usize) -> Option<String> {
    cache.get_or_compute(path, "a.txt", |bytes| {
        *calls += 1;
        let text = String::from_utf8(bytes?).ok()?;
        Some(Computed::keep(text.to_uppercase()))
    })
}

fn age(path: &Path) {
    let old = SystemTime::now() - Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

#[test]
fn hits_until_content_or_namespace_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    let store = dir.path().join("store");
    std::fs::write(&file, "one").unwrap();
    age(&file);
    let mut calls = 0;
    {
        let cache = ResultCache::at(store.clone(), 1);
        assert_eq!(
            compute(&cache, &file, &mut calls).as_deref(),
            Some("ONE"),
            "computed"
        );
        assert_eq!(
            compute(&cache, &file, &mut calls).as_deref(),
            Some("ONE"),
            "hit"
        );
        assert_eq!(calls, 1, "second call is a hit");
        cache.save().unwrap();
    }
    let cache = ResultCache::at(store.clone(), 1);
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ONE"),
        "persisted"
    );
    assert_eq!(calls, 1, "loaded from disk");
    let other = ResultCache::at(store, 2);
    assert_eq!(
        compute(&other, &file, &mut calls).as_deref(),
        Some("ONE"),
        "recomputed"
    );
    assert_eq!(calls, 2, "namespace change misses");
    std::fs::write(&file, "two").unwrap();
    age(&file);
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("TWO"),
        "new content"
    );
    assert_eq!(calls, 3, "content change misses");
}

#[test]
fn same_stamp_with_new_content_is_caught_by_the_hash() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    let cache = ResultCache::at(dir.path().join("store"), 1);
    let mut calls = 0;
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABC"),
        "first"
    );
    std::fs::write(&file, "xyz").unwrap();
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("XYZ"),
        "racy edit"
    );
    assert_eq!(calls, 2, "recently modified files are always hashed");
}

#[test]
fn skipped_results_are_not_stored() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    let cache = ResultCache::at(dir.path().join("store"), 1);
    let mut calls = 0;
    for _ in 0..2 {
        let value: Option<u8> = cache.get_or_compute(&file, "a.txt", |_| {
            calls += 1;
            Some(Computed::skip(1))
        });
        assert_eq!(value, Some(1), "value returned");
    }
    assert_eq!(calls, 2, "never cached");
}

#[test]
fn corrupt_store_starts_empty() {
    assert!(super::decode(b"RASPRC04\xff\xff").is_none(), "truncated");
    assert!(super::decode(b"nope").is_none(), "bad magic");
    let encoded = super::encode(&std::collections::HashMap::new());
    assert_eq!(
        super::decode(&encoded).map(|m| m.len()),
        Some(0),
        "empty roundtrip"
    );
}

#[cfg(unix)]
fn set_mtime(path: &Path, time: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[cfg(unix)]
#[test]
fn same_size_edit_with_restored_mtime_is_seen() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    let then = SystemTime::now() - Duration::from_secs(600);
    std::fs::write(&file, "abc ").unwrap();
    set_mtime(&file, then);
    std::thread::sleep(Duration::from_millis(2100));
    let cache = ResultCache::at(dir.path().join("store"), 1);
    let mut calls = 0;
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABC "),
        "first"
    );
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABC "),
        "hit"
    );
    assert_eq!(calls, 1, "settled stamp is a hit");
    std::fs::write(&file, "abcd").unwrap();
    set_mtime(&file, then);
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABCD"),
        "edit behind an identical size and mtime"
    );
    assert_eq!(calls, 2, "the change time exposes the edit");
}

#[test]
fn a_scoped_run_keeps_results_it_did_not_use() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files: Vec<_> = (0..3)
        .map(|n| {
            let file = dir.path().join(format!("{n}.txt"));
            std::fs::write(&file, format!("file {n}")).unwrap();
            file
        })
        .collect();
    {
        let cache = ResultCache::at(store.clone(), 1);
        for (n, file) in files.iter().enumerate() {
            let value: Option<usize> =
                cache.get_or_compute(file, &format!("{n}.txt"), |_| Some(Computed::keep(n)));
            assert_eq!(value, Some(n), "stored");
        }
    }
    {
        let cache = ResultCache::at(store.clone(), 1);
        std::fs::write(&files[0], "changed").unwrap();
        let value: Option<usize> =
            cache.get_or_compute(&files[0], "0.txt", |_| Some(Computed::keep(9)));
        assert_eq!(value, Some(9), "recomputed");
    }
    let cache = ResultCache::at(store, 1);
    assert_eq!(cache.keys().len(), 3, "unused results survive the save");
}

#[test]
fn results_unused_for_a_month_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    {
        let cache = ResultCache::at(store.clone(), 1);
        let mut calls = 0;
        assert_eq!(
            compute(&cache, &file, &mut calls).as_deref(),
            Some("ABC"),
            "stored"
        );
        let mut old = cache.entry("a.txt").unwrap();
        old.used = super::now_secs() - super::MAX_UNUSED.as_secs() - 1;
        cache.put("old.txt", old.clone());
        cache.put("b.txt", old);
    }
    let cache = ResultCache::at(store, 1);
    let kept = cache.keys();
    assert_eq!(kept, ["a.txt"], "only the recently used result is kept");
}

#[test]
fn a_failed_save_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    let store = dir.path().join("store");
    let blocked = super::shard_file(&store, super::shard_of("a.txt"));
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(blocked.join("keep"), "").unwrap();
    let cache = ResultCache::at(store.clone(), 1);
    let mut calls = 0;
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABC"),
        "computed"
    );
    assert!(cache.save().is_err(), "a directory is in the way");
    let names: Vec<String> = std::fs::read_dir(&store)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [blocked.file_name().unwrap().to_string_lossy().into_owned()],
        "no temporary file left behind"
    );
}

fn store_files(dir: &Path, count: usize) -> Vec<(String, std::path::PathBuf)> {
    (0..count)
        .map(|n| {
            let rel = format!("f{n}.txt");
            let path = dir.join(&rel);
            std::fs::write(&path, format!("file {n}")).unwrap();
            age(&path);
            (rel, path)
        })
        .collect()
}

fn shard_mtimes(store: &Path) -> std::collections::BTreeMap<String, SystemTime> {
    std::fs::read_dir(store)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.metadata().unwrap().modified().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_single_file_run_reads_and_writes_only_its_shard() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 200);
    {
        let cache = ResultCache::at(store.clone(), 1);
        for (rel, path) in &files {
            let _: Option<usize> = cache.get_or_compute(path, rel, |_| Some(Computed::keep(1)));
        }
    }
    let before = shard_mtimes(&store);
    assert!(before.len() > 100, "{} shards", before.len());
    std::thread::sleep(Duration::from_millis(20));
    let (rel, path) = files.first().unwrap();
    std::fs::write(path, "edited").unwrap();
    {
        let cache = ResultCache::at(store.clone(), 1);
        let value: Option<usize> = cache.get_or_compute(path, rel, |_| Some(Computed::keep(2)));
        assert_eq!(value, Some(2), "recomputed");
        assert_eq!(cache.loaded(), 1, "only the file's shard was read");
        let (other_rel, other_path) = files
            .iter()
            .find(|(other, _)| super::shard_of(other) != super::shard_of(rel))
            .unwrap();
        let hit: Option<usize> =
            cache.get_or_compute(other_path, other_rel, |_| Some(Computed::keep(3)));
        assert_eq!(hit, Some(1), "unchanged file is a hit");
        assert_eq!(cache.loaded(), 2, "its shard was read too");
    }
    let after = shard_mtimes(&store);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(name, time)| before.get(*name) != Some(*time))
        .map(|(name, _)| name)
        .collect();
    let own = super::shard_file(&store, super::shard_of(rel));
    assert_eq!(
        changed,
        [&own.file_name().unwrap().to_string_lossy().into_owned()],
        "only the file's shard was written"
    );
}

#[test]
fn concurrent_writers_leave_every_shard_readable() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 300);
    std::thread::scope(|scope| {
        for writer in 0..4_usize {
            let files = &files;
            let store = &store;
            drop(scope.spawn(move || {
                for round in 0..10_usize {
                    let cache = ResultCache::at(store.clone(), 1 + ((writer + round) % 2) as u128);
                    for (rel, path) in files.iter().skip(writer).step_by(2) {
                        let _: Option<usize> =
                            cache.get_or_compute(path, rel, |_| Some(Computed::keep(writer)));
                    }
                    cache.save().unwrap();
                }
            }));
        }
    });
    for entry in std::fs::read_dir(&store).unwrap() {
        let path = entry.unwrap().path();
        assert_eq!(
            path.extension().and_then(|e| e.to_str()),
            Some("bin"),
            "no temporary file left: {}",
            path.display()
        );
        assert!(
            super::decode(&std::fs::read(&path).unwrap()).is_some(),
            "{} decodes",
            path.display()
        );
    }
    let cache = ResultCache::at(store, 1);
    assert!(
        cache
            .keys()
            .iter()
            .all(|rel| files.iter().any(|(known, _)| known == rel)),
        "only real entries"
    );
}

#[test]
fn the_old_single_file_store_is_removed_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("check.bin"), "old").unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    let mut cache = ResultCache::at(repo.join("check"), 1);
    cache.root = dir.path().to_path_buf();
    let mut calls = 0;
    assert_eq!(compute(&cache, &file, &mut calls).as_deref(), Some("ABC"));
    cache.save().unwrap();
    assert!(!repo.join("check.bin").exists(), "old store removed");
    assert!(repo.join("check").is_dir(), "shards written");
}

fn project_cache(base: &Path, name: &str, bytes: usize, used_secs_ago: u64) -> std::path::PathBuf {
    let repo = base.join(name);
    std::fs::create_dir_all(repo.join("check")).unwrap();
    std::fs::write(repo.join("check").join("00.bin"), vec![0; bytes]).unwrap();
    let used = repo.join(super::USED_FILE);
    std::fs::write(&used, b"").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&used)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(used_secs_ago))
        .unwrap();
    repo
}

#[test]
fn the_cap_removes_projects_used_least_recently_first() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let old = project_cache(base, "old", 100, 300);
    let middle = project_cache(base, "middle", 100, 200);
    let new = project_cache(base, "new", 100, 100);
    assert_eq!(
        super::trim(base, &new, 400),
        300,
        "under the cap nothing goes"
    );
    assert!(old.exists() && middle.exists() && new.exists());
    assert_eq!(
        super::trim(base, &new, 250),
        200,
        "down to nine tenths of the cap"
    );
    assert!(!old.exists(), "least recently used goes first");
    assert!(middle.exists() && new.exists());
}

#[test]
fn the_cap_never_removes_the_project_being_saved() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let current = project_cache(base, "current", 100, 300);
    let other = project_cache(base, "other", 100, 100);
    assert_eq!(super::trim(base, &current, 150), 100);
    assert!(current.exists(), "kept though it is the oldest");
    assert!(!other.exists());
}

#[test]
fn a_save_that_writes_checks_the_cap_at_most_once_an_hour() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("results");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "one").unwrap();
    age(&file);
    let cache = ResultCache::at(base.join("repo").join("check"), 1);
    let mut calls = 0;
    drop(compute(&cache, &file, &mut calls));
    cache.save().unwrap();
    let checked = base.join(super::CAP_FILE);
    assert!(checked.exists(), "the first save checks");
    assert!(
        base.join("repo").join(super::USED_FILE).exists(),
        "use is stamped"
    );
    let stamp = std::fs::metadata(&checked).unwrap().modified().unwrap();
    super::enforce_cap(&base, &base.join("repo"));
    assert_eq!(
        std::fs::metadata(&checked).unwrap().modified().unwrap(),
        stamp,
        "not again within the hour"
    );
}
