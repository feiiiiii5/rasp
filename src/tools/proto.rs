use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context as _, Result, anyhow, bail};
use regex::Regex;
use serde::Deserialize;

use super::lint_cache::Linted;
use super::managed::{Archive, Asset, Tool};
use super::{FileFailure, Found, run_tool};
use crate::diagnostic::Severity;

pub(crate) static BUF: Tool = Tool {
    name: "buf",
    version: "1.76.0",
    env: "RASP_BUF",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/bufbuild/buf/releases/download/v1.76.0/buf-Linux-x86_64",
            sha256: "a5207dc47826c273d84ce310b803e802c44d5de7d00e999ab3f240905696a0b8",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/bufbuild/buf/releases/download/v1.76.0/buf-Linux-aarch64",
            sha256: "fdb1d5ab6aedbc5b87974e6266ac45c34335fc68675682809871185d0df8ed49",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/bufbuild/buf/releases/download/v1.76.0/buf-Darwin-x86_64",
            sha256: "53ebb24b13a1d9073c1b0880d4becf506409188d5a7292c1b093c5fc51e2c4a6",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/bufbuild/buf/releases/download/v1.76.0/buf-Darwin-arm64",
            sha256: "e911a56bc976944429e4435e754a7bcd2431354e797be622eeed891611f2664c",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/bufbuild/buf/releases/download/v1.76.0/buf-Windows-x86_64.exe",
            sha256: "afa9d3ec29d0cfe48b6e93470b77391fe2416c24ed6428a39840fe55f1361a74",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) fn is_proto(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "proto")
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let name = path.file_name().context("proto file has no name")?;
    let args = [
        "format".to_owned(),
        format!("--stdin-filepath={}", name.to_string_lossy()),
    ];
    let output = run_tool(
        &BUF,
        &args,
        Some(text),
        path.parent(),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        bail!("{}", super::reason(&output));
    }
    let formatted = String::from_utf8(output.stdout)?;
    if let Some(word) = lost_word(text, &formatted) {
        bail!("buf format would drop `{word}`");
    }
    Ok(formatted)
}

fn lost_word<'text>(before: &'text str, after: &'text str) -> Option<&'text str> {
    let words = |text| str::split(text, |c: char| !c.is_alphanumeric() && c != '_');
    let mut kept: HashMap<&str, usize> = HashMap::new();
    for word in words(after) {
        *kept.entry(word).or_default() += 1;
    }
    words(before).filter(|word| !word.is_empty()).find(|word| {
        kept.get_mut(word)
            .and_then(|count| count.checked_sub(1).map(|left| *count = left))
            .is_none()
    })
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Module {
    dir: PathBuf,
    build_adds_imports: bool,
}

const BUILD_FILES: [&str; 4] = ["pom.xml", "build.gradle", "build.gradle.kts", "build.sbt"];

fn module(root: &Path, file: &Path) -> Module {
    let configured = file
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| dir.join("buf.yaml").is_file() || dir.join("buf.work.yaml").is_file());
    Module {
        dir: configured.map_or_else(|| source_folder(root, file), Path::to_path_buf),
        build_adds_imports: configured.is_none() && has_build_file(root, file),
    }
}

fn has_build_file(root: &Path, file: &Path) -> bool {
    file.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .any(|dir| BUILD_FILES.iter().any(|name| dir.join(name).is_file()))
}

fn source_folder(root: &Path, file: &Path) -> PathBuf {
    static PACKAGE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?m)^\s*package\s+([\w.]+)\s*;"));
    static IMPORT: LazyLock<Regex> =
        LazyLock::new(|| compile(r#"(?m)^\s*import\s+(?:public\s+|weak\s+)?["']([^"']+)["']"#));
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let first = |pattern: &Regex| Some(pattern.captures(&text)?.get(1)?.as_str().to_owned());
    let dir = file.parent().unwrap_or(root);
    let below_package = first(&PACKAGE).and_then(|package| {
        let folders: PathBuf = package.split('.').collect();
        dir.ends_with(&folders)
            .then(|| dir.ancestors().nth(folders.components().count()))?
    });
    let below_source_set = dir.ancestors().find(|dir| {
        dir.ancestors()
            .nth(2)
            .is_some_and(|sources| sources.ends_with("src"))
    });
    let imports: Vec<&str> = IMPORT
        .captures_iter(&text)
        .filter_map(|import| Some(import.get(1)?.as_str()))
        .collect();
    [Some(dir), Some(root), below_source_set, below_package]
        .into_iter()
        .flatten()
        .filter(|dir| dir.starts_with(root))
        .max_by_key(|dir| {
            imports
                .iter()
                .filter(|import| dir.join(import).is_file())
                .count()
        })
        .unwrap_or(root)
        .to_path_buf()
}

fn compile(pattern: &str) -> Regex {
    #[expect(clippy::expect_used, reason = "every pattern is a literal")]
    Regex::new(pattern).expect("the pattern is valid")
}

#[derive(Deserialize)]
struct Annotation {
    path: String,
    start_line: usize,
    start_column: usize,
    end_line: usize,
    end_column: usize,
    #[serde(rename = "type")]
    kind: String,
    message: String,
}

const NO_IMPORT: &str = "imported file does not exist";

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Linted> {
    let mut modules: BTreeMap<Module, Vec<String>> = BTreeMap::new();
    for file in files {
        modules
            .entry(module(root, file))
            .or_default()
            .push(crate::engine::relative(root, file));
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let mut linted = Linted::default();
    for run in super::run_bounded(modules.into_iter().collect(), cores, |(module, wanted)| {
        lint_module(root, &module, &wanted)
    }) {
        let run = run.map_err(|_| anyhow!("buf lint panicked"))??;
        linted.found.extend(run.found);
        linted.failed.extend(run.failed);
    }
    Ok(linted)
}

fn lint_module(root: &Path, module: &Module, wanted: &[String]) -> Result<Linted> {
    let Module {
        dir,
        build_adds_imports,
    } = module;
    let mut linted = Linted::default();
    let folder = Some(crate::engine::relative(root, dir))
        .filter(|folder| !folder.is_empty())
        .unwrap_or_else(|| "the project".to_owned());
    let failed = |reason: String| {
        let failure = FileFailure {
            tool: "buf",
            path: folder.clone(),
            reason,
        };
        Ok(Linted {
            failed: vec![failure],
            ..Linted::default()
        })
    };
    let args = ["lint".to_owned(), "--error-format=json".to_owned()];
    let run = run_tool(
        &BUF,
        &args,
        None,
        Some(dir),
        crate::child::Limits::per_file(wanted.len()),
    );
    let output = match run {
        Ok(output) => output,
        Err(error) => return failed(error.downcast::<crate::child::Stopped>()?.to_string()),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() && stdout.trim().is_empty() {
        return failed(super::reason(&output));
    }
    let annotations = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).context("buf printed invalid JSON"))
        .collect::<Result<Vec<Annotation>>>()?;
    let mut unresolved: BTreeMap<&str, usize> = BTreeMap::new();
    for annotation in annotations
        .iter()
        .filter(|found| found.message == NO_IMPORT)
    {
        if *build_adds_imports {
            _ = unresolved
                .entry(&annotation.path)
                .or_insert(annotation.start_line);
        }
    }
    for annotation in &annotations {
        let path = crate::engine::relative(root, &dir.join(&annotation.path));
        if !wanted.contains(&path) || unresolved.contains_key(annotation.path.as_str()) {
            continue;
        }
        linted.found.push(Found {
            rule: format!("buf/{}", annotation.kind),
            severity: Severity::Error,
            path,
            line: annotation.start_line.max(1),
            column: annotation.start_column.max(1),
            end_line: annotation.end_line.max(1),
            end_column: annotation.end_column.max(1),
            message: annotation.message.clone(),
            fixes: Vec::new(),
        });
    }
    for (path, line) in unresolved {
        let path = crate::engine::relative(root, &dir.join(path));
        if wanted.contains(&path) {
            linted.failed.push(FileFailure {
                tool: "buf",
                path,
                reason: format!("line {line} imports a file that is not in {folder}"),
            });
        }
    }
    Ok(linted)
}
