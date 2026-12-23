use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::{Config, RngSeed, TestError, TestRunner};

const BATCH: usize = 48;
const LONGEST_SEED: usize = 8000;
const SEED_DIRECTORIES: &[&str] = &["tests/fixtures", "site/src", "docs"];
const SAVED: &str = "tests/fixtures/fuzz";
const PIECES: &[&str] = &[
    "\u{e9}",
    "\u{65e5}\u{672c}",
    "\u{1f469}\u{200d}\u{1f467}",
    "\u{a0}",
    "\u{200b}",
    "\u{2028}",
    "\u{feff}",
    "\u{3000}",
    "\u{ad}",
    "\t",
    "\u{c}",
    "\\",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "<",
    ">",
    "\"",
    "'",
    "`",
    ";",
    ",",
    ":",
    "=",
    "*",
    "#",
    "-",
    "|",
    "&",
    "@",
    "$",
    "/",
    "\n",
    "\n\n",
    " ",
];

static SEEDS: LazyLock<Vec<(PathBuf, String)>> = LazyLock::new(|| {
    let mut seeds = Vec::new();
    for directory in SEED_DIRECTORIES {
        collect(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join(directory),
            &mut seeds,
        );
    }
    seeds.sort();
    seeds
});

fn collect(directory: &Path, seeds: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, seeds);
        } else if let Ok(text) = std::fs::read_to_string(&path)
            && text.len() <= LONGEST_SEED
        {
            seeds.push((path, text));
        }
    }
}

#[derive(Debug, Clone)]
enum Change {
    Comment(Index, u16),
    Insert(Index, Index),
    RemoveToken(Index),
    SwapTokens(Index, Index),
    RemoveLine(Index),
    RepeatLine(Index, Index),
    Join(Index, Index),
    Truncate(Index),
    Nest(u8),
    CarriageReturns,
    NoFinalNewline,
}

#[derive(Debug, Clone)]
struct Case {
    seed: Index,
    window: Option<(Index, u8)>,
    changes: Vec<Change>,
}

fn change() -> impl Strategy<Value = Change> {
    let at = any::<Index>;
    prop_oneof![
        6 => (at(), 1000..9999_u16).prop_map(|(place, number)| Change::Comment(place, number)),
        4 => (at(), at()).prop_map(|(place, piece)| Change::Insert(place, piece)),
        2 => at().prop_map(Change::RemoveToken),
        2 => (at(), at()).prop_map(|(one, other)| Change::SwapTokens(one, other)),
        2 => at().prop_map(Change::RemoveLine),
        2 => (at(), at()).prop_map(|(from, to)| Change::RepeatLine(from, to)),
        1 => (at(), at()).prop_map(|(seed, place)| Change::Join(seed, place)),
        1 => at().prop_map(Change::Truncate),
        1 => (1..40_u8).prop_map(Change::Nest),
        1 => Just(Change::CarriageReturns),
        1 => Just(Change::NoFinalNewline),
    ]
}

fn case() -> impl Strategy<Value = Case> {
    (
        any::<Index>(),
        proptest::option::weighted(0.75, (any::<Index>(), 1..40_u8)),
        proptest::collection::vec(change(), 0..4),
    )
        .prop_map(|(seed, window, changes)| Case {
            seed,
            window,
            changes,
        })
}

struct Language {
    extension: &'static str,
    comment: (&'static str, &'static str),
    nest: (&'static str, &'static str),
}

impl Language {
    fn seeds(&self) -> Vec<&'static str> {
        SEEDS
            .iter()
            .filter(|(path, _)| {
                path.extension()
                    .is_some_and(|found| found == self.extension)
            })
            .map(|(_, text)| text.as_str())
            .collect()
    }

    fn build(&self, case: &Case, seeds: &[&str]) -> String {
        let mut text = (*case.seed.get(seeds)).to_owned();
        if let Some((start, length)) = &case.window {
            let lines: Vec<&str> = text.split_inclusive('\n').collect();
            if !lines.is_empty() {
                let start = start.index(lines.len());
                let end = lines.len().min(start + usize::from(*length));
                text = lines.get(start..end).unwrap_or_default().concat();
            }
        }
        for change in &case.changes {
            text = self.apply(change, &text, seeds);
        }
        text
    }

    fn apply(&self, change: &Change, text: &str, seeds: &[&str]) -> String {
        let mut tokens = tokens(text);
        let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
        match change {
            Change::Comment(place, number) => {
                let comment = format!("{}k{number}k{}", self.comment.0, self.comment.1);
                tokens.insert(place.index(tokens.len() + 1), &comment);
                return tokens.concat();
            }
            Change::Insert(place, piece) => {
                tokens.insert(place.index(tokens.len() + 1), piece.get(PIECES));
            }
            Change::RemoveToken(place) if !tokens.is_empty() => {
                _ = tokens.remove(place.index(tokens.len()));
            }
            Change::SwapTokens(one, other) if !tokens.is_empty() => {
                let length = tokens.len();
                tokens.swap(one.index(length), other.index(length));
            }
            Change::RemoveLine(place) if !lines.is_empty() => {
                _ = lines.remove(place.index(lines.len()));
                return lines.concat();
            }
            Change::RepeatLine(from, to) if !lines.is_empty() => {
                lines.insert(to.index(lines.len()), from.get(&lines.clone()));
                return lines.concat();
            }
            Change::Join(seed, place) => {
                lines.insert(place.index(lines.len() + 1), seed.get(seeds));
                return lines.concat();
            }
            Change::Truncate(place) => tokens.truncate(place.index(tokens.len() + 1)),
            Change::Nest(depth) => {
                let depth = usize::from(*depth);
                return format!(
                    "{}{text}{}",
                    self.nest.0.repeat(depth),
                    self.nest.1.repeat(depth)
                );
            }
            Change::CarriageReturns => return text.replace("\r\n", "\n").replace('\n', "\r\n"),
            Change::NoFinalNewline => return text.trim_end().to_owned(),
            Change::RemoveToken(_)
            | Change::SwapTokens(..)
            | Change::RemoveLine(_)
            | Change::RepeatLine(..) => {}
        }
        tokens.concat()
    }
}

fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let kind = |c: char| (c.is_alphanumeric() || c == '_', c.is_whitespace());
    let mut previous = None;
    for (at, c) in text.char_indices() {
        let current = kind(c);
        if previous.is_some_and(|before| before != current || current == (false, false)) {
            tokens.push(text.get(start..at).unwrap_or_default());
            start = at;
        }
        previous = Some(current);
    }
    if start < text.len() {
        tokens.push(text.get(start..).unwrap_or_default());
    }
    tokens
}

struct Run {
    report: String,
    refused: HashSet<usize>,
    texts: Vec<String>,
}

fn fmt(directory: &Path, names: &[String]) -> Result<Run, String> {
    let output = Command::new(env!("CARGO_BIN_EXE_rasp"))
        .arg("fmt")
        .current_dir(directory)
        .env("RASP_NO_CACHE", "1")
        .env("NO_COLOR", "1")
        .env_remove("GITHUB_ACTIONS")
        .output()
        .map_err(|error| error.to_string())?;
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let crashed = report
        .lines()
        .any(|line| line.contains("panicked at") && !line.contains("registry"));
    if crashed || !matches!(output.status.code(), Some(0 | 2)) {
        return Err(format!("rasp fmt ended with {}\n{report}", output.status));
    }
    let refused = names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            report.lines().any(|line| {
                line.contains(name.as_str())
                    && !line.starts_with("formatted")
                    && !line.ends_with("so that code stays as written")
            })
        })
        .map(|(index, _)| index)
        .collect();
    let texts = names
        .iter()
        .map(|name| {
            std::fs::read_to_string(directory.join(name)).map_err(|error| error.to_string())
        })
        .collect::<Result<_, _>>()?;
    Ok(Run {
        report,
        refused,
        texts,
    })
}

fn problem(names: &[String], sources: &[String]) -> Result<Option<(usize, String)>, String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    std::fs::create_dir_all(directory.path().join(".git")).map_err(|error| error.to_string())?;
    for (name, source) in names.iter().zip(sources) {
        std::fs::write(directory.path().join(name), source).map_err(|error| error.to_string())?;
    }
    let first = fmt(directory.path(), names)?;
    let second = fmt(directory.path(), names)?;
    for (index, source) in sources.iter().enumerate() {
        let (Some(once), Some(twice)) = (first.texts.get(index), second.texts.get(index)) else {
            return Err("a file is missing".to_owned());
        };
        let refused = first.refused.contains(&index);
        let found = if refused && once != source {
            Some("rasp refused the file but changed it")
        } else if !refused && second.refused.contains(&index) {
            Some("rasp refuses its own output")
        } else if once != twice {
            Some("a second run changed the file again")
        } else if markers(source).any(|marker| !once.contains(marker)) {
            Some("a comment is gone")
        } else {
            None
        };
        if let Some(found) = found {
            let report = if first.refused.contains(&index) {
                &first.report
            } else {
                &second.report
            };
            return Ok(Some((
                index,
                format!("{found}\nsource {source:?}\nfirst  {once:?}\nsecond {twice:?}\n{report}"),
            )));
        }
    }
    Ok(None)
}

fn markers(source: &str) -> impl Iterator<Item = &str> {
    source.match_indices('k').filter_map(|(at, _)| {
        let in_closing_tag = source.get(..at)?.rsplit_once("</");
        if in_closing_tag.is_some_and(|(_, tag)| !tag.contains('>')) {
            return None;
        }
        let marker = source.get(at..at + 6)?;
        let digits = marker.strip_prefix('k')?.strip_suffix('k')?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then_some(marker)
    })
}

fn fuzz(language: &Language) {
    let seeds = language.seeds();
    assert!(!seeds.is_empty(), "no seeds for {}", language.extension);
    let names: Vec<String> = (0..BATCH)
        .map(|index| format!("f{index}x.{}", language.extension))
        .collect();
    let defaults = Config::default();
    let cases = std::env::var_os("PROPTEST_CASES").map_or(4, |_| defaults.cases);
    let config = Config {
        cases: cases.div_ceil(if language.extension == "sql" { 10 } else { 1 }),
        rng_seed: match defaults.rng_seed {
            RngSeed::Random => RngSeed::Fixed(1),
            fixed @ RngSeed::Fixed(_) => fixed,
        },
        failure_persistence: None,
        max_shrink_iters: 2000,
        ..defaults
    };
    let batch = proptest::collection::vec(case(), 1..=BATCH);
    let outcome = TestRunner::new(config).run(&batch, |cases| {
        let sources: Vec<String> = cases
            .iter()
            .map(|case| language.build(case, &seeds))
            .collect();
        match problem(&names[..sources.len()], &sources) {
            Ok(None) => Ok(()),
            Ok(Some((_, message))) | Err(message) => Err(TestCaseError::fail(message)),
        }
    });
    let Err(TestError::Fail(reason, cases)) = outcome else {
        outcome.unwrap_or_else(|error| panic!("{error}"));
        return;
    };
    let sources: Vec<String> = cases
        .iter()
        .map(|case| language.build(case, &seeds))
        .collect();
    let failing = sources
        .iter()
        .find(|source| failure(&names[0], source).is_some());
    let Some(source) = failing else {
        panic!("{reason}\nonly these files together: {sources:?}");
    };
    let (source, message) = smallest(&names[0], source);
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fuzz");
    std::fs::create_dir_all(&directory).unwrap_or_else(|error| panic!("{error}"));
    let path = directory.join(format!("found.{}", language.extension));
    std::fs::write(&path, source).unwrap_or_else(|error| panic!("{error}"));
    panic!(
        "{message}\nsaved as {}, keep it in {SAVED} once it is fixed",
        path.display()
    );
}

fn failure(name: &str, source: &str) -> Option<String> {
    problem(&[name.to_owned()], &[source.to_owned()])
        .map_or_else(Some, |found| found.map(|(_, message)| message))
}

fn smallest(name: &str, source: &str) -> (String, String) {
    let mut best = source.to_owned();
    let mut message = failure(name, source).unwrap_or_default();
    let splits: [fn(&str) -> Vec<&str>; 2] = [|text| text.split_inclusive('\n').collect(), tokens];
    for split in splits {
        let mut size = split(&best).len();
        while size > 0 {
            let mut start = 0;
            while start < split(&best).len() {
                let mut parts = split(&best);
                let end = parts.len().min(start + size);
                parts.drain(start..end).for_each(drop);
                let shorter = parts.concat();
                match failure(name, &shorter) {
                    Some(why) => (best, message) = (shorter, why),
                    None => start = end,
                }
            }
            size /= 2;
        }
    }
    (best, message)
}

macro_rules! languages {
    ($($name:ident $extension:literal ($open:literal $close:literal) ($left:literal $right:literal);)*) => {
        $(
            #[test]
            fn $name() {
                fuzz(&Language {
                    extension: $extension,
                    comment: ($open, $close),
                    nest: ($left, $right),
                });
            }
        )*
    };
}

languages! {
    markdown "md" ("<!-- " " -->") ("> " "");
    javascript "js" ("/* " " */") ("{" "}");
    typescript "ts" ("/* " " */") ("(" ")");
    tsx "tsx" ("/* " " */") ("(" ")");
    css "css" ("/* " " */") ("@media print{" "}");
    scss "scss" ("/* " " */") ("a{" "}");
    less "less" ("/* " " */") ("a{" "}");
    html "html" ("\n<!-- " " -->\n") ("<div>" "</div>");
    vue "vue" ("\n<!-- " " -->\n") ("<div>" "</div>");
    svelte "svelte" ("\n<!-- " " -->\n") ("<div>" "</div>");
    astro "astro" ("\n<!-- " " -->\n") ("<div>" "</div>");
    yaml "yaml" (" # " "\n") ("- " "");
    toml "toml" (" # " "\n") ("a = [\n" "]\n");
    json "json" ("" "") ("[" "]");
    python "py" ("  # " "\n") ("(" ")");
    notebook "ipynb" ("" "") ("[" "]");
    sql "sql" ("/* " " */") ("(" ")");
}

#[test]
fn saved_cases_stay_fixed() {
    let mut saved = Vec::new();
    collect(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(SAVED),
        &mut saved,
    );
    saved.sort();
    assert_ne!(saved, []);
    let (names, sources): (Vec<String>, Vec<String>) = saved
        .into_iter()
        .enumerate()
        .map(|(index, (path, source))| {
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            (format!("f{index}x.{extension}"), source)
        })
        .unzip();
    match problem(&names, &sources) {
        Ok(None) => {}
        Ok(Some((_, message))) | Err(message) => panic!("{message}"),
    }
}
