use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Args;
use globset::{Glob, GlobSet, GlobSetBuilder};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::sinks::Bytes;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder};
use rayon::prelude::*;
use serde::Serialize;

use crate::engine::{self, relative};
use crate::style::{self, Style, plural};

#[derive(Debug, Args, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags map naturally to bools"
)]
pub(crate) struct GrepArgs {
    #[arg(help = "Regular expression to search for")]
    pattern: String,
    #[arg(help = "Files or directories to search, defaults to the current directory")]
    paths: Vec<PathBuf>,
    #[arg(short = 'i', long, help = "Match case insensitively")]
    ignore_case: bool,
    #[arg(short = 'F', long, help = "Treat the pattern as a literal string")]
    fixed_strings: bool,
    #[arg(short = 'w', long, help = "Only match whole words")]
    word_regexp: bool,
    #[arg(short = 'l', long, help = "Print only the paths of files with matches")]
    files_with_matches: bool,
    #[arg(
        short = 'c',
        long,
        help = "Print the number of matching lines per file"
    )]
    count: bool,
    #[arg(long, help = "Print matches as JSON")]
    json: bool,
    #[arg(long, help = "Search hidden files and directories")]
    hidden: bool,
    #[arg(
        short = 'g',
        long = "glob",
        value_name = "GLOB",
        help = "Only search files matching this glob"
    )]
    globs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) line: u64,
    pub(crate) column: usize,
    pub(crate) text: String,
    #[serde(skip)]
    pub(crate) ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Serialize)]
struct FileHits {
    path: String,
    matches: Vec<Hit>,
}

pub(crate) fn matcher(
    pattern: &str,
    ignore_case: bool,
    fixed: bool,
    word: bool,
) -> Result<RegexMatcher> {
    RegexMatcherBuilder::new()
        .case_insensitive(ignore_case)
        .fixed_strings(fixed)
        .word(word)
        .build(pattern)
        .with_context(|| format!("invalid pattern `{pattern}`"))
}

fn searcher() -> Searcher {
    SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::quit(0))
        .build()
}

pub(crate) fn search_file(
    searcher: &mut Searcher,
    matcher: &RegexMatcher,
    path: &Path,
) -> Vec<Hit> {
    let mut hits = Vec::new();
    let sink = Bytes(|line_number, line| {
        let mut ranges = Vec::new();
        drop(matcher.find_iter(line, |m| {
            ranges.push((m.start(), m.end()));
            true
        }));
        let text_end = line
            .iter()
            .rposition(|b| *b != b'\n' && *b != b'\r')
            .map_or(0, |i| i + 1);
        let text = String::from_utf8_lossy(line.get(..text_end).unwrap_or(line)).into_owned();
        let column = ranges.first().map_or(1, |r| r.0 + 1);
        ranges.retain(|r| r.0 < text.len());
        hits.push(Hit {
            line: line_number,
            column,
            text,
            ranges,
        });
        Ok(true)
    });
    drop(searcher.search_path(matcher, path, sink));
    hits
}

pub(crate) fn globset(globs: &[String]) -> Result<Option<GlobSet>> {
    if globs.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for glob in globs {
        _ = builder.add(Glob::new(glob).with_context(|| format!("invalid glob `{glob}`"))?);
    }
    Ok(Some(builder.build()?))
}

pub(crate) fn glob_matches(set: &GlobSet, rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    set.is_match(rel) || set.is_match(name)
}

pub(crate) fn starts(cwd: &Path, paths: &[PathBuf]) -> Vec<PathBuf> {
    if paths.is_empty() {
        vec![cwd.to_path_buf()]
    } else {
        paths.iter().map(|p| cwd.join(p)).collect()
    }
}

fn highlight(style: Style, hit: &Hit) -> String {
    if !style.color {
        return hit.text.clone();
    }
    let bytes = hit.text.as_bytes();
    let mut out = String::with_capacity(bytes.len() + 16);
    let mut at = 0;
    for &(start, end) in &hit.ranges {
        let end = end.min(bytes.len());
        if start < at || start >= end {
            continue;
        }
        out.push_str(&String::from_utf8_lossy(
            bytes.get(at..start).unwrap_or_default(),
        ));
        out.push_str(&style.paint(
            "1;31",
            &String::from_utf8_lossy(bytes.get(start..end).unwrap_or_default()),
        ));
        at = end;
    }
    out.push_str(&String::from_utf8_lossy(
        bytes.get(at..).unwrap_or_default(),
    ));
    out
}

pub(crate) fn run(args: &GrepArgs) -> Result<ExitCode> {
    let started = Instant::now();
    let cwd = std::env::current_dir()?;
    let matcher = matcher(
        &args.pattern,
        args.ignore_case,
        args.fixed_strings,
        args.word_regexp,
    )?;
    let filter = globset(&args.globs)?;
    let mut files: Vec<(PathBuf, String)> = engine::walk(&starts(&cwd, &args.paths), args.hidden)
        .into_iter()
        .filter(|e| !e.is_dir)
        .map(|e| {
            let rel = relative(&cwd, &e.path);
            (e.path, rel)
        })
        .filter(|(_, rel)| filter.as_ref().is_none_or(|set| glob_matches(set, rel)))
        .collect();
    files.sort_unstable_by(|a, b| a.1.cmp(&b.1));
    let searched = files.len();
    let results: Vec<FileHits> = files
        .par_iter()
        .map_init(searcher, |searcher, (path, rel)| FileHits {
            path: rel.clone(),
            matches: search_file(searcher, &matcher, path),
        })
        .filter(|f| !f.matches.is_empty())
        .collect();
    let mut out = std::io::stdout().lock();
    let style = Style::stdout();
    if args.json {
        serde_json::to_writer(&mut out, &results)?;
        writeln!(out)?;
    } else {
        for file in &results {
            if args.files_with_matches {
                writeln!(out, "{}", style.cyan(&file.path))?;
            } else if args.count {
                writeln!(out, "{}:{}", style.cyan(&file.path), file.matches.len())?;
            } else {
                for hit in &file.matches {
                    writeln!(
                        out,
                        "{}:{}:{}: {}",
                        style.cyan(&file.path),
                        style.green(&hit.line.to_string()),
                        hit.column,
                        highlight(style, hit)
                    )?;
                }
            }
        }
        let lines: usize = results.iter().map(|f| f.matches.len()).sum();
        let mut err = std::io::stderr().lock();
        let err_style = Style::detect(std::io::IsTerminal::is_terminal(&std::io::stderr()));
        writeln!(
            err,
            "{}",
            style::timing(
                err_style,
                &format!(
                    "Found {} in {}, searched {}",
                    plural(lines, "matching line"),
                    plural(results.len(), "file"),
                    plural(searched, "file")
                ),
                started.elapsed()
            )
        )?;
    }
    Ok(if results.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::{glob_matches, globset, matcher, search_file, searcher};

    #[test]
    fn finds_matches_with_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "alpha\nfoo Bar foo\nbarn\n").unwrap();
        let m = matcher("bar", true, false, true).unwrap();
        let hits = search_file(&mut searcher(), &m, &path);
        assert_eq!(hits.len(), 1, "word match skips barn");
        assert_eq!(
            hits.first().map(|h| (h.line, h.column)),
            Some((2, 5)),
            "position"
        );
        let fixed = matcher("a.p", false, true, false).unwrap();
        assert!(
            search_file(&mut searcher(), &fixed, &path).is_empty(),
            "fixed string"
        );
    }

    #[test]
    fn globs_match_name_or_path() {
        let set = globset(&["*.rs".to_owned()]).unwrap().unwrap();
        assert!(glob_matches(&set, "src/main.rs"), "name match");
        assert!(!glob_matches(&set, "src/main.ts"), "no match");
    }
}
