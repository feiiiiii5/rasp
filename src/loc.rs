use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::Result;
use clap::Args;
use rayon::prelude::*;
use serde::Serialize;

use crate::comments::{self, Comment};
use crate::config;
use crate::engine::{self, relative};
use crate::grep::starts;
use crate::lang::Lang;
use crate::style::{self, Style, plural, thousands};

#[derive(Debug, Args, Clone)]
pub(crate) struct LocArgs {
    #[arg(help = "Files or directories to count, defaults to the current directory")]
    paths: Vec<PathBuf>,
    #[arg(long, help = "Print the counts as JSON")]
    json: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Counts {
    pub(crate) files: usize,
    pub(crate) lines: usize,
    pub(crate) code: usize,
    pub(crate) comments: usize,
    pub(crate) blanks: usize,
}

impl Counts {
    const fn add(&mut self, other: Self) {
        self.files += other.files;
        self.lines += other.lines;
        self.code += other.code;
        self.comments += other.comments;
        self.blanks += other.blanks;
    }
}

pub(crate) fn count(text: &str, found: &[Comment]) -> Counts {
    let mut counts = Counts {
        files: 1,
        ..Counts::default()
    };
    let mut next = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let mut has_code = false;
        let mut has_comment = false;
        for (i, byte) in line.bytes().enumerate() {
            if byte.is_ascii_whitespace() {
                continue;
            }
            let at = offset + i;
            while found.get(next).is_some_and(|c| c.end <= at) {
                next += 1;
            }
            if found.get(next).is_some_and(|c| c.start <= at) {
                has_comment = true;
            } else {
                has_code = true;
                break;
            }
        }
        offset += line.len();
        counts.lines += 1;
        if has_code {
            counts.code += 1;
        } else if has_comment {
            counts.comments += 1;
        } else {
            counts.blanks += 1;
        }
    }
    counts
}

fn count_file(lang: Lang, path: &std::path::Path) -> Option<Counts> {
    let bytes = std::fs::read(path).ok()?;
    if memchr::memchr(0, &bytes).is_some() {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let found = comments::find(&text, lang.comment_style(), lang == Lang::Rust);
    Some(count(&text, &found))
}

fn lang_name(lang: Lang) -> String {
    format!("{lang:?}")
}

pub(crate) fn run(args: &LocArgs) -> Result<ExitCode> {
    let started = Instant::now();
    let cwd = std::env::current_dir()?;
    let loaded = config::load(&cwd, None)?;
    let excludes = config::globset(&loaded.config.files.exclude)?;
    let files: Vec<(Lang, PathBuf)> = engine::walk(&starts(&cwd, &args.paths), true)
        .into_iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let rel = relative(&cwd, &e.path);
            let lang = Lang::detect(&rel);
            (lang != Lang::Text && !excludes.is_match(&rel)).then_some((lang, e.path))
        })
        .collect();
    let per_file: Vec<(Lang, Counts)> = files
        .par_iter()
        .filter_map(|(lang, path)| count_file(*lang, path).map(|c| (*lang, c)))
        .collect();
    let mut by_lang: BTreeMap<String, Counts> = BTreeMap::new();
    let mut total = Counts::default();
    for (lang, counts) in per_file {
        by_lang.entry(lang_name(lang)).or_default().add(counts);
        total.add(counts);
    }
    let mut rows: Vec<(String, Counts)> = by_lang.into_iter().collect();
    rows.sort_by(|a, b| b.1.code.cmp(&a.1.code).then_with(|| a.0.cmp(&b.0)));
    let mut out = std::io::stdout().lock();
    if args.json {
        let languages: BTreeMap<&str, Counts> =
            rows.iter().map(|(n, c)| (n.as_str(), *c)).collect();
        serde_json::to_writer_pretty(
            &mut out,
            &serde_json::json!({ "languages": languages, "total": total }),
        )?;
        writeln!(out)?;
        return Ok(ExitCode::SUCCESS);
    }
    let style = Style::stdout();
    let header = format!(
        "{:<14}{:>10}{:>12}{:>12}{:>12}{:>12}",
        "Language", "Files", "Lines", "Code", "Comments", "Blanks"
    );
    let rule = "-".repeat(header.len());
    writeln!(out, "{}\n{}", style.bold(&header), style.dim(&rule))?;
    let line = |name: &str, c: &Counts| {
        format!(
            "{:<14}{:>10}{:>12}{:>12}{:>12}{:>12}",
            name,
            thousands(c.files),
            thousands(c.lines),
            thousands(c.code),
            thousands(c.comments),
            thousands(c.blanks)
        )
    };
    for (name, counts) in &rows {
        writeln!(out, "{}", line(name, counts))?;
    }
    writeln!(
        out,
        "{}\n{}",
        style.dim(&rule),
        style.bold(&line("Total", &total))
    )?;
    writeln!(
        out,
        "{}",
        style::timing(
            style,
            &format!("Counted {}", plural(total.files, "file")),
            started.elapsed()
        )
    )?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::count;
    use crate::comments;
    use crate::lang::CommentStyle;

    #[test]
    fn splits_code_comments_and_blanks() {
        let text = "// head\nfn main() {}\n\n/* a\n   b */\nlet x = 1; // tail\n";
        let found = comments::find(text, CommentStyle::CLike, true);
        let c = count(text, &found);
        assert_eq!(
            (c.lines, c.code, c.comments, c.blanks),
            (6, 2, 3, 1),
            "line classes"
        );
    }

    #[test]
    fn hash_comments() {
        let text = "# a\nx = 1\n   \n";
        let found = comments::find(text, CommentStyle::HashPython, false);
        let c = count(text, &found);
        assert_eq!((c.code, c.comments, c.blanks), (1, 1, 1), "python");
    }
}
