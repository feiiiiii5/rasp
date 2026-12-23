use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, bail};

use super::budget::{Baseline, aggregates, check_budgets, check_regressions};
use super::config::{Budgets, Scope, WebConfig};
use super::pages::{Page, PathGlobs};
use super::summary::{Report, changes};

fn site_path(page: &Page) -> Option<String> {
    let label = page
        .label
        .split_once("://")
        .map_or(page.label.as_str(), |(_, rest)| rest);
    (page.label != page.path).then(|| format!("/{label}"))
}

pub(crate) struct PageBudgets<'a> {
    base: &'a Budgets,
    patterns: Vec<(PathGlobs, &'a Budgets)>,
}

impl<'a> PageBudgets<'a> {
    pub(crate) fn new(web: &'a WebConfig) -> Result<Self> {
        let mut named: Vec<(&String, &Budgets)> = web.page_budgets.iter().collect();
        named.sort_by_key(|(pattern, _)| (pattern.len(), *pattern));
        Ok(Self {
            base: &web.budgets,
            patterns: named
                .into_iter()
                .map(|(pattern, budgets)| Ok((PathGlobs::new([pattern], "page-budgets")?, budgets)))
                .collect::<Result<_>>()?,
        })
    }

    pub(crate) fn of(&self, page: &Page) -> Budgets {
        let mut all = self
            .patterns
            .iter()
            .filter(|(globs, _)| {
                globs.matches(&page.path)
                    || site_path(page).is_some_and(|path| globs.matches(&path))
            })
            .fold(self.base.clone(), |all, (_, over)| all.overlaid(over));
        if let Some(own) = &page.budgets {
            all = all.overlaid(own);
        }
        all
    }
}

pub(crate) fn pages(
    report: &mut Report,
    planned: &[Page],
    web: &WebConfig,
    baseline: Option<&Baseline>,
) -> Result<()> {
    let budgets = PageBudgets::new(web)?;
    let planned: HashMap<&str, &Page> = planned
        .iter()
        .map(|page| (page.label.as_str(), page))
        .collect();
    for result in &report.results {
        if let Some(page) = planned.get(result.target.as_str()) {
            report
                .findings
                .extend(check_budgets(result.subject(), &budgets.of(page)));
        }
        if web.regression.levels.contains(&Scope::Page)
            && let Some(before) = baseline.and_then(|b| b.before(Scope::Page, &result.key()))
        {
            report
                .findings
                .extend(check_regressions(result.subject(), before, &web.regression));
        }
    }
    Ok(())
}

pub(crate) fn whole(
    report: &mut Report,
    web: &WebConfig,
    baseline: Option<&Baseline>,
) -> Result<()> {
    report.medians = aggregates(&report.results, web)?;
    for level in &report.medians {
        let budgets = match level.scope {
            Scope::Group => web.group_budgets.get(&level.target),
            _ => Some(&web.site_budgets),
        };
        if let Some(budgets) = budgets {
            report
                .findings
                .extend(check_budgets(level.subject(), budgets));
        }
        if web.regression.levels.contains(&level.scope)
            && let Some(before) = baseline.and_then(|b| b.before(level.scope, &level.key()))
        {
            report
                .findings
                .extend(check_regressions(level.subject(), before, &web.regression));
        }
    }
    report.changes = baseline.map(|baseline| changes(report, baseline));
    Ok(())
}

pub(crate) fn save_baseline(report: &Report, path: &Path) -> Result<()> {
    if !report.failed.is_empty() {
        bail!(
            "the baseline was not written, because {} could not be audited",
            crate::style::plural(report.failed.len(), "result")
        );
    }
    Baseline::new(&report.results, &report.medians, report.problem_counts()).save(path)
}

#[cfg(test)]
mod tests {
    use super::PageBudgets;
    use crate::audit::config::WebConfig;
    use crate::audit::pages::Page;

    fn page(label: &str, path: &str) -> Page {
        Page {
            label: label.to_owned(),
            url: String::new(),
            path: path.to_owned(),
            group: String::new(),
            file: None,
            site: 0,
            name: None,
            form_factors: Vec::new(),
            budgets: None,
        }
    }

    #[test]
    fn a_page_budget_names_a_path_or_one_of_several_sites() {
        let matches = |glob: &str, page: &Page| {
            let toml = format!("[page-budgets.\"{glob}\"]\nperformance = 0.5\n");
            let web: WebConfig = toml::from_str(&toml).unwrap();
            PageBudgets::new(&web).unwrap().of(page) != web.budgets
        };
        let alone = page("/pricing", "/pricing");
        assert!(matches("/pricing", &alone));
        assert!(!matches("/*/pricing", &alone), "a locale before the path");
        assert!(!matches("/*/*", &alone));
        let live = page("https://a.test/docs/x", "/docs/x");
        assert!(matches("/a.test/**", &live));
        assert!(matches("/docs/**", &live));
        assert!(!matches("/b.test/**", &live));
        assert!(matches("/dist/docs/**", &page("dist/docs/x", "/docs/x")));
    }
}
