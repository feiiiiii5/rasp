use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use regex::Regex;
use serde::Deserialize;

use super::managed::{Archive, Asset, Tool};
use super::{Corrected, Fixed, Found, run_tool};
use crate::diagnostic::Severity;

pub(crate) static MAGO: Tool = Tool {
    name: "mago",
    version: "1.66.3",
    env: "RASP_MAGO",
    assets: &[
        Asset {
            target: "linux-gnu-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-unknown-linux-gnu.tar.gz",
            sha256: "47cb86b2f31a8503580bd0228b409aee09c269378019a0979fab2987225033c8",
            archive: Archive::TarGz,
            member: "mago-1.66.3-x86_64-unknown-linux-gnu/mago",
        },
        Asset {
            target: "linux-gnu-aarch64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-aarch64-unknown-linux-gnu.tar.gz",
            sha256: "94361da0f3e572a487ed59964168b9131d1c3028e6bfaa915b632655c71a0c2f",
            archive: Archive::TarGz,
            member: "mago-1.66.3-aarch64-unknown-linux-gnu/mago",
        },
        Asset {
            target: "linux-musl-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-unknown-linux-musl.tar.gz",
            sha256: "c70669d844e53373ced08bcfac72a029c630c7beaa9a851bb528c943adc75552",
            archive: Archive::TarGz,
            member: "mago-1.66.3-x86_64-unknown-linux-musl/mago",
        },
        Asset {
            target: "linux-musl-aarch64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-aarch64-unknown-linux-musl.tar.gz",
            sha256: "addd585ecb47770f9922485638484752b7fc783cf43d6688b3a781d41b0d13c1",
            archive: Archive::TarGz,
            member: "mago-1.66.3-aarch64-unknown-linux-musl/mago",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-apple-darwin.tar.gz",
            sha256: "59580a1267bcbcbeca6e5559d1f3ec93c7b762d39a148f9df9ea252e913c7b02",
            archive: Archive::TarGz,
            member: "mago-1.66.3-x86_64-apple-darwin/mago",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-aarch64-apple-darwin.tar.gz",
            sha256: "df0f2a1c655227de7180c3b4d32d6d76552e39fe168976ca5c8d0b3e0dddb7ce",
            archive: Archive::TarGz,
            member: "mago-1.66.3-aarch64-apple-darwin/mago",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/carthage-software/mago/releases/download/1.66.3/mago-1.66.3-x86_64-pc-windows-msvc.zip",
            sha256: "1ed2f9ff0eb15a6bf9b35868a9d8a6d45b97c6093e45cafebf57066d3aaf0c02",
            archive: Archive::Zip,
            member: "mago-1.66.3-x86_64-pc-windows-msvc/mago.exe",
        },
    ],
};

pub(crate) fn is_php(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "php")
}

pub(crate) const CONFIG_NAMES: [&str; 8] = [
    "mago.toml",
    "mago.yaml",
    "mago.yml",
    "mago.json",
    "mago.dist.toml",
    "mago.dist.yaml",
    "mago.dist.yml",
    "mago.dist.json",
];

const OLDEST_PHP: &str = "7.4";

fn oldest_allowed(constraint: &str) -> Option<(u32, u32)> {
    let version = Regex::new(r"(<=?|!=)?\s*v?(\d+)(?:\.(\d+))?[\d.*x]*").ok()?;
    constraint
        .split('|')
        .filter(|range| !range.trim().is_empty())
        .map(|range| {
            let found = version
                .captures_iter(range)
                .find(|found| found.get(1).is_none())?;
            let minor = found.get(3).map_or(Ok(0), |minor| minor.as_str().parse());
            Some((found[2].parse().ok()?, minor.ok()?))
        })
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .min()
}

fn project_php(dir: &Path) -> Option<String> {
    dir.ancestors().find_map(|dir| {
        let text = std::fs::read(dir.join("composer.json")).ok()?;
        let manifest: serde_json::Value = serde_json::from_slice(&text).ok()?;
        let (major, minor) = oldest_allowed(manifest.pointer("/require/php")?.as_str()?)?;
        Some(format!("{major}.{minor}"))
    })
}

fn version_args(dir: &Path, fallback: Option<&str>) -> Vec<String> {
    let configured = std::env::var_os("MAGO_PHP_VERSION").is_some()
        || dir
            .ancestors()
            .any(|dir| CONFIG_NAMES.iter().any(|name| dir.join(name).is_file()));
    if configured {
        return Vec::new();
    }
    project_php(dir)
        .or_else(|| fallback.map(str::to_owned))
        .map_or_default(|version| {
            vec![
                format!("--php-version={version}"),
                "--allow-unsupported-php-version".to_owned(),
            ]
        })
}

fn workspace(root: &Path, file: &Path) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
        .find(|dir| dir.join("mago.toml").is_file() || dir.join("composer.json").is_file())
        .unwrap_or(root)
        .to_path_buf()
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let root = dir
        .ancestors()
        .find(|d| d.join("mago.toml").is_file())
        .unwrap_or(dir);
    let mut args = version_args(&std::path::absolute(dir)?, Some(OLDEST_PHP));
    args.extend([
        "fmt".to_owned(),
        "--stdin-input".to_owned(),
        format!("--stdin-filepath={}", path.display()),
    ]);
    let output = run_tool(
        &MAGO,
        &args,
        Some(text),
        Some(root),
        crate::child::Limits::per_file(1),
    )?;
    if !output.status.success() {
        bail!("{}", super::reason(&output));
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[derive(Deserialize)]
struct Report {
    issues: Vec<Issue>,
}

#[derive(Deserialize)]
struct Issue {
    level: String,
    code: String,
    message: String,
    annotations: Vec<Annotation>,
}

impl Issue {
    fn needs_newer_php(&self) -> bool {
        self.code == "semantics" && self.message.contains("available in PHP")
    }
}

#[derive(Deserialize)]
struct Annotation {
    kind: String,
    span: Span,
}

#[derive(Deserialize)]
struct Span {
    file_id: FileId,
    start: Position,
    end: Position,
}

#[derive(Deserialize)]
struct FileId {
    path: PathBuf,
}

#[derive(Deserialize)]
struct Position {
    line: usize,
    column: usize,
}

fn grouped(root: &Path, files: &[PathBuf]) -> BTreeMap<PathBuf, Vec<String>> {
    let mut groups: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for file in files {
        let dir = workspace(root, file);
        let rel = crate::engine::relative(&dir, file);
        let rel = if rel.starts_with('-') {
            format!("./{rel}")
        } else {
            rel
        };
        groups.entry(dir).or_default().push(rel);
    }
    groups
}

#[derive(Deserialize)]
struct Rule {
    code: String,
}

const SAFE_FIXES: [&str; 20] = [
    "array-style",
    "braced-string-interpolation",
    "combine-consecutive-issets",
    "deprecated-cast",
    "deprecated-switch-semicolon",
    "explicit-nullable-param",
    "explicit-octal",
    "lowercase-type-hint",
    "no-hash-emoji",
    "no-noop",
    "no-redundant-binary-string-prefix",
    "no-redundant-final",
    "no-redundant-isset",
    "no-redundant-parentheses",
    "no-redundant-readonly",
    "no-redundant-use",
    "no-self-assignment",
    "no-trailing-space",
    "readable-literal",
    "sensitive-parameter",
];

fn fixed_rules(dir: &Path, version: &[String]) -> Result<Vec<String>> {
    let mut args = version.to_vec();
    args.extend(["lint", "--list-rules", "--json"].map(str::to_owned));
    let output = run_tool(
        &MAGO,
        &args,
        None,
        Some(dir),
        crate::child::Limits::per_file(1),
    )?;
    let Ok(rules) = serde_json::from_slice::<Vec<Rule>>(&output.stdout) else {
        bail!("mago lint --list-rules failed: {}", super::reason(&output));
    };
    Ok(rules
        .into_iter()
        .map(|rule| rule.code)
        .filter(|code| SAFE_FIXES.contains(&code.as_str()))
        .collect())
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Fixed {
    let mut fixed = Fixed::default();
    for (dir, paths) in grouped(root, files) {
        if let Err(error) = fix_group(&dir, &paths, &mut fixed) {
            fixed.fail(error);
        }
    }
    fixed
}

type Texts = BTreeMap<PathBuf, (PathBuf, Vec<u8>)>;

fn fix_group(dir: &Path, paths: &[String], fixed: &mut Fixed) -> Result<()> {
    let version = version_args(&std::path::absolute(dir)?, Some(OLDEST_PHP));
    let rules = fixed_rules(dir, &version)?;
    if rules.is_empty() {
        return Ok(());
    }
    for chunk in paths.chunks(256) {
        let mut args = version.clone();
        args.extend([
            "lint".to_owned(),
            "--reporting-format".to_owned(),
            "json".to_owned(),
            "--only".to_owned(),
            rules.join(","),
        ]);
        args.extend(chunk.iter().cloned());
        let texts: Texts = chunk
            .iter()
            .filter_map(|file| {
                let path = dir.join(file);
                let text = std::fs::read(&path).ok()?;
                Some((std::fs::canonicalize(&path).ok()?, (path, text)))
            })
            .collect();
        let limits = crate::child::Limits::per_file(chunk.len());
        let output = run_tool(&MAGO, &args, None, Some(dir), limits)?;
        if output.status.success() && output.stdout.trim_ascii().is_empty() {
            continue;
        }
        let Ok(offered) = serde_json::from_slice(&output.stdout) else {
            bail!("mago lint failed: {}", super::reason(&output));
        };
        let offers = corrected(offered, texts);
        let broken = unparsed(&offers)?;
        for (index, fix) in offers.into_iter().enumerate() {
            if broken.contains(&index) {
                let path = crate::engine::relative(dir, &fix.path);
                fixed.fail(anyhow::anyhow!(
                    "the fixes of mago would break {path}, so it was left alone"
                ));
            } else {
                fixed.save([fix]);
            }
        }
    }
    Ok(())
}

fn unparsed(offers: &[Corrected]) -> Result<BTreeSet<usize>> {
    if offers.is_empty() {
        return Ok(BTreeSet::new());
    }
    let dir = tempfile::tempdir()?;
    for (index, fix) in offers.iter().enumerate() {
        std::fs::write(dir.path().join(format!("{index}.php")), &fix.after)?;
    }
    let args = ["lint", "--semantics", "--reporting-format", "json", "."].map(str::to_owned);
    let limits = crate::child::Limits::per_file(offers.len());
    let output = run_tool(&MAGO, &args, None, Some(dir.path()), limits)?;
    if output.status.success() && output.stdout.trim_ascii().is_empty() {
        return Ok(BTreeSet::new());
    }
    let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
        bail!("mago lint failed: {}", super::reason(&output));
    };
    Ok(report
        .issues
        .iter()
        .filter(|issue| UNREADABLE.contains(&issue.code.as_str()))
        .flat_map(|issue| &issue.annotations)
        .filter_map(|found| found.span.file_id.path.file_stem()?.to_str()?.parse().ok())
        .collect())
}

const UNREADABLE: [&str; 2] = ["parse", "syntax"];

#[derive(Deserialize)]
struct Offered {
    issues: Vec<OfferedFix>,
}

#[derive(Deserialize)]
struct OfferedFix {
    #[serde(default)]
    code: String,
    #[serde(default)]
    annotations: Vec<Annotation>,
    #[serde(default)]
    edits: Vec<(Source, Vec<Edit>)>,
}

#[derive(Deserialize)]
struct Source {
    path: PathBuf,
    size: usize,
}

#[derive(Deserialize)]
struct Edit {
    range: std::ops::Range<usize>,
    new_text: Vec<u8>,
    safety: String,
}

const fn collide(one: &std::ops::Range<usize>, other: &std::ops::Range<usize>) -> bool {
    let overlap = one.start < other.end && other.start < one.end;
    let same_place = one.start == other.start && one.end == one.start && other.end == other.start;
    overlap || same_place
}

fn accept(chosen: &mut Vec<Edit>, text: &[u8], offered: Vec<Edit>) {
    let free = |(index, edit): (usize, &Edit)| {
        edit.safety == "safe"
            && text.get(edit.range.clone()).is_some()
            && !chosen
                .iter()
                .chain(offered.iter().take(index))
                .any(|other| collide(&edit.range, &other.range))
    };
    if offered.iter().enumerate().all(free) {
        chosen.extend(offered);
    }
}

fn corrected(offered: Offered, texts: Texts) -> Vec<Corrected> {
    let unparsed: BTreeSet<PathBuf> = offered
        .issues
        .iter()
        .filter(|issue| UNREADABLE.contains(&issue.code.as_str()))
        .flat_map(|issue| &issue.annotations)
        .filter_map(|found| std::fs::canonicalize(&found.span.file_id.path).ok())
        .collect();
    let mut chosen: HashMap<PathBuf, Vec<Edit>> = HashMap::new();
    for (source, edits) in offered.issues.into_iter().flat_map(|issue| issue.edits) {
        let Ok(path) = std::fs::canonicalize(&source.path) else {
            continue;
        };
        if let Some((_, text)) = texts.get(&path).filter(|_| !unparsed.contains(&path))
            && text.len() == source.size
        {
            accept(chosen.entry(path).or_default(), text, edits);
        }
    }
    texts
        .into_iter()
        .filter_map(|(found, (path, before))| {
            let mut edits = chosen.remove(&found)?;
            edits.sort_by_key(|edit| std::cmp::Reverse((edit.range.start, edit.range.end)));
            let mut after = before.clone();
            for edit in edits {
                drop(after.splice(edit.range, edit.new_text));
            }
            Some(Corrected {
                path,
                before,
                after,
            })
        })
        .collect()
}

pub(crate) fn lint(root: &Path, files: &[PathBuf]) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    for (dir, paths) in grouped(root, files) {
        let version = version_args(&std::path::absolute(&dir)?, None);
        for chunk in paths.chunks(256) {
            let mut args = version.clone();
            args.extend([
                "lint".to_owned(),
                "--reporting-format".to_owned(),
                "json".to_owned(),
            ]);
            args.extend(chunk.iter().cloned());
            let output = run_tool(
                &MAGO,
                &args,
                None,
                Some(&dir),
                crate::child::Limits::per_file(chunk.len()),
            )?;
            if output.status.success() && output.stdout.trim_ascii().is_empty() {
                continue;
            }
            let Ok(report) = serde_json::from_slice::<Report>(&output.stdout) else {
                bail!("mago lint failed: {}", super::reason(&output));
            };
            for issue in report.issues {
                if !version.is_empty() && issue.needs_newer_php() {
                    continue;
                }
                let Some(annotation) = issue
                    .annotations
                    .iter()
                    .find(|a| a.kind == "Primary")
                    .or_else(|| issue.annotations.first())
                else {
                    continue;
                };
                let span = &annotation.span;
                found.push(Found {
                    rule: format!("mago/{}", issue.code),
                    severity: if matches!(issue.level.as_str(), "Error" | "Warning") {
                        Severity::Error
                    } else {
                        Severity::Warn
                    },
                    path: crate::engine::relative(root, &dir.join(&span.file_id.path)),
                    line: span.start.line,
                    column: span.start.column,
                    end_line: span.end.line,
                    end_column: span.end.column,
                    message: issue.message,
                    fixes: Vec::new(),
                });
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{Edit, accept, oldest_allowed};

    fn fix(start: usize, end: usize) -> Edit {
        Edit {
            range: start..end,
            new_text: b"x".to_vec(),
            safety: "safe".to_owned(),
        }
    }

    #[test]
    fn a_fix_is_taken_whole_or_not_at_all() {
        let text = b"a \xe9 texts";
        let mut chosen = Vec::new();
        accept(&mut chosen, text, vec![fix(0, 1), fix(5, 7)]);
        assert_eq!(chosen.len(), 2);
        for refused in [
            vec![fix(8, 9), fix(6, 8)],
            vec![Edit {
                safety: "potentiallyunsafe".to_owned(),
                ..fix(1, 2)
            }],
            vec![fix(1, 2), fix(8, 90)],
            vec![fix(8, 9), fix(8, 9)],
        ] {
            accept(&mut chosen, text, refused);
            assert_eq!(chosen.len(), 2);
        }
        accept(&mut chosen, text, vec![fix(1, 1), fix(7, 8)]);
        assert_eq!(chosen.len(), 4);
        accept(&mut chosen, text, vec![fix(1, 1)]);
        assert_eq!(chosen.len(), 4);
    }

    #[test]
    fn composer_constraints_give_the_oldest_php() {
        for (constraint, oldest) in [
            ("^8.1", Some((8, 1))),
            (">=7.4", Some((7, 4))),
            (">= 7.2.5", Some((7, 2))),
            ("~8.3.0", Some((8, 3))),
            ("8.*", Some((8, 0))),
            ("8.4.*", Some((8, 4))),
            ("^8", Some((8, 0))),
            ("^8.0 || ^7.4", Some((7, 4))),
            ("^5.6|^7.0", Some((5, 6))),
            ("<8.5.1, >=8.2", Some((8, 2))),
            ("!=8.0.2 >=8.0", Some((8, 0))),
            ("7.3 - 8.4", Some((7, 3))),
            ("<9", None),
            ("*", None),
            ("^8.2 || *", None),
        ] {
            assert_eq!(oldest_allowed(constraint), oldest, "{constraint}");
        }
    }
}
