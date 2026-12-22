use std::path::Path;

use anyhow::{Result, bail};

use super::budget::{Baseline, aggregates, check_budgets, check_regressions};
use super::config::{Budgets, Scope, WebConfig};
use super::pages::{Page, PathGlobs};
use super::summary::{Report, changes};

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
            .filter(|(globs, _)| globs.matches(&page.path))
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
    for result in &report.results {
        if let Some(page) = planned.iter().find(|page| page.label == result.target) {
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
