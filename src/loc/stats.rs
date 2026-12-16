use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::language::Lang;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CodeStats {
    pub(crate) blanks: usize,
    pub(crate) code: usize,
    pub(crate) comments: usize,
    pub(crate) blobs: BTreeMap<Lang, Self>,
}

impl CodeStats {
    pub(crate) const fn lines(&self) -> usize {
        self.blanks + self.code + self.comments
    }

    pub(crate) fn summarise(&self) -> Self {
        let mut summary = Self {
            blanks: self.blanks,
            code: self.code,
            comments: self.comments,
            blobs: BTreeMap::new(),
        };
        for stats in self.blobs.values() {
            let child = stats.summarise();
            summary.blanks += child.blanks;
            summary.comments += child.comments;
            summary.code += child.code;
        }
        summary
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.blanks += other.blanks;
        self.code += other.code;
        self.comments += other.comments;
        for (lang, stats) in &other.blobs {
            self.blobs.entry(*lang).or_default().add(stats);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Report {
    pub(crate) stats: CodeStats,
    pub(crate) name: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Language {
    pub(crate) blanks: usize,
    pub(crate) code: usize,
    pub(crate) comments: usize,
    pub(crate) reports: Vec<Report>,
    pub(crate) children: BTreeMap<Lang, Vec<Report>>,
    pub(crate) inaccurate: bool,
}

impl Language {
    pub(crate) const fn lines(&self) -> usize {
        self.blanks + self.code + self.comments
    }

    pub(crate) fn add_report(&mut self, report: Report) {
        for (lang, stats) in &report.stats.blobs {
            self.children.entry(*lang).or_default().push(Report {
                stats: stats.clone(),
                name: report.name.clone(),
            });
        }
        self.reports.push(report);
    }

    pub(crate) fn summarise(&self) -> Self {
        let mut summary = self.clone();
        for reports in self.children.values() {
            for stats in reports.iter().map(|r| r.stats.summarise()) {
                summary.comments += stats.comments;
                summary.code += stats.code;
                summary.blanks += stats.blanks;
            }
        }
        summary
    }

    pub(crate) fn total(&mut self) {
        self.blanks = self.reports.iter().map(|r| r.stats.blanks).sum();
        self.code = self.reports.iter().map(|r| r.stats.code).sum();
        self.comments = self.reports.iter().map(|r| r.stats.comments).sum();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.code == 0 && self.comments == 0 && self.blanks == 0 && self.children.is_empty()
    }

    pub(crate) fn merge(&mut self, mut other: Self) {
        self.comments += other.comments;
        self.blanks += other.blanks;
        self.code += other.code;
        self.reports.append(&mut other.reports);
        for (lang, mut reports) in std::mem::take(&mut other.children) {
            self.children.entry(lang).or_default().append(&mut reports);
        }
        self.inaccurate |= other.inaccurate;
    }
}

pub(crate) type Languages = BTreeMap<Lang, Language>;

pub(crate) fn grand_total(languages: &Languages) -> Language {
    let mut total = Language::default();
    for (lang, language) in languages {
        let summary = language.summarise();
        total.comments += summary.comments;
        total.blanks += summary.blanks;
        total.code += summary.code;
        total.inaccurate |= summary.inaccurate;
        drop(total.children.insert(*lang, summary.reports));
    }
    total
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Output {
    #[serde(flatten)]
    pub(crate) languages: Languages,
    #[serde(rename = "Total")]
    pub(crate) total: Language,
}
