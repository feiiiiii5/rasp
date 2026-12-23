use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use super::dart::{dart, in_scope, package, runs};
use super::{Corrected, Fixed};

const MOST_PASSES: usize = 4;

const BYTE_ORDER_MARK: char = '\u{feff}';

#[derive(Deserialize)]
struct Answer {
    id: Option<String>,
    error: Option<Refusal>,
    result: Option<BulkFixes>,
}

#[derive(Deserialize)]
struct Refusal {
    message: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BulkFixes {
    message: String,
    edits: Vec<FileEdit>,
}

#[derive(Deserialize)]
struct FileEdit {
    file: PathBuf,
    edits: Vec<Edit>,
}

#[derive(Deserialize)]
struct Edit {
    offset: usize,
    length: usize,
    replacement: String,
}

fn edited(text: &str, edits: &[Edit]) -> Result<String> {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    for edit in edits {
        let range = edit.offset..edit.offset.saturating_add(edit.length);
        if units.get(range.clone()).is_none() {
            bail!("the Dart analysis server sent an edit outside of the file");
        }
        drop(units.splice(range, edit.replacement.encode_utf16()));
    }
    String::from_utf16(&units).context("the Dart analysis server sent an edit inside a character")
}

struct Server {
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
    asked: usize,
}

impl Server {
    fn ask(&mut self, method: &str, params: &serde_json::Value) -> Result<BulkFixes> {
        self.asked += 1;
        let id = self.asked.to_string();
        let request = serde_json::json!({ "id": id, "method": method, "params": params });
        let ended = || format!("the Dart analysis server ended before it answered {method}");
        self.requests
            .write_all(format!("{request}\n").as_bytes())
            .with_context(ended)?;
        self.requests.flush().with_context(ended)?;
        let mut line = Vec::new();
        loop {
            line.clear();
            if self.answers.read_until(b'\n', &mut line)? == 0 {
                bail!(ended());
            }
            let Ok(answer) = serde_json::from_slice::<Answer>(&line) else {
                continue;
            };
            if answer.id.as_ref() != Some(&id) {
                continue;
            }
            if let Some(refusal) = answer.error {
                bail!("{}", refusal.message);
            }
            let fixes = answer.result.unwrap_or_default();
            if !fixes.message.is_empty() {
                bail!("{}", fixes.message);
            }
            return Ok(fixes);
        }
    }

    fn show<'a>(&mut self, texts: impl Iterator<Item = (&'a PathBuf, &'a Text)>) -> Result<()> {
        let overlays: serde_json::Map<_, _> = texts
            .map(|(file, text)| {
                let overlay = serde_json::json!({ "type": "add", "content": text.now });
                (file.display().to_string(), overlay)
            })
            .collect();
        let overlays = serde_json::json!({ "files": overlays });
        self.ask("analysis.updateContent", &overlays).map(drop)
    }
}

struct Text {
    before: String,
    now: String,
}

impl Text {
    fn new(before: String) -> Self {
        let now = before
            .strip_prefix(BYTE_ORDER_MARK)
            .unwrap_or(&before)
            .to_owned();
        Self { before, now }
    }

    fn has_parts(&self) -> bool {
        part_lines(&self.now).next().is_some()
    }

    fn after(&self) -> String {
        let mark = self.before.starts_with(BYTE_ORDER_MARK);
        let mark = mark.then_some(BYTE_ORDER_MARK);
        mark.into_iter().chain(self.now.chars()).collect()
    }
}

type Texts = BTreeMap<PathBuf, Text>;

fn has_part(library: &str, file: &Path) -> bool {
    let name = file.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| part_lines(library).any(|line| line.contains(name)))
}

fn part_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| line.split_whitespace().next() == Some("part"))
}

fn whole(edits: Vec<FileEdit>, texts: &Texts, split: &mut BTreeSet<PathBuf>) -> Vec<FileEdit> {
    let (mut kept, unasked): (Vec<_>, Vec<_>) = edits
        .into_iter()
        .partition(|edit| texts.contains_key(&edit.file));
    let mut left: Vec<(PathBuf, String)> = unasked
        .into_iter()
        .map(|edit| {
            let text = std::fs::read_to_string(&edit.file).unwrap_or_default();
            (edit.file, text)
        })
        .collect();
    while let Some((file, text)) = left.pop() {
        kept.retain(|edit| {
            let own = texts.get(&edit.file).map_or("", |text| text.now.as_str());
            let together = has_part(&text, &edit.file) || has_part(own, &file);
            if together {
                _ = split.insert(edit.file.clone());
                left.push((edit.file.clone(), own.to_owned()));
            }
            !together
        });
    }
    kept
}

fn corrected(
    server: &mut Server,
    packages: &[PathBuf],
    mut texts: Texts,
) -> Result<(Texts, BTreeSet<PathBuf>)> {
    let mut split = BTreeSet::new();
    let roots = serde_json::json!({ "included": packages, "excluded": [] });
    server.show(texts.iter())?;
    drop(server.ask("analysis.setAnalysisRoots", &roots)?);
    let included = if texts.values().any(Text::has_parts) {
        packages.iter().collect()
    } else {
        texts.keys().collect::<Vec<_>>()
    };
    let request = serde_json::json!({ "included": included });
    for _ in 0..MOST_PASSES {
        let edits = whole(
            server.ask("edit.bulkFixes", &request)?.edits,
            &texts,
            &mut split,
        );
        if edits.is_empty() {
            break;
        }
        let mut changed = BTreeSet::new();
        for FileEdit { file, edits } in edits {
            if let Some(text) = texts.get_mut(&file) {
                text.now = edited(&text.now, &edits)
                    .with_context(|| format!("cannot fix {}", file.display()))?;
                _ = changed.insert(file);
            }
        }
        server.show(texts.iter().filter(|(file, _)| changed.contains(*file)))?;
    }
    drop(server.ask("server.shutdown", &serde_json::json!({}))?);
    Ok((texts, split))
}

fn converse(dart: &Path, packages: &[PathBuf], texts: Texts) -> Result<(Texts, BTreeSet<PathBuf>)> {
    let mut command = Command::new(dart);
    _ = command.args([
        "language-server",
        "--protocol=analyzer",
        "--suppress-analytics",
    ]);
    if let Some(package) = packages.first() {
        _ = command.current_dir(package);
    }
    let limits = crate::child::Limits::per_file(texts.len());
    crate::child::converse(&mut command, limits, |requests, answers| {
        let mut server = Server {
            requests,
            answers,
            asked: 0,
        };
        corrected(&mut server, packages, texts)
    })
}

fn fix_packages(
    root: &Path,
    dart: &Path,
    packages: &[PathBuf],
    files: &BTreeMap<PathBuf, Vec<PathBuf>>,
    fixed: &mut Fixed,
) {
    let texts: Texts = packages
        .iter()
        .filter_map(|package| files.get(package))
        .flatten()
        .filter_map(|file| Some((file.clone(), Text::new(std::fs::read_to_string(file).ok()?))))
        .collect();
    if texts.is_empty() {
        return;
    }
    match converse(dart, packages, texts) {
        Ok((texts, split)) => {
            for file in split {
                fixed.note(format!(
                    "{} was not fixed, because dart would also change its library or part, which rasp was not asked to fix; run rasp on both",
                    crate::engine::relative(root, &file)
                ));
            }
            fixed.save(texts.into_iter().map(|(path, text)| Corrected {
                path,
                after: text.after().into_bytes(),
                before: text.before.into_bytes(),
            }));
        }
        Err(error) => {
            let stopped = error.downcast_ref::<crate::child::Stopped>();
            let hangs = stopped.is_some_and(crate::child::Stopped::ran_out_of_time);
            if hangs || packages.len() == 1 {
                let named: Vec<String> = packages
                    .iter()
                    .map(|package| crate::engine::relative(root, package))
                    .collect();
                fixed.fail(error.context(format!("dart fix failed in {}", first_of(&named))));
                return;
            }
            let (first, second) = packages.split_at(packages.len().div_ceil(2));
            fix_packages(root, dart, first, files, fixed);
            fix_packages(root, dart, second, files, fixed);
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Pubspec {
    name: String,
    dependencies: Option<serde_yaml_ng::Mapping>,
    dev_dependencies: Option<serde_yaml_ng::Mapping>,
}

#[derive(Deserialize)]
struct Resolved {
    packages: Vec<ResolvedPackage>,
}

#[derive(Deserialize)]
struct ResolvedPackage {
    name: String,
}

fn knows(dir: &Path, package: &str) -> bool {
    std::fs::read(dir.join(".dart_tool/package_config.json"))
        .ok()
        .and_then(|config| serde_json::from_slice::<Resolved>(&config).ok())
        .is_some_and(|config| config.packages.iter().any(|found| found.name == package))
}

fn missing(package: &Path) -> Option<&'static str> {
    let text = crate::engine::read_text(package.join("pubspec.yaml")).ok()?;
    let pubspec: Pubspec = serde_yaml_ng::from_str(&text).unwrap_or_default();
    if package.ancestors().any(|dir| knows(dir, &pubspec.name)) {
        return None;
    }
    let dependencies: serde_yaml_ng::Mapping = pubspec
        .dependencies
        .into_iter()
        .chain(pubspec.dev_dependencies)
        .flatten()
        .collect();
    if dependencies.contains_key("flutter") {
        return Some("flutter pub get");
    }
    (!dependencies.is_empty()).then_some("dart pub get")
}

fn first_of(packages: &[String]) -> String {
    let first = packages.first().map_or("", String::as_str);
    let first = if first.is_empty() { "." } else { first };
    match packages.len().saturating_sub(1) {
        0 => first.to_owned(),
        more => format!("{first} and {more} more packages"),
    }
}

pub(crate) fn fix(root: &Path, files: &[PathBuf]) -> Fixed {
    let mut fixed = Fixed::default();
    let Some(dart) = dart() else {
        return fixed;
    };
    let mut packages: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for file in in_scope(root, files) {
        let file = dunce::simplified(&file).to_path_buf();
        if let Some(package) = package(&file).filter(|_| file.to_str().is_some()) {
            packages.entry(package).or_default().push(file);
        }
    }
    let mut unresolved: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    packages.retain(|package, _| {
        let command = missing(package);
        if let Some(command) = command {
            unresolved
                .entry(command)
                .or_default()
                .push(crate::engine::relative(root, package));
        }
        command.is_none()
    });
    for (command, packages) in unresolved {
        fixed.fail(anyhow::anyhow!(
            "run `{command}` first in {}: without its packages dart does not know the types that a fix depends on",
            first_of(&packages)
        ));
    }
    let sizes = packages
        .iter()
        .map(|(package, files)| (package.clone(), files.len()))
        .collect();
    for run in runs(sizes) {
        fix_packages(root, dart, &run, &packages, &mut fixed);
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::{Edit, Text, edited};

    fn edit(offset: usize, length: usize, replacement: &str) -> Edit {
        Edit {
            offset,
            length,
            replacement: replacement.to_owned(),
        }
    }

    #[test]
    fn offsets_count_utf16_units() {
        let text = "// \u{1f600}\u{e9}\r\nvar a = \"\u{1f600}\";\r\n";
        let edits = [edit(19, 1, "'"), edit(16, 1, "'")];
        assert_eq!(
            edited(text, &edits).unwrap(),
            "// \u{1f600}\u{e9}\r\nvar a = '\u{1f600}';\r\n"
        );
    }

    #[test]
    fn an_edit_that_does_not_fit_is_refused() {
        for (text, offset, length) in [("ab", 1, 5), ("ab", usize::MAX, 2), ("\u{1f600}", 1, 1)] {
            drop(edited(text, &[edit(offset, length, "")]).unwrap_err());
        }
    }

    #[test]
    fn the_byte_order_mark_is_kept() {
        for before in ["", "\u{feff}", "\u{feff}\u{feff}a\r\n", "a\n"] {
            assert_eq!(Text::new(before.to_owned()).after(), before);
        }
    }
}
