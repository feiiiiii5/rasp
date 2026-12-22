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
fn only_the_damaged_part_of_a_store_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 20);
    fill(&store, &files, 1);
    let whole = store.join(super::STORE_FILE);
    let mut bytes = std::fs::read(&whole).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&whole, &bytes).unwrap();
    assert_eq!(ResultCache::at(store.clone(), 1).keys().len(), 19);
    fill(&store, &files, 1);
    assert_eq!(ResultCache::at(store.clone(), 1).keys().len(), 20);
    bytes[8] ^= 1;
    std::fs::write(&whole, bytes).unwrap();
    std::fs::remove_file(store.join(super::RECENT_FILE)).unwrap_or_default();
    assert_eq!(ResultCache::at(store.clone(), 1).keys(), [""; 0]);
    fill(&store, &files, 1);
    assert_eq!(ResultCache::at(store, 1).keys().len(), 20);
}

fn fill(store: &Path, files: &[(String, std::path::PathBuf)], value: usize) {
    let cache = ResultCache::at(store.to_path_buf(), 1);
    for (rel, path) in files {
        let _: Option<usize> = cache.get_or_compute(path, rel, |_| Some(Computed::keep(value)));
    }
    cache.save().unwrap();
}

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
        let mut old = cache.fresh("a.txt").unwrap();
        old.used = super::now_secs() - super::MAX_UNUSED_SECS - 1;
        for rel in ["old.txt", "b.txt"] {
            cache.remember(super::table::hash(rel), rel.to_owned(), old.clone());
        }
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
    let blocked = store.join(super::STORE_FILE);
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

fn bytes_of(file: std::path::PathBuf) -> Option<Vec<u8>> {
    std::fs::read(file).ok()
}

#[test]
fn a_run_over_few_files_leaves_the_big_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 200);
    fill(&store, &files, 1);
    let whole = store.join(super::STORE_FILE);
    let recent = store.join(super::RECENT_FILE);
    let before = bytes_of(whole.clone());
    assert!(!recent.exists());
    for (rel, path) in files.iter().take(12) {
        std::fs::write(path, format!("edited {rel}")).unwrap();
        fill(&store, &[(rel.clone(), path.clone())], 2);
    }
    assert_eq!(
        bytes_of(whole.clone()),
        before,
        "small saves go to {}",
        recent.display()
    );
    let cache = ResultCache::at(store.clone(), 1);
    assert_eq!(cache.keys().len(), 200);
    assert_eq!(cache.stored().len(), 200, "counted once");
    for (index, (rel, path)) in files.iter().enumerate() {
        let value: Option<usize> = cache.get_or_compute(path, rel, |_| Some(Computed::keep(3)));
        assert_eq!(value, Some(if index < 12 { 2 } else { 1 }), "{rel}");
    }
    drop(cache);
    for (rel, path) in files.iter().skip(12).take(4) {
        std::fs::write(path, format!("edited {rel}")).unwrap();
        fill(&store, &[(rel.clone(), path.clone())], 2);
    }
    assert_ne!(bytes_of(whole), before, "the thirteenth is folded in");
    assert_eq!(ResultCache::at(store, 1).keys().len(), 200);
}

#[test]
fn a_save_keeps_what_another_run_saved_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 200);
    fill(&store, &files, 1);
    let (first, second) = (&files[0], &files[1]);
    std::fs::write(&first.1, "first").unwrap();
    std::fs::write(&second.1, "second").unwrap();
    let slow = ResultCache::at(store.clone(), 1);
    let _: Option<usize> = slow.get_or_compute(&first.1, &first.0, |_| Some(Computed::keep(7)));
    fill(&store, std::slice::from_ref(second), 8);
    slow.save().unwrap();
    let cache = ResultCache::at(store, 1);
    for (file, wanted) in [(first, 7), (second, 8)] {
        let value: Option<usize> =
            cache.get_or_compute(&file.1, &file.0, |_| Some(Computed::keep(0)));
        assert_eq!(value, Some(wanted), "{}", file.0);
    }
}

#[test]
fn a_slow_run_on_one_file_keeps_the_results_of_a_whole_run() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let files = store_files(dir.path(), 200);
    let slow = ResultCache::at(store.clone(), 1);
    let (rel, path) = &files[0];
    let _: Option<usize> = slow.get_or_compute(path, rel, |_| Some(Computed::keep(7)));
    fill(&store, &files[1..], 1);
    slow.save().unwrap();
    assert_eq!(ResultCache::at(store, 1).keys().len(), 200);
}

#[test]
fn concurrent_writers_leave_a_readable_store() {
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
        assert!(
            path.ends_with(super::STORE_FILE) || path.ends_with(super::RECENT_FILE),
            "no temporary file left: {}",
            path.display()
        );
        assert!(
            super::Table::parse(std::fs::read(&path).unwrap()).is_some(),
            "{} is whole",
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
fn only_old_unfinished_files_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("check");
    std::fs::create_dir_all(&store).unwrap();
    for name in [".tmpold", ".tmpnew"] {
        std::fs::write(store.join(name), "x").unwrap();
    }
    set_mtime(
        &store.join(".tmpold"),
        SystemTime::now() - 2 * super::KEEP_UNFINISHED,
    );
    fill(&store, &store_files(dir.path(), 1), 1);
    assert!(store.join(".tmpnew").exists());
    assert!(!store.join(".tmpold").exists());
}

#[test]
fn a_result_is_never_kept_for_another_file_that_was_at_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let here = dir.path().join("here");
    let path = here.join("a.txt");
    for (folder, text) in [("here", "one"), ("there", "two")] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        std::fs::write(dir.path().join(folder).join("a.txt"), text).unwrap();
    }
    std::thread::sleep(Duration::from_millis(2100));
    let swap = |from: &str, to: &str| {
        std::fs::rename(&here, dir.path().join(from)).unwrap();
        std::fs::rename(dir.path().join(to), &here).unwrap();
    };
    let upper = |bytes: Option<Vec<u8>>| {
        String::from_utf8(bytes?)
            .ok()
            .map(|text| Computed::keep(text.to_uppercase()))
    };
    let state = super::states(&[&path]).remove(0).unwrap();
    swap("away", "there");
    let cache = ResultCache::at(store, 1);
    let value = cache.get_or_compute_known(&path, "a.txt", &state, upper);
    assert_eq!(value.as_deref(), Some("TWO"));
    swap("there", "away");
    let value = cache.get_or_compute(&path, "a.txt", upper);
    assert_eq!(value.as_deref(), Some("ONE"));
}

#[test]
fn stores_in_an_older_format_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("check");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::write(store.join("0a.bin"), "RASPRC04").unwrap();
    fill(&store, &store_files(dir.path(), 1), 1);
    let names: Vec<_> = std::fs::read_dir(&store)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [super::STORE_FILE]);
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
