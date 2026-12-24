use std::env::consts::{ARCH, OS};

use crate::constraint;

use super::Source;

const NEWEST_RELEASE: u32 = 27;

const DEFAULT_EXPERIMENTS: [&str; 7] = [
    "dwarf5",
    "greenteagc",
    "jsonv2",
    "randomizedheapbase64",
    "regabiargs",
    "regabiwrappers",
    "sizespecializedmalloc",
];

const KNOWN_OS: [&str; 18] = [
    "aix",
    "android",
    "darwin",
    "dragonfly",
    "freebsd",
    "hurd",
    "illumos",
    "ios",
    "js",
    "linux",
    "nacl",
    "netbsd",
    "openbsd",
    "plan9",
    "solaris",
    "wasip1",
    "windows",
    "zos",
];

const NOT_UNIX: [&str; 6] = ["js", "nacl", "plan9", "wasip1", "windows", "zos"];

const KNOWN_ARCH: [&str; 24] = [
    "386",
    "amd64",
    "amd64p32",
    "arm",
    "armbe",
    "arm64",
    "arm64be",
    "loong64",
    "mips",
    "mipsle",
    "mips64",
    "mips64le",
    "mips64p32",
    "mips64p32le",
    "ppc",
    "ppc64",
    "ppc64le",
    "riscv",
    "riscv64",
    "s390",
    "s390x",
    "sparc",
    "sparc64",
    "wasm",
];

pub(super) struct Platform {
    os: &'static str,
    arch: &'static str,
}

struct Header<'s> {
    leading: &'s str,
    go_build: Option<&'s str>,
    is_ambiguous: bool,
}

fn after_block_comments<'l>(line: &'l str, in_comment: &mut bool) -> &'l str {
    let mut line = line;
    loop {
        if *in_comment {
            let Some((_, rest)) = line.split_once("*/") else {
                return "";
            };
            *in_comment = false;
            line = rest.trim();
        } else if let Some(rest) = line.strip_prefix("/*") {
            *in_comment = true;
            line = rest.trim();
        } else {
            return line;
        }
    }
}

fn header(text: &str) -> Header<'_> {
    let mut leading = 0;
    let mut offset = 0;
    let mut ended = false;
    let mut in_comment = false;
    let mut go_build = None;
    let mut is_ambiguous = false;
    for line in text.split_inclusive('\n') {
        offset += line.len();
        let line = line.trim();
        if line.is_empty() && !ended {
            leading = offset;
            continue;
        }
        ended |= !line.starts_with("//");
        if !in_comment && constraint::is_go_build(line) {
            is_ambiguous |= go_build.is_some();
            go_build = Some(line);
        }
        let code = after_block_comments(line, &mut in_comment);
        if !code.is_empty() && !code.starts_with("//") {
            break;
        }
    }
    Header {
        leading: &text[..leading],
        go_build,
        is_ambiguous,
    }
}

impl Platform {
    pub(super) fn host() -> Self {
        Self {
            os: if OS == "macos" { "darwin" } else { OS },
            arch: match ARCH {
                "x86" => "386",
                "x86_64" => "amd64",
                "aarch64" => "arm64",
                "loongarch64" => "loong64",
                "powerpc64" if cfg!(target_endian = "little") => "ppc64le",
                "powerpc64" => "ppc64",
                arch => arch,
            },
        }
    }

    fn has_tag(&self, tag: &str) -> bool {
        if tag == self.os || tag == self.arch {
            return true;
        }
        match tag {
            "gc" | "cgo" => true,
            "unix" => !NOT_UNIX.contains(&self.os),
            "linux" => self.os == "android",
            "darwin" => self.os == "ios",
            "solaris" => self.os == "illumos",
            _ if let Some(experiment) = tag.strip_prefix("goexperiment.") => {
                DEFAULT_EXPERIMENTS.contains(&experiment)
            }
            _ => tag
                .strip_prefix("go1.")
                .and_then(|minor| minor.parse().ok())
                .is_some_and(|minor: u32| {
                    (1..=NEWEST_RELEASE).contains(&minor) && tag == format!("go1.{minor}")
                }),
        }
    }

    fn accepts_name(&self, name: &str) -> bool {
        let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
        let Some((_, suffixes)) = stem.split_once('_') else {
            return true;
        };
        let suffixes = suffixes.strip_suffix("_test").unwrap_or(suffixes);
        let mut suffixes = suffixes.rsplit('_').filter(|_| suffixes != "test");
        let (last, previous) = (suffixes.next(), suffixes.next());
        match (previous, last) {
            (Some(os), Some(arch)) if KNOWN_OS.contains(&os) && KNOWN_ARCH.contains(&arch) => {
                self.has_tag(os) && self.has_tag(arch)
            }
            (_, Some(last)) if KNOWN_OS.contains(&last) || KNOWN_ARCH.contains(&last) => {
                self.has_tag(last)
            }
            _ => true,
        }
    }

    pub(super) fn builds(&self, source: &Source<'_>) -> bool {
        if !self.accepts_name(source.name) {
            return false;
        }
        let header = header(source.text);
        if header.is_ambiguous {
            return false;
        }
        let holds = |expr: &constraint::Expr| expr.matches(&|tag| self.has_tag(tag));
        if let Some(line) = header.go_build {
            return constraint::parse(line).is_ok_and(|expr| holds(&expr));
        }
        header
            .leading
            .lines()
            .map(str::trim)
            .filter(|line| constraint::is_plus_build(line))
            .filter_map(|line| constraint::parse(line).ok())
            .all(|expr| holds(&expr))
    }
}
