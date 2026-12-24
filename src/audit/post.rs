use std::path::Path;

use super::report::{COMMENT, markdown_with, summary_line};
use super::run::progress;
use super::summary::{Report, alike_static};
use crate::github::{self, Annotation, PullRequest, Repo};

const MARKER: &str = "<!-- rasp-audit -->";
const LIMIT: usize = 65_000;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn say(message: &str) {
    progress(&format!("rasp audit: {message}"));
}

fn notice(message: &str) {
    drop(crate::output::annotation(
        &mut std::io::stdout().lock(),
        "notice",
        "rasp audit",
        message,
    ));
}

fn run_link() -> Option<String> {
    let server = env("GITHUB_SERVER_URL").unwrap_or_else(|| "https://github.com".to_owned());
    Some(format!(
        "[Full report]({}/{}/actions/runs/{})\n",
        server.trim_end_matches('/'),
        env("GITHUB_REPOSITORY")?,
        env("GITHUB_RUN_ID")?
    ))
}

fn pull(repo: &Repo) -> Option<PullRequest> {
    PullRequest::from_env().or_else(|| {
        (env("GITHUB_EVENT_NAME").as_deref() == Some("deployment_status"))
            .then(|| github::pull_of_commit(repo))
            .and_then(|found| {
                found
                    .inspect_err(|error| {
                        say(&format!(
                            "cannot look up the pull request of this deployment: {error:#}"
                        ));
                    })
                    .ok()
                    .flatten()
            })
    })
}

pub(crate) fn github(report: &Report, root: &Path) {
    let Some(repo) = Repo::from_env() else {
        notice(
            "no GitHub token, so no check run or pull request comment: set RASP_GITHUB_TOKEN or GITHUB_TOKEN; the job summary has the result",
        );
        return;
    };
    let pull = pull(&repo);
    if pull.as_ref().is_some_and(|pull| pull.fork) {
        notice(
            "this pull request comes from a fork, whose token is read-only, so no check run or comment; the job summary has the result",
        );
        return;
    }
    let text = github::clip(
        &format!(
            "{MARKER}\n{}{}",
            markdown_with(report, COMMENT),
            run_link().unwrap_or_default()
        ),
        LIMIT,
    );
    let name = env("RASP_CHECK_NAME").unwrap_or_else(|| "rasp audit".to_owned());
    let check = github::Check {
        name: &name,
        failed: !report.passed,
        title: summary_line(report),
        summary: &text,
        annotations: alike_static(&report.static_findings)
            .iter()
            .filter_map(|found| {
                let path = github::repo_path(repo.workspace(), root, &found.first.path)?;
                Annotation::new(path, found.first)
            })
            .collect(),
    };
    match github::publish(&repo, &check) {
        Ok(url) => say(&format!("check run {name}: {url}")),
        Err(error) => notice(&format!(
            "could not create the check run {name} ({error:#}); give the token checks: write"
        )),
    }
    if let Some(pull) = pull {
        match github::upsert_comment(&repo, pull.number, MARKER, &text) {
            Ok(url) => say(&format!("pull request comment: {url}")),
            Err(error) => notice(&format!(
                "could not post the pull request comment ({error:#}); give the token pull-requests: write"
            )),
        }
    }
}
