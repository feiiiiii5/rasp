#[cfg(feature = "css")]
mod css;
#[cfg(feature = "json")]
mod json;
#[cfg(feature = "markdown")]
mod markdown;
#[cfg(feature = "markup")]
mod markup;
#[cfg(feature = "python")]
mod python;
#[cfg(feature = "js")]
mod script;
#[cfg(feature = "toml-fmt")]
mod toml;
#[cfg(feature = "yaml")]
mod yaml;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use rayon::prelude::*;

use crate::config::{FmtConfig, FmtSection};
use crate::engine::{self, Request};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    #[cfg(feature = "python")]
    Python,
    #[cfg(feature = "js")]
    Script,
    #[cfg(feature = "json")]
    Json,
    #[cfg(feature = "markdown")]
    Markdown,
    #[cfg(feature = "css")]
    Css(CssSyntax),
    #[cfg(feature = "markup")]
    Markup(MarkupLang),
    #[cfg(feature = "yaml")]
    Yaml,
    #[cfg(feature = "toml-fmt")]
    Toml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CssSyntax {
    Css,
    Scss,
    Less,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkupLang {
    Html,
    Vue,
    Svelte,
    Astro,
}

pub(crate) fn extension(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.rsplit_once('.')
        .map_or_default(|(_, ext)| ext.to_ascii_lowercase())
}

impl Kind {
    pub(crate) fn detect(rel: &str) -> Option<Self> {
        Self::from_extension(&extension(rel))
    }

    pub(crate) fn from_extension(ext: &str) -> Option<Self> {
        let kind = match ext {
            #[cfg(feature = "python")]
            "py" | "pyi" => Self::Python,
            #[cfg(feature = "js")]
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" => Self::Script,
            #[cfg(feature = "json")]
            "json" | "jsonc" | "json5" => Self::Json,
            #[cfg(feature = "markdown")]
            "md" | "markdown" => Self::Markdown,
            #[cfg(feature = "css")]
            "css" => Self::Css(CssSyntax::Css),
            #[cfg(feature = "css")]
            "scss" => Self::Css(CssSyntax::Scss),
            #[cfg(feature = "css")]
            "less" => Self::Css(CssSyntax::Less),
            #[cfg(feature = "markup")]
            "html" | "htm" => Self::Markup(MarkupLang::Html),
            #[cfg(feature = "markup")]
            "vue" => Self::Markup(MarkupLang::Vue),
            #[cfg(feature = "markup")]
            "svelte" => Self::Markup(MarkupLang::Svelte),
            #[cfg(feature = "markup")]
            "astro" => Self::Markup(MarkupLang::Astro),
            #[cfg(feature = "yaml")]
            "yaml" | "yml" => Self::Yaml,
            #[cfg(feature = "toml-fmt")]
            "toml" => Self::Toml,
            _ => return None,
        };
        Some(kind)
    }

    const fn native(self) -> bool {
        match self {
            #[cfg(feature = "python")]
            Self::Python => false,
            _ => true,
        }
    }

    const fn section(self) -> FmtSection {
        match self {
            #[cfg(feature = "python")]
            Self::Python => FmtSection::Python,
            #[cfg(feature = "js")]
            Self::Script => FmtSection::JavaScript,
            #[cfg(feature = "json")]
            Self::Json => FmtSection::Json,
            #[cfg(feature = "markdown")]
            Self::Markdown => FmtSection::Markdown,
            #[cfg(feature = "css")]
            Self::Css(_) => FmtSection::Css,
            #[cfg(feature = "markup")]
            Self::Markup(_) => FmtSection::Html,
            #[cfg(feature = "yaml")]
            Self::Yaml => FmtSection::Yaml,
            #[cfg(feature = "toml-fmt")]
            Self::Toml => FmtSection::Toml,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Formatter<'a> {
    config: &'a FmtConfig,
    #[cfg(feature = "js")]
    script: script::Engine,
    #[cfg(feature = "json")]
    json: json::Engine,
    #[cfg(feature = "markdown")]
    markdown: markdown::Engine,
}

impl<'a> Formatter<'a> {
    pub(crate) fn new(config: &'a FmtConfig) -> Self {
        Self {
            config,
            #[cfg(feature = "js")]
            script: script::Engine::new(config.style(FmtSection::JavaScript)),
            #[cfg(feature = "json")]
            json: json::Engine::new(config.style(FmtSection::Json)),
            #[cfg(feature = "markdown")]
            markdown: markdown::Engine::new(config.style(FmtSection::Markdown)),
        }
    }

    pub(crate) fn format(&self, path: &Path, kind: Kind, text: &str) -> Result<String> {
        let style = self.config.style(kind.section());
        match kind {
            #[cfg(feature = "python")]
            Kind::Python => python::format(path, text, style),
            #[cfg(feature = "js")]
            Kind::Script => self.script.format(path, text),
            #[cfg(feature = "json")]
            Kind::Json => self.json.format(path, text),
            #[cfg(feature = "markdown")]
            Kind::Markdown => self
                .markdown
                .format(text, &|tag, code| self.embedded(tag, code)),
            #[cfg(feature = "css")]
            Kind::Css(syntax) => css::format(text, syntax, style),
            #[cfg(feature = "markup")]
            Kind::Markup(lang) => {
                markup::format(text, lang, style, &|ext, code| self.embedded(ext, code))
            }
            #[cfg(feature = "yaml")]
            Kind::Yaml => yaml::format(text, style),
            #[cfg(feature = "toml-fmt")]
            Kind::Toml => toml::format(text, style),
        }
    }

    #[cfg(any(feature = "markdown", feature = "markup"))]
    fn embedded(&self, ext: &str, code: &str) -> Option<String> {
        let ext = match ext {
            "javascript" => "js",
            "typescript" => "ts",
            "python" => "py",
            other => other,
        };
        let kind = Kind::from_extension(ext)?;
        let fake = format!("embedded.{ext}");
        self.format(Path::new(&fake), kind, code).ok()
    }
}

#[derive(Debug)]
pub(crate) struct Changed {
    pub(crate) path: String,
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

#[derive(Debug)]
pub(crate) struct Failed {
    pub(crate) path: String,
    pub(crate) message: String,
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) changed: Vec<Changed>,
    pub(crate) failed: Vec<Failed>,
    pub(crate) files: usize,
    pub(crate) duration: Duration,
}

enum FileOutcome {
    Clean,
    Changed(Changed),
    Failed(Failed),
}

pub(crate) fn line_changes(before: &str, after: &str) -> (usize, usize) {
    let diff = similar::TextDiff::from_lines(before, after);
    diff.iter_all_changes()
        .fold((0, 0), |(added, removed), change| match change.tag() {
            similar::ChangeTag::Insert => (added + 1, removed),
            similar::ChangeTag::Delete => (added, removed + 1),
            similar::ChangeTag::Equal => (added, removed),
        })
}

pub(crate) fn run(
    request: &Request<'_>,
    write: bool,
    progress: &(dyn Fn(usize) + Sync),
) -> Result<Report> {
    let started = Instant::now();
    let engines = Formatter::new(&request.config.fmt);
    let files: Vec<_> = engine::select_files(request)?
        .into_iter()
        .filter_map(|path| {
            let rel = engine::relative(request.root, &path);
            Kind::detect(&rel)
                .filter(|kind| kind.native())
                .map(|kind| (path, rel, kind))
        })
        .collect();
    let done = AtomicUsize::new(0);
    let outcomes: Vec<FileOutcome> = files
        .par_iter()
        .filter_map(|(path, rel, kind)| {
            let count = done.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_multiple_of(64) {
                progress(count);
            }
            let text = engine::read_source(path, rel)?;
            Some(match engines.format(path, *kind, &text) {
                Ok(formatted) if formatted == text => FileOutcome::Clean,
                Ok(formatted) => {
                    let (added, removed) = line_changes(&text, &formatted);
                    if write && let Err(error) = std::fs::write(path, &formatted) {
                        return Some(FileOutcome::Failed(Failed {
                            path: rel.clone(),
                            message: error.to_string(),
                        }));
                    }
                    FileOutcome::Changed(Changed {
                        path: rel.clone(),
                        added,
                        removed,
                    })
                }
                Err(error) => FileOutcome::Failed(Failed {
                    path: rel.clone(),
                    message: format!("{error:#}"),
                }),
            })
        })
        .collect();
    progress(files.len());
    let mut report = Report {
        files: files.len(),
        ..Report::default()
    };
    for outcome in outcomes {
        match outcome {
            FileOutcome::Clean => {}
            FileOutcome::Changed(changed) => report.changed.push(changed),
            FileOutcome::Failed(failed) => report.failed.push(failed),
        }
    }
    report.changed.sort_by(|a, b| a.path.cmp(&b.path));
    report.failed.sort_by(|a, b| a.path.cmp(&b.path));
    report.duration = started.elapsed();
    Ok(report)
}

#[cfg(test)]
mod tests;
