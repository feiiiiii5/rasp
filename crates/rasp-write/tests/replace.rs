use std::fs;
use std::path::Path;

use tempfile::TempDir;

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn file(name: &str) -> (TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(name);
    fs::write(&path, "a long original text").unwrap();
    (directory, path)
}

#[test]
fn the_old_file_stays_complete_until_the_new_one_takes_its_place() {
    let (directory, path) = file("a.txt");
    let before = fs::File::open(&path).unwrap();
    rasp_write::replace(&path, "new").unwrap();
    assert_eq!(
        std::io::read_to_string(before).unwrap(),
        "a long original text"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert_eq!(names(directory.path()), ["a.txt"]);
}

#[test]
fn a_missing_file_is_created() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.txt");
    rasp_write::replace(&path, "new").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

#[test]
fn a_file_with_hard_links_is_left_alone() {
    let (directory, path) = file("a.txt");
    let link = directory.path().join("b.txt");
    fs::hard_link(&path, &link).unwrap();
    let error = rasp_write::replace(&path, "new").unwrap_err();
    assert!(error.to_string().contains("hard link"), "{error}");
    for name in [&path, &link] {
        assert_eq!(fs::read_to_string(name).unwrap(), "a long original text");
    }
    assert_eq!(names(directory.path()), ["a.txt", "b.txt"]);
}

#[test]
fn a_read_only_file_is_refused_and_unchanged() {
    let (directory, path) = file("a.txt");
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let writable = fs::OpenOptions::new().write(true).open(&path).is_ok();
    assert_eq!(rasp_write::replace(&path, "new").is_ok(), writable);
    let expected = if writable {
        "new"
    } else {
        "a long original text"
    };
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(names(directory.path()), ["a.txt"]);
}

#[test]
fn a_symlink_stays_and_its_target_changes() {
    let (directory, path) = file("a.txt");
    let link = directory.path().join("link.txt");
    #[cfg(unix)]
    std::os::unix::fs::symlink("a.txt", &link).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_file("a.txt", &link).is_err() {
        return;
    }
    rasp_write::replace(&link, "new").unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    use super::{file, fs, names};

    #[test]
    fn the_mode_is_kept() {
        for mode in [0o600, 0o640, 0o755, 0o666] {
            let (_directory, path) = file("a.sh");
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            rasp_write::replace(&path, "new").unwrap();
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, mode);
        }
    }

    #[test]
    fn a_dangling_symlink_creates_its_target() {
        let (directory, _) = file("a.txt");
        let link = directory.path().join("link.txt");
        symlink("missing.txt", &link).unwrap();
        rasp_write::replace(&link, "new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            fs::read_to_string(directory.path().join("missing.txt")).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_directory_that_takes_no_new_files_leaves_the_file_alone() {
        let (directory, path) = file("a.txt");
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let probe = directory.path().join("probe");
        let takes_files = fs::write(&probe, "").is_ok();
        drop(fs::remove_file(&probe));
        let replaced = rasp_write::replace(&path, "new");
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(replaced.is_ok(), takes_files);
        let expected = if takes_files {
            "new"
        } else {
            "a long original text"
        };
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        assert_eq!(names(directory.path()), ["a.txt"]);
    }

    #[test]
    fn a_new_file_gets_the_mode_of_any_new_file() {
        let (directory, path) = file("a.txt");
        let created = directory.path().join("new.txt");
        rasp_write::replace(&created, "new").unwrap();
        assert_eq!(
            fs::metadata(&created).unwrap().mode(),
            fs::metadata(&path).unwrap().mode()
        );
        assert_eq!(names(directory.path()), ["a.txt", "new.txt"]);
    }

    #[test]
    fn extended_attributes_are_kept() {
        let (_directory, path) = file("a.txt");
        let set = |value: &str| {
            if cfg!(target_os = "macos") {
                run("xattr", &["-w", "user.note", value, path.to_str().unwrap()])
            } else {
                run(
                    "setfattr",
                    &["-n", "user.note", "-v", value, path.to_str().unwrap()],
                )
            }
        };
        let get = || {
            if cfg!(target_os = "macos") {
                run("xattr", &["-p", "user.note", path.to_str().unwrap()])
            } else {
                run(
                    "getfattr",
                    &["--only-values", "-n", "user.note", path.to_str().unwrap()],
                )
            }
        };
        if set("kept").is_none() {
            return;
        }
        rasp_write::replace(&path, "new").unwrap();
        assert_eq!(get().unwrap().trim(), "kept");
    }

    #[test]
    fn an_access_list_is_kept() {
        let (_directory, path) = file("a.txt");
        let shown = path.to_str().unwrap();
        let (set, get): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
            (&["chmod", "+a", "everyone allow read"], &["ls", "-le"])
        } else {
            (&["setfacl", "-m", "u:65534:rw"], &["getfacl", "-p"])
        };
        let run_on = |command: &[&str]| {
            let mut args = command[1..].to_vec();
            args.push(shown);
            run(command[0], &args)
        };
        if run_on(set).is_none() {
            return;
        }
        rasp_write::replace(&path, "new").unwrap();
        let access = run_on(get).unwrap();
        assert!(
            access.contains("everyone allow read") || access.contains("user:nobody:rw"),
            "{access}"
        );
    }

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8(output.stdout).unwrap())
    }
}

#[cfg(windows)]
#[test]
fn an_explicit_access_list_is_kept() {
    let (_directory, path) = file("a.txt");
    let icacls = |args: &[&str]| {
        let output = std::process::Command::new("icacls")
            .arg(&path)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    icacls(&["/grant", "*S-1-1-0:(R)"]);
    let before = icacls(&[]);
    rasp_write::replace(&path, "new").unwrap();
    assert_eq!(icacls(&[]), before);
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

#[cfg(windows)]
#[test]
fn a_hidden_file_stays_hidden() {
    use std::os::windows::fs::MetadataExt as _;
    let (_directory, path) = file("a.txt");
    let status = std::process::Command::new("attrib")
        .arg("+h")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    rasp_write::replace(&path, "new").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().file_attributes() & 2, 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}
