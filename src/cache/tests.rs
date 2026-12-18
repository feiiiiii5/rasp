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
    let store = dir.path().join("store.bin");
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
    let cache = ResultCache::at(dir.path().join("store.bin"), 1);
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
    let cache = ResultCache::at(dir.path().join("store.bin"), 1);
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
    let cache = ResultCache::at(dir.path().join("store.bin"), 1);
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
    let store = dir.path().join("store.bin");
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
    assert_eq!(
        cache.lock().entries.len(),
        3,
        "unused results survive the save"
    );
}

#[test]
fn results_unused_for_a_month_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store.bin");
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
        let fresh = cache.lock().entries.get("a.txt").cloned().unwrap();
        let mut old = fresh;
        old.used = super::now_secs() - super::MAX_UNUSED.as_secs() - 1;
        drop(cache.lock().entries.insert("old.txt".to_owned(), old));
    }
    let cache = ResultCache::at(store, 1);
    let kept: Vec<String> = cache.lock().entries.keys().cloned().collect();
    assert_eq!(kept, ["a.txt"], "only the recently used result is kept");
}

#[test]
fn a_failed_save_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "abc").unwrap();
    let store = dir.path().join("store.bin");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::write(store.join("keep"), "").unwrap();
    let cache = ResultCache::at(store, 1);
    let mut calls = 0;
    assert_eq!(
        compute(&cache, &file, &mut calls).as_deref(),
        Some("ABC"),
        "computed"
    );
    assert!(cache.save().is_err(), "a directory is in the way");
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["a.txt", "store.bin"],
        "no temporary file left behind"
    );
}
