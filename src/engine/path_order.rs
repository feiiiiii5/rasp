use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

pub(super) fn sort(files: &mut [PathBuf]) {
    let by_parts = cfg!(unix) && files.iter().all(|file| is_plain(file));
    let order = |a: &PathBuf, b: &PathBuf| {
        if by_parts {
            part_order(
                a.as_os_str().as_encoded_bytes(),
                b.as_os_str().as_encoded_bytes(),
            )
        } else {
            a.cmp(b)
        }
    };
    if rayon::current_thread_index().is_some() {
        files.par_sort_unstable_by(order);
    } else {
        files.sort_unstable_by(order);
    }
}

fn is_plain(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    let named = |part: &[u8]| !matches!(part, b"" | b"." | b"..");
    let mut rest = bytes.strip_prefix(b"/").unwrap_or(bytes);
    while let Some(at) = memchr::memchr(b'/', rest) {
        let (part, after) = rest.split_at(at);
        if !named(part) {
            return false;
        }
        rest = after.get(1..).unwrap_or_default();
    }
    named(rest)
}

const BLOCK: usize = 16;

fn part_order(mut a: &[u8], mut b: &[u8]) -> Ordering {
    loop {
        let (left, right) = (block(a), block(b));
        if left != right {
            return rank(left, right).cmp(&rank(right, left));
        }
        a = a.get(BLOCK..).unwrap_or_default();
        b = b.get(BLOCK..).unwrap_or_default();
        if a.is_empty() || b.is_empty() {
            return a.len().cmp(&b.len());
        }
    }
}

fn block(bytes: &[u8]) -> u128 {
    let padded = bytes.first_chunk().copied().unwrap_or_else(|| {
        let mut padded = [0; BLOCK];
        if let Some(start) = padded.get_mut(..bytes.len()) {
            start.copy_from_slice(bytes);
        }
        padded
    });
    u128::from_be_bytes(padded)
}

fn rank(own: u128, other: u128) -> u16 {
    let shift = 120 - ((own ^ other).leading_zeros() & !7);
    match (own >> shift) & 0xff {
        0 => 0,
        0x2f => 1,
        byte => u16::try_from(byte).unwrap_or(0) + 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_in_the_order_of_their_path_parts() {
        let names = [
            "a",
            "a b",
            "a-b",
            "a.b",
            "a0",
            "ab",
            "\u{e4}",
            "A",
            "long name of a folder",
            "~",
            "!",
            ".a",
            "...",
        ];
        let mut files = Vec::new();
        for first in names {
            files.push(PathBuf::from(format!("/{first}")));
            for second in names {
                files.push(PathBuf::from(format!("/r/{first}/{second}")));
                files.push(PathBuf::from(format!("{first}/{second}/{first}")));
                files.push(PathBuf::from(format!(
                    "/a folder with a long name/{first}{second}/x"
                )));
            }
        }
        let mut wanted = files.clone();
        wanted.sort();
        files.reverse();
        assert!(files.iter().all(|file| is_plain(file)));
        sort(&mut files);
        assert_eq!(files, wanted);
    }

    #[test]
    fn paths_with_needless_parts_are_sorted_by_their_meaning() {
        for path in [
            "a//b", "a/./b", "a/", "./a", "", ".", "a/.", "//a", "..", "a/../b", "/..",
        ] {
            assert!(!is_plain(Path::new(path)), "{path}");
        }
        let mut files: Vec<PathBuf> = ["a/./z", "a/b", "a/!", "a//c", "a/../d", "a/b/c"]
            .map(PathBuf::from)
            .into();
        sort(&mut files);
        assert_eq!(
            files,
            ["a/../d", "a/!", "a/b", "a/b/c", "a/c", "a/z"].map(PathBuf::from)
        );
    }
}
