use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::summary::{Report, join};
use crate::style::plural;

fn reports(path: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    if path.is_file() {
        found.push(path.to_path_buf());
        return Ok(());
    }
    let before = found.len();
    found.extend(
        ignore::WalkBuilder::new(path)
            .standard_filters(false)
            .sort_by_file_path(Path::cmp)
            .build()
            .filter_map(std::result::Result::ok)
            .map(ignore::DirEntry::into_path)
            .filter(|path| path.file_name().is_some_and(|name| name == "report.json")),
    );
    if found.len() == before {
        bail!(
            "{} has no report.json; pass the reports that rasp audit web --shard wrote with --report-dir",
            path.display()
        );
    }
    Ok(())
}

pub(crate) fn read(paths: &[PathBuf]) -> Result<Vec<Report>> {
    let mut files = Vec::new();
    for path in paths {
        reports(path, &mut files)?;
    }
    files
        .iter()
        .map(|file| {
            let text = crate::engine::read_text(file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            serde_json::from_str(&text)
                .with_context(|| format!("{} is not a report of rasp audit web", file.display()))
        })
        .collect()
}

fn check(shards: &[Report]) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut total = None;
    let first = shards.first();
    for report in shards {
        let Some(shard) = report.shard else {
            bail!(
                "one of the reports is not a shard; run rasp audit web with --shard 1/{}",
                shards.len().max(2)
            );
        };
        if *total.get_or_insert(shard.total) != shard.total {
            bail!("the reports come from runs with different numbers of shards");
        }
        if first.is_some_and(|first| first.plan != report.plan) {
            bail!(
                "shard {shard} audited another list of pages or used other settings than the first one; run every shard on the same build with the same options"
            );
        }
        if !seen.insert(shard.index) {
            bail!("shard {shard} is there twice");
        }
    }
    let total = total.unwrap_or(0);
    let missing: Vec<String> = (1..=total)
        .filter(|index| !seen.contains(index))
        .map(|index| format!("{index}/{total}"))
        .collect();
    if !missing.is_empty() {
        bail!(
            "{} missing: {}; was a job cancelled before it wrote its report?",
            plural(missing.len(), "shard"),
            missing.join(", ")
        );
    }
    Ok(())
}

pub(crate) fn merge(mut shards: Vec<Report>) -> Result<Report> {
    check(&shards)?;
    shards.sort_by_key(|report| report.shard);
    let mut merged = Report::default();
    let mut problems = Vec::new();
    for shard in shards {
        merged.lighthouse = merged.lighthouse.take().or(shard.lighthouse);
        merged.chrome = merged.chrome.take().or(shard.chrome);
        merged.baseline = merged.baseline.take().or(shard.baseline);
        merged.runs = shard.runs;
        merged.sites = shard.sites;
        merged.sitemaps = shard.sitemaps;
        merged.notes = shard.notes;
        merged.left_out = shard.left_out;
        merged.reused += shard.reused;
        merged.static_pages += shard.static_pages;
        merged.results.extend(shard.results);
        merged.failed.extend(shard.failed);
        merged.findings.extend(shard.findings);
        merged.static_findings.extend(shard.static_findings);
        problems.push(shard.problems);
    }
    merged.problems = join(problems);
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::merge;
    use crate::audit::budget::TargetResult;
    use crate::audit::pages::Shard;
    use crate::audit::problem::Place;
    use crate::audit::summary::{Cause, Report, Shared};

    fn shard(index: usize, total: usize, page: &str) -> Report {
        Report {
            plan: Some("same".to_owned()),
            shard: Some(Shard { index, total }),
            results: vec![TargetResult {
                target: page.to_owned(),
                ..TargetResult::default()
            }],
            problems: vec![Shared {
                audit: "image-alt".to_owned(),
                points: [(
                    "accessibility".to_owned(),
                    10.0 * f64::from(u8::try_from(index).unwrap()),
                )]
                .into(),
                results: 1,
                pages: vec![page.to_owned()],
                causes: vec![Cause {
                    place: Place {
                        selector: Some("body > img".to_owned()),
                        ..Place::default()
                    },
                    pages: 1,
                    elements: 2,
                    examples: vec![page.to_owned()],
                    source: None,
                }],
                ..Shared::default()
            }],
            ..Report::default()
        }
    }

    #[test]
    fn shards_join_into_one_report() {
        let merged = merge(vec![shard(2, 2, "/b"), shard(1, 2, "/a")]).unwrap();
        assert_eq!(merged.results.len(), 2);
        assert_eq!(merged.shard, None);
        assert_eq!(merged.problems.len(), 1, "one line per problem");
        let problem = &merged.problems[0];
        assert_eq!(problem.pages, ["/a", "/b"]);
        assert_eq!(problem.points["accessibility"], 15.0, "mean");
        assert_eq!(problem.causes.len(), 1);
        assert_eq!(problem.causes[0].pages, 2);
        assert_eq!(problem.causes[0].examples, ["/a", "/b"]);
    }

    #[test]
    fn missing_double_and_foreign_shards_are_refused() {
        let error = |shards| merge(shards).unwrap_err().to_string();
        let missing = error(vec![shard(1, 3, "/a"), shard(3, 3, "/c")]);
        assert!(missing.contains("1 shard missing: 2/3"), "{missing}");
        let twice = error(vec![shard(1, 2, "/a"), shard(1, 2, "/a")]);
        assert!(twice.contains("twice"), "{twice}");
        let mut other = shard(2, 2, "/b");
        other.plan = Some("other".to_owned());
        let foreign = error(vec![shard(1, 2, "/a"), other]);
        assert!(foreign.contains("another list of pages"), "{foreign}");
        let plain = error(vec![Report::default()]);
        assert!(plain.contains("not a shard"), "{plain}");
    }
}
