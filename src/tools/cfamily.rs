use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::UNIX_EPOCH;

use anyhow::{Result, bail};

use twox_hash::XxHash3_128;

use super::managed::{Archive, Asset, Tool};
use super::tool_key::Key;
use super::{Found, run_bounded, run_tool};
use crate::cache::{Lookup, ResultCache};
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CppLint {
    compile_commands: Option<String>,
    checks: Option<String>,
}
use crate::diagnostic::{Diagnostic, Severity};

pub(crate) static CLANG_FORMAT: Tool = Tool {
    name: "clang-format",
    version: "23.1.8",
    env: "RASP_CLANG_FORMAT",
    assets: &[
        Asset {
            target: "linux-gnu-x86_64",
            url: "https://files.pythonhosted.org/packages/1f/59/7b2f54f5ea4a46f6b89d9d514070202b5b75a7f7ca4c3da29376c1545bc3/clang_format-23.1.8-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            sha256: "c19d177badee30701cdfc7d943102a806bf8455bd5061efda2082f68752ef843",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "linux-gnu-aarch64",
            url: "https://files.pythonhosted.org/packages/d5/c0/7d76834f44f2fbad0f71be3a8e97ce18b6b21b98878397b064d167721658/clang_format-23.1.8-py2.py3-none-manylinux_2_26_aarch64.manylinux_2_28_aarch64.whl",
            sha256: "295ee5bbfbf2b6f7746656a424d78fbe9131bcd66939c686b4c0fdf790d618f5",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "linux-musl-x86_64",
            url: "https://files.pythonhosted.org/packages/e1/7e/4fd2d3003dba589b3319aadeda80eec399bc87d15260fcc9a8f2d307890e/clang_format-23.1.8-py2.py3-none-musllinux_1_2_x86_64.whl",
            sha256: "83605a6511a2ff222ef54b08b9fc685727397c62acb3d81dd9cfaeed1acfb693",
            archive: Archive::ZipTree(&[
                "clang_format/data/bin/clang-format",
                "clang_format.libs/",
            ]),
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "linux-musl-aarch64",
            url: "https://files.pythonhosted.org/packages/25/11/5e67782d31672123e4797c466a40916f706e34a2f5820af09243b0a3bbdb/clang_format-23.1.8-py2.py3-none-musllinux_1_2_aarch64.whl",
            sha256: "bbac8afb5fa4fcbda3cac625143fb45d0af3288c0c8b88412797a34f1da9aad7",
            archive: Archive::ZipTree(&[
                "clang_format/data/bin/clang-format",
                "clang_format.libs/",
            ]),
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://files.pythonhosted.org/packages/b3/47/8878417bdf899c2c857ae7c355b3a3c872f25dbf3dd736f54b5921d80e7c/clang_format-23.1.8-py2.py3-none-macosx_10_9_x86_64.whl",
            sha256: "ada3873a68da6f65e04727427c3bf3e4f46f5f22954716f1cf3b15ebfd58a321",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://files.pythonhosted.org/packages/0b/89/ccf3e3ae9069052af3e4a5e464d473b94900cf4b287d60489e485d4a73b5/clang_format-23.1.8-py2.py3-none-macosx_11_0_arm64.whl",
            sha256: "d2cf4a9b154dbd47f7524b534e2886a1e4b51f098257aac90a6e859155f08e83",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://files.pythonhosted.org/packages/8a/e1/810fcf95de967f8c47a9bdbc0f40193da8f18682d330a4f808f9e6d7c177/clang_format-23.1.8-py2.py3-none-win_amd64.whl",
            sha256: "3d78c191de383c77c5e43d7405e15a2851220a1e2b99fb8626033612556d35f7",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format.exe",
        },
    ],
};

pub(crate) static CLANG_TIDY: Tool = Tool {
    name: "clang-tidy",
    version: "23.1.7",
    env: "RASP_CLANG_TIDY",
    assets: &[
        Asset {
            target: "linux-gnu-x86_64",
            url: "https://files.pythonhosted.org/packages/9e/16/8a93d3254168e76815c67fa55a8ac5d6273ed679a47a2d9405d915bb06af/clang_tidy-23.1.7-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            sha256: "214aa1dc4a7ddb08b526b12019dea94735b1ed965663b05919f2ad73da1a67ed",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "linux-gnu-aarch64",
            url: "https://files.pythonhosted.org/packages/65/92/16d78c4be8cb8ae0c4a36df1cfc12cee2adaa2edb2da3613a5a4fff48f7a/clang_tidy-23.1.7-py2.py3-none-manylinux_2_26_aarch64.manylinux_2_28_aarch64.whl",
            sha256: "70648c5a8a452bceb6f063d8a5f14bff2dd03ab79b13bbb331909ece9044ec3c",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "linux-musl-x86_64",
            url: "https://files.pythonhosted.org/packages/d5/65/d9e4c0ca4ea4930a84e6bc7e6188550a817de721ad302871f8d3b74f3b49/clang_tidy-23.1.7-py2.py3-none-musllinux_1_2_x86_64.whl",
            sha256: "c51d5edae9c4656e0620846f019f927fbc83fce8bafb4d25a1b6dee4609e553c",
            archive: Archive::ZipTree(&[
                "clang_tidy/data/bin/clang-tidy",
                "clang_tidy/data/lib/",
                "clang_tidy.libs/",
            ]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://files.pythonhosted.org/packages/57/09/a176ea1c10d65c3999467ad7aa7fa990795ca8a4c933d5a34a772e1e4fa3/clang_tidy-23.1.7-py2.py3-none-macosx_10_9_x86_64.whl",
            sha256: "f9d8200f7eff62b9f66aea9efbb6641ae96d54a55ba1f2a3aee0f21113d3db88",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://files.pythonhosted.org/packages/0a/f6/73a789740819623e0915265652b89104c6ef85162da043f9a2f17c33c547/clang_tidy-23.1.7-py2.py3-none-macosx_11_0_arm64.whl",
            sha256: "86314492bb85505022c0ce734b19cfb1e85e0c3337974a93e8d6eed7200cf36d",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://files.pythonhosted.org/packages/8d/3f/b137a40cfd586f3565fdd3ef9bef8276596b98306bf7f1c4fec3ccea85b1/clang_tidy-23.1.7-py2.py3-none-win_amd64.whl",
            sha256: "c74bcd3cc490c777dce5ea3176907f19a5ff7b0fb106c5bdfbb45a2d2bb7fbe1",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy.exe",
        },
    ],
};

const DEFAULT_CHECKS: &str = "clang-diagnostic-*,bugprone-*,-bugprone-easily-swappable-parameters";

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
static DIAGNOSTIC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"^(.+?):(\d+):(\d+): (warning|error): (.*) \[([^\]]+?)(?:,-warnings-as-errors)?\]$",
    )
    .expect("valid clang-tidy pattern")
});

fn compile_commands(root: &Path, options: &CppLint) -> Result<Option<PathBuf>> {
    if let Some(value) = &options.compile_commands {
        let path = root.join(value);
        let dir = if path.is_dir() {
            path
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        };
        if !dir.join("compile_commands.json").is_file() {
            bail!("no compile_commands.json in {}", dir.display());
        }
        return Ok(Some(dir));
    }
    if root.join("compile_commands.json").is_file() {
        return Ok(Some(root.to_path_buf()));
    }
    let mut builds: Vec<PathBuf> = std::fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|dir| dir.join("compile_commands.json").is_file())
        .collect();
    builds.sort();
    Ok(builds.into_iter().next())
}

pub(crate) fn missing_headers(
    root: &Path,
    config: &crate::config::Config,
    found: &[Diagnostic],
) -> Option<String> {
    let files: BTreeSet<&str> = found
        .iter()
        .filter(|item| {
            item.rule == "clang-tidy/clang-diagnostic-error"
                && item.message.ends_with("file not found")
        })
        .map(|item| item.path.as_str())
        .collect();
    if files.is_empty() || !matches!(compile_commands(root, &config.lint.cpp), Ok(None)) {
        return None;
    }
    let files = crate::style::plural(files.len(), "file");
    Some(format!(
        "clang-tidy could not find headers included in {files}, because there is no compile_commands.json with the include folders; CMake writes one with -DCMAKE_EXPORT_COMPILE_COMMANDS=ON and Meson always does"
    ))
}

fn has_config(folder: &Path) -> bool {
    folder
        .ancestors()
        .any(|dir| dir.join(".clang-tidy").is_file() || dir.join("_clang-tidy").is_file())
}

fn config_without_removed_key(folder: &Path) -> Option<String> {
    let config = folder
        .ancestors()
        .map(|dir| dir.join(".clang-tidy"))
        .find(|config| config.is_file())?;
    let text = std::fs::read_to_string(config).ok()?;
    let kept: String = text
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("AnalyzeTemporaryDtors:"))
        .collect();
    let inherits = kept
        .lines()
        .filter_map(|line| line.strip_prefix("InheritParentConfig:"))
        .any(|value| value.trim_start().starts_with("true"));
    (kept.len() < text.len() && !kept.trim().is_empty() && !inherits).then_some(kept)
}

pub(crate) fn tidy_args(root: &Path, options: &CppLint) -> Result<(Vec<String>, bool)> {
    let mut args = vec!["--quiet".to_owned(), "--allow-no-checks".to_owned()];
    if let Some(checks) = &options.checks {
        args.push(format!("--checks={checks}"));
    }
    let database = compile_commands(root, options)?;
    if let Some(dir) = &database {
        args.push("-p".to_owned());
        args.push(dir.to_string_lossy().into_owned());
    }
    args.push("--use-color=false".to_owned());
    Ok((args, database.is_some()))
}

fn sysroot() -> Option<&'static str> {
    static SDK: OnceLock<Option<String>> = OnceLock::new();
    SDK.get_or_init(|| {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let output = Command::new("xcrun").arg("--show-sdk-path").output().ok()?;
        let path = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.status.success() && !path.is_empty()).then_some(path)
    })
    .as_deref()
}

pub(crate) fn lint(
    root: &Path,
    files: &[PathBuf],
    options: &CppLint,
    cache: bool,
) -> Result<super::lint_cache::Linted> {
    let (base, database) = tidy_args(root, options)?;
    let mut tail = Vec::new();
    if !database {
        tail.push("--".to_owned());
        if let Some(sdk) = sysroot() {
            tail.extend(["-isysroot".to_owned(), sdk.to_owned()]);
        }
    }
    let results = if cache {
        open_cache(root, files, options, &base)
    } else {
        ResultCache::off()
    };
    let merged = Merged::default();
    let failures = if results.enabled() {
        lint_cached(root, files, &base, &tail, &results, &merged)?
    } else {
        bounded(files.iter().enumerate().collect(), |(at, file)| {
            let rel = crate::engine::relative(root, file);
            let run = tidy(root, &rel, &base, &tail, &[])?;
            merged.add(at, run.found);
            Ok(run.failure.map(|reason| (rel, reason)))
        })?
    };
    let mut linted = super::lint_cache::Linted::from(merged.into_found());
    linted.failed = failures
        .into_iter()
        .flatten()
        .map(|(path, reason)| super::FileFailure {
            tool: CLANG_TIDY.name,
            path,
            reason,
        })
        .collect();
    Ok(linted)
}

fn open_cache(root: &Path, files: &[PathBuf], options: &CppLint, base: &[String]) -> ResultCache {
    let mut key = Key::new(format!("{base:?}{DEFAULT_CHECKS}{:?}", sysroot()));
    if key.tool(&CLANG_TIDY).is_none()
        || key
            .ancestors(files, &[".clang-tidy", "_clang-tidy"])
            .is_none()
    {
        return ResultCache::off();
    }
    key.env(&[
        "CPATH",
        "C_INCLUDE_PATH",
        "CPLUS_INCLUDE_PATH",
        "OBJC_INCLUDE_PATH",
        "SDKROOT",
    ]);
    if let Ok(Some(dir)) = compile_commands(root, options) {
        key.file(dir.join("compile_commands.json"));
    }
    key.finish("lint-clang-tidy", |_, _| false)
        .map_or_else(ResultCache::off, |namespace| {
            ResultCache::open(root, "lint-clang-tidy", namespace)
        })
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cached {
    found: Vec<Found>,
    deps: Vec<PathBuf>,
    bases: Vec<PathBuf>,
    missing: Vec<String>,
    digest: String,
}

fn lint_cached(
    root: &Path,
    files: &[PathBuf],
    base: &[String],
    tail: &[String],
    results: &ResultCache,
    merged: &Merged,
) -> Result<Vec<Option<(String, String)>>> {
    let stamps = Stamps::default();
    let mut misses = Vec::new();
    for (at, file) in files.iter().enumerate() {
        let rel = crate::engine::relative(root, file);
        match results.lookup(file, &rel, |cached: &Cached| {
            stamps.digest(&cached.deps, &cached.bases, &cached.missing) == cached.digest
        }) {
            Lookup::Hit(cached) => merged.add(at, cached.found),
            Lookup::Miss(pending) => misses.push((
                at,
                rel,
                pending.map(|mut pending| {
                    pending.release_bytes();
                    pending
                }),
            )),
        }
    }
    let extra = ["--extra-arg=-H".to_owned(), "--extra-arg=-v".to_owned()];
    let failures = bounded(misses, |(at, rel, pending)| {
        let run = tidy(root, &rel, base, tail, &extra)?;
        if let Some(reason) = run.failure {
            merged.add(at, run.found);
            return Ok(Some((rel, reason)));
        }
        let found = match (pending, watched(&run.stderr, &root.join(&rel))) {
            (Some(pending), Some((deps, bases))) => {
                let missing: Vec<String> = run
                    .found
                    .iter()
                    .filter(|item| item.rule == "clang-tidy/clang-diagnostic-error")
                    .filter_map(|item| NOT_FOUND.captures(&item.message)?.get(1))
                    .map(|name| name.as_str().to_owned())
                    .collect();
                let digest = stamps.digest(&deps, &bases, &missing);
                let cached = Cached {
                    found: run.found,
                    deps,
                    bases,
                    missing,
                    digest,
                };
                results.store(pending, &cached);
                cached.found
            }
            _ => run.found,
        };
        merged.add(at, found);
        Ok(None)
    })?;
    drop(results.save());
    Ok(failures)
}

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
static COMPILATION_DIR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#""-fdebug-compilation-dir=([^"]*)""#)
        .expect("valid compilation dir pattern")
});

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
static NOT_FOUND: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new("^'(.+?)' file not found").expect("valid missing include pattern")
});

fn watched(stderr: &str, main: &Path) -> Option<(Vec<PathBuf>, Vec<PathBuf>)> {
    let dir = PathBuf::from(COMPILATION_DIR.captures(stderr)?.get(1)?.as_str());
    let mut bases = BTreeSet::new();
    let mut deps = vec![main.to_path_buf()];
    let mut listing = false;
    for line in stderr.lines() {
        if let Some(header) = line
            .strip_prefix('.')
            .map(|rest| rest.trim_start_matches('.'))
            .and_then(|rest| rest.strip_prefix(' '))
        {
            deps.push(dir.join(header));
        } else if line.starts_with("#include ") && line.ends_with("search starts here:") {
            listing = true;
        } else if line == "End of search list." {
            listing = false;
        } else if let Some(missing) = line
            .strip_prefix("ignoring nonexistent directory \"")
            .and_then(|rest| rest.strip_suffix('"'))
        {
            _ = bases.insert(dir.join(missing));
        } else if listing && let Some(entry) = line.strip_prefix(' ') {
            let entry = entry
                .strip_suffix(" (framework directory)")
                .or_else(|| entry.strip_suffix(" (headermap)"))
                .unwrap_or(entry);
            _ = bases.insert(dir.join(entry));
        }
    }
    deps.sort();
    deps.dedup();
    bases.extend(
        deps.iter()
            .filter_map(|dep| dep.parent().map(Path::to_path_buf)),
    );
    Some((deps, bases.into_iter().collect()))
}

#[derive(Default)]
struct Stamps(Mutex<HashMap<PathBuf, Option<(u64, u128)>>>);

impl Stamps {
    fn digest(&self, deps: &[PathBuf], bases: &[PathBuf], missing: &[String]) -> String {
        let mut memo = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut hasher = XxHash3_128::new();
        let mut visit = |path: &Path| {
            let stamp = memo.get(path).copied().unwrap_or_else(|| {
                let stamp = std::fs::metadata(path).ok().and_then(|meta| {
                    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                    Some((meta.len(), modified.as_nanos()))
                });
                _ = memo.insert(path.to_path_buf(), stamp);
                stamp
            });
            match stamp {
                Some((len, modified)) => {
                    hasher.write(&[1]);
                    hasher.write(&len.to_le_bytes());
                    hasher.write(&modified.to_le_bytes());
                }
                None => hasher.write(&[0]),
            }
        };
        for path in deps.iter().chain(bases) {
            visit(path);
        }
        for dep in deps {
            for base in bases {
                let Ok(rest) = dep.strip_prefix(base) else {
                    continue;
                };
                for shadow in bases {
                    visit(&shadow.join(rest));
                }
            }
        }
        for name in missing {
            for base in bases {
                visit(&base.join(name));
            }
        }
        format!("{:x}", hasher.finish_128())
    }
}

struct Run {
    found: Vec<Found>,
    stderr: String,
    failure: Option<String>,
}

fn tidy(root: &Path, rel: &str, base: &[String], tail: &[String], extra: &[String]) -> Result<Run> {
    let mut args = base.to_vec();
    if let Some(config) = root.join(rel).parent().and_then(config_without_removed_key) {
        args.push(format!("--config={config}"));
    }
    let has_checks = args.iter().any(|arg| arg.starts_with("--checks="))
        || root.join(rel).parent().is_some_and(has_config);
    if !has_checks {
        args.push(format!("--checks={DEFAULT_CHECKS}"));
    }
    args.extend_from_slice(extra);
    args.push(rel.to_owned());
    args.extend_from_slice(tail);
    let output = match run_tool(
        &CLANG_TIDY,
        &args,
        None,
        Some(root),
        crate::child::Limits::per_file(1),
    ) {
        Ok(output) => output,
        Err(error) => {
            let stopped = error.downcast::<crate::child::Stopped>()?;
            return Ok(Run {
                found: Vec::new(),
                stderr: String::new(),
                failure: Some(stopped.to_string()),
            });
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let mut found = Vec::new();
    for line in stdout.lines() {
        let Some(caps) = DIAGNOSTIC.captures(line) else {
            continue;
        };
        let number = |i: usize| {
            caps.get(i)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1)
        };
        let (line, column) = (number(2), number(3));
        let mut file = PathBuf::new();
        for part in root
            .join(caps.get(1).map_or("", |m| m.as_str()))
            .components()
        {
            match part {
                std::path::Component::ParentDir => _ = file.pop(),
                std::path::Component::CurDir => {}
                part => file.push(part),
            }
        }
        found.push(Found {
            rule: format!("clang-tidy/{}", caps.get(6).map_or("", |m| m.as_str())),
            severity: if caps.get(4).is_some_and(|m| m.as_str() == "error") {
                Severity::Error
            } else {
                Severity::Warn
            },
            path: crate::engine::relative(root, &file),
            line,
            column,
            end_line: line,
            end_column: column,
            message: caps.get(5).map_or("", |m| m.as_str()).to_owned(),
            fixes: Vec::new(),
        });
    }
    let failure = (found.is_empty() && !output.status.success()).then(|| {
        stdout
            .lines()
            .chain(stderr.lines())
            .find_map(|line| line.strip_prefix("error: "))
            .map_or_else(
                || super::reason(&output),
                |error| {
                    error
                        .trim_end_matches(" [clang-diagnostic-error]")
                        .to_owned()
                },
            )
    });
    Ok(Run {
        found,
        stderr,
        failure,
    })
}

fn bounded<T: Send, R: Send>(
    items: Vec<T>,
    work: impl Fn(T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    run_bounded(items, cores, work)
        .into_iter()
        .map(|result| result.map_err(|_| anyhow::anyhow!("clang-tidy panicked"))?)
        .collect()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Spot {
    path: String,
    line: usize,
    column: usize,
    rule: String,
    message: String,
}

#[derive(Default)]
struct Merged(Mutex<BTreeMap<Spot, (usize, Severity)>>);

impl Merged {
    fn add(&self, at: usize, found: Vec<Found>) {
        let mut spots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for item in found {
            let spot = Spot {
                path: item.path,
                line: item.line,
                column: item.column,
                rule: item.rule,
                message: item.message,
            };
            let first = spots.entry(spot).or_insert((at, item.severity));
            if at < first.0 {
                *first = (at, item.severity);
            }
        }
        drop(spots);
    }

    fn into_found(self) -> Vec<Found> {
        self.0
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .into_iter()
            .map(|(spot, (_, severity))| Found {
                rule: spot.rule,
                severity,
                path: spot.path,
                line: spot.line,
                column: spot.column,
                end_line: spot.line,
                end_column: spot.column,
                message: spot.message,
                fixes: Vec::new(),
            })
            .collect()
    }
}

pub(crate) fn is_c_family(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "c" | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "c++"
                | "hh"
                | "hpp"
                | "hxx"
                | "h++"
                | "ipp"
                | "inl"
                | "mm"
                | "cu"
                | "cuh"
        )
    })
}

pub(crate) fn format_all(files: &[(&Path, &str)]) -> Vec<Result<String>> {
    match files {
        [_, _, ..] => format_together(files),
        _ => None,
    }
    .unwrap_or_else(|| {
        files
            .iter()
            .map(|(path, text)| format(path, text))
            .collect()
    })
}

fn format_together(files: &[(&Path, &str)]) -> Option<Vec<Result<String>>> {
    let on_disk =
        |path: &Path, text: &str| std::fs::read(path).is_ok_and(|disk| disk == text.as_bytes());
    if !files.iter().all(|(path, text)| on_disk(path, text)) {
        return None;
    }
    let mut args = vec![
        "--output-replacements-xml".to_owned(),
        "--verbose".to_owned(),
    ];
    for (path, _) in files.iter().filter(|(_, text)| !text.is_empty()) {
        let name = path.to_str().filter(|name| !name.contains('\n'))?;
        args.push(name.to_owned());
    }
    if args.len() == 2 {
        return None;
    }
    let limits = crate::child::Limits::per_file(1);
    let output = run_tool(&CLANG_FORMAT, &args, None, None, limits).ok()?;
    if !output.status.success() {
        return None;
    }
    let notes = String::from_utf8(output.stderr).ok()?;
    let listed: Vec<&str> = notes
        .lines()
        .filter_map(|line| line.strip_prefix("Formatting [")?.split_once("] "))
        .map(|(_, path)| path)
        .collect();
    let edits = String::from_utf8(output.stdout).ok()?;
    let mut edits = edits.split("<?xml version='1.0'?>").skip(1);
    if edits.clone().count() != listed.len() {
        return None;
    }
    let mut listed = listed.into_iter().peekable();
    let formatted: Option<Vec<Result<String>>> = files
        .iter()
        .map(|(path, text)| {
            if !on_disk(path, text) {
                return None;
            }
            if listed.next_if(|name| path.to_str() == Some(name)).is_some() {
                return apply_edits(text, edits.next()?).map(Ok);
            }
            Some(if text.is_empty() {
                Ok(String::new())
            } else {
                format(path, text)
            })
        })
        .collect();
    formatted.filter(|_| listed.next().is_none())
}

fn apply_edits(text: &str, edits: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for edit in edits.split("<replacement ").skip(1) {
        let (place, rest) = edit.split_once('>')?;
        let (raw, _) = rest.split_once("</replacement>")?;
        let (offset, length) = place.split_once(' ')?;
        let number = |field: &str, name: &str| -> Option<usize> {
            field
                .strip_prefix(name)?
                .strip_prefix("='")?
                .strip_suffix('\'')?
                .parse()
                .ok()
        };
        let start = number(offset, "offset")?;
        out.push_str(text.get(done..start)?);
        out.push_str(&quick_xml::escape::unescape(raw).ok()?);
        done = start + number(length, "length")?;
    }
    out.push_str(text.get(done..)?);
    Some(out)
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let args = [format!("--assume-filename={}", path.display())];
    let output = run_tool(
        &CLANG_FORMAT,
        &args,
        Some(text),
        path.parent(),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        bail!("{}", super::reason(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::{Found, Merged, Severity};

    fn found(line: usize, severity: Severity) -> Found {
        Found {
            rule: "clang-tidy/bugprone-sizeof-expression".to_owned(),
            severity,
            path: "include/size.hpp".to_owned(),
            line,
            column: 1,
            end_line: line,
            end_column: 1,
            message: "suspicious".to_owned(),
            fixes: Vec::new(),
        }
    }

    #[test]
    fn a_shared_finding_is_held_once_with_the_severity_of_the_first_file() {
        let merged = Merged::default();
        merged.add(2, vec![found(7, Severity::Warn), found(3, Severity::Warn)]);
        merged.add(1, vec![found(7, Severity::Error)]);
        merged.add(3, vec![found(7, Severity::Warn)]);
        let kept: Vec<(usize, Severity)> = merged
            .into_found()
            .into_iter()
            .map(|item| (item.line, item.severity))
            .collect();
        assert_eq!(kept, [(3, Severity::Warn), (7, Severity::Error)]);
    }
}
