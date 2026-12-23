use std::collections::VecDeque;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const MAX_DIRS: usize = 64;

pub(crate) fn is_jvm_package(dir: &Path) -> bool {
    let Some(source) = first_source(dir) else {
        return false;
    };
    let Some(package) = std::fs::read(&source)
        .ok()
        .and_then(|bytes| declared(&String::from_utf8_lossy(&bytes)))
    else {
        return false;
    };
    let Some(above) = dir.parent() else {
        return false;
    };
    let Some(inside) = source
        .parent()
        .and_then(|folder| folder.strip_prefix(above).ok())
    else {
        return false;
    };
    let folders: Vec<&OsStr> = inside.iter().collect();
    let names: Vec<&OsStr> = package.split('.').map(OsStr::new).collect();
    names.ends_with(&folders)
}

fn first_source(dir: &Path) -> Option<PathBuf> {
    let mut queue = VecDeque::from([dir.to_path_buf()]);
    for _ in 0..MAX_DIRS {
        let folder = queue.pop_front()?;
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut folders = Vec::new();
        let mut sources = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "java" || ext == "kt")
            {
                sources.push(path);
            }
        }
        if let Some(source) = sources.into_iter().min() {
            return Some(source);
        }
        folders.sort_unstable();
        queue.extend(folders);
    }
    None
}

fn declared(text: &str) -> Option<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .find_map(|line| {
            let name = line.trim().strip_prefix("package ")?;
            let name = name.split([';', '/']).next().unwrap_or(name).trim();
            (!name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$' | '`')))
            .then(|| name.replace('`', ""))
        })
}
