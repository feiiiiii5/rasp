use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};

use super::managed::{Archive, Asset, Tool};
use super::{Found, run_tool};
use crate::config::FmtTable;
use crate::diagnostic::Severity;

pub(crate) static CLANG_FORMAT: Tool = Tool {
    name: "clang-format",
    version: "23.1.8",
    env: "RASP_CLANG_FORMAT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://files.pythonhosted.org/packages/1f/59/7b2f54f5ea4a46f6b89d9d514070202b5b75a7f7ca4c3da29376c1545bc3/clang_format-23.1.8-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            sha256: "c19d177badee30701cdfc7d943102a806bf8455bd5061efda2082f68752ef843",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://files.pythonhosted.org/packages/d5/c0/7d76834f44f2fbad0f71be3a8e97ce18b6b21b98878397b064d167721658/clang_format-23.1.8-py2.py3-none-manylinux_2_26_aarch64.manylinux_2_28_aarch64.whl",
            sha256: "295ee5bbfbf2b6f7746656a424d78fbe9131bcd66939c686b4c0fdf790d618f5",
            archive: Archive::Zip,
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
            target: "linux-x86_64",
            url: "https://files.pythonhosted.org/packages/9e/16/8a93d3254168e76815c67fa55a8ac5d6273ed679a47a2d9405d915bb06af/clang_tidy-23.1.7-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            sha256: "214aa1dc4a7ddb08b526b12019dea94735b1ed965663b05919f2ad73da1a67ed",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
            member: "clang_tidy/data/bin/clang-tidy",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://files.pythonhosted.org/packages/65/92/16d78c4be8cb8ae0c4a36df1cfc12cee2adaa2edb2da3613a5a4fff48f7a/clang_tidy-23.1.7-py2.py3-none-manylinux_2_26_aarch64.manylinux_2_28_aarch64.whl",
            sha256: "70648c5a8a452bceb6f063d8a5f14bff2dd03ab79b13bbb331909ece9044ec3c",
            archive: Archive::ZipTree(&["clang_tidy/data/bin/clang-tidy", "clang_tidy/data/lib/"]),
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

const DEFAULT_CHECKS: &str = "clang-diagnostic-*,clang-analyzer-*,bugprone-*";

#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant exercised by the tests"
)]
static DIAGNOSTIC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^(.+?):(\d+):(\d+): (warning|error): (.*) \[([^\]]+)\]$")
        .expect("valid clang-tidy pattern")
});

fn compile_commands(root: &Path, table: &FmtTable) -> Result<Option<PathBuf>> {
    if let Some(value) = table.get("compile_commands") {
        let path = root.join(
            value
                .as_str()
                .context("lint.cpp.compile_commands must be a string")?,
        );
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

fn has_config(root: &Path) -> bool {
    root.ancestors()
        .any(|dir| dir.join(".clang-tidy").is_file() || dir.join("_clang-tidy").is_file())
}

pub(crate) fn tidy_args(root: &Path, table: &FmtTable) -> Result<(Vec<String>, bool)> {
    for key in table.keys() {
        if !matches!(key.as_str(), "compile_commands" | "checks") {
            bail!("unknown option lint.cpp.{key}");
        }
    }
    let mut args = vec!["--quiet".to_owned()];
    if let Some(checks) = table.get("checks") {
        let checks = checks
            .as_str()
            .context("lint.cpp.checks must be a string")?;
        args.push(format!("--checks={checks}"));
    } else if !has_config(root) {
        args.push(format!("--checks={DEFAULT_CHECKS}"));
    }
    let database = compile_commands(root, table)?;
    if let Some(dir) = &database {
        args.push("-p".to_owned());
        args.push(dir.to_string_lossy().into_owned());
    }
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

pub(crate) fn lint(root: &Path, files: &[PathBuf], table: &FmtTable) -> Result<Vec<Found>> {
    let (base, database) = tidy_args(root, table)?;
    let mut found = Vec::new();
    for chunk in files.chunks(64) {
        let mut args = base.clone();
        args.extend(chunk.iter().map(|p| crate::engine::relative(root, p)));
        if !database {
            args.push("--".to_owned());
            if let Some(sdk) = sysroot() {
                args.extend(["-isysroot".to_owned(), sdk.to_owned()]);
            }
        }
        let output = run_tool(&CLANG_TIDY, &args, None, Some(root))?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let before = found.len();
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
            let file = root.join(caps.get(1).map_or("", |m| m.as_str()));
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
        if found.len() == before && !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if let Some(error) = stderr.lines().find(|l| l.starts_with("Error")) {
                bail!("clang-tidy failed: {error}");
            }
        }
    }
    Ok(found)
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

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let args = [format!("--assume-filename={}", path.display())];
    let output = run_tool(&CLANG_FORMAT, &args, Some(text), path.parent())?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}
