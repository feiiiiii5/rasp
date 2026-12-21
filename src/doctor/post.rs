use std::io::Write as _;
use std::path::Path;

use super::comment::{self, Links};
use super::report::{self, Finding, MARKER, Report};
use crate::github::{self, Annotation, PullRequest, Repo};

const COMMENT_LIMIT: usize = 65_000;
const COMMENT_CAP: usize = 50;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn server() -> String {
    env("GITHUB_SERVER_URL")
        .unwrap_or_else(|| "https://github.com".to_owned())
        .trim_end_matches('/')
        .to_owned()
}

fn run_url() -> Option<String> {
    Some(format!(
        "{}/{}/actions/runs/{}",
        server(),
        env("GITHUB_REPOSITORY")?,
        env("GITHUB_RUN_ID")?
    ))
}

fn prefix(workspace: Option<&Path>, root: &Path) -> String {
    let Some(workspace) = workspace.and_then(|path| path.canonicalize().ok()) else {
        return String::new();
    };
    let relative = root.strip_prefix(&workspace).map_or_else(
        |_| String::new(),
        |path| path.to_string_lossy().replace('\\', "/"),
    );
    if relative.is_empty() {
        relative
    } else {
        format!("{relative}/")
    }
}

fn links(repo: Option<&Repo>, root: &Path, cap: Option<usize>) -> Links {
    Links {
        blob: repo.and_then(|repo| {
            Some(format!(
                "{}/{}/blob/{}",
                server(),
                env("GITHUB_REPOSITORY")?,
                repo.head_sha()
            ))
        }),
        prefix: prefix(repo.and_then(Repo::workspace), root),
        more: cap.and_then(|_| run_url()),
        cap,
    }
}

fn body(report: &Report, links: &Links) -> String {
    if let Some(base) = &report.base {
        return comment::render(report, base, links);
    }
    let mut out = Vec::new();
    drop(report::markdown(&mut out, report));
    String::from_utf8_lossy(&out).into_owned()
}

fn append_summary(text: &str) {
    if let Err(error) = crate::output::append_step_summary(text) {
        say(&format!("cannot write the job summary: {error:#}"));
    }
}

fn say(message: &str) {
    drop(writeln!(std::io::stderr().lock(), "rasp doctor: {message}"));
}

fn posted(report: &Report) -> Vec<&Finding> {
    report
        .findings
        .iter()
        .filter(|finding| report.base.is_none() || finding.status == "new")
        .collect()
}

fn fall_back(report: &Report, reason: &str) {
    let mut out = std::io::stdout().lock();
    drop(crate::output::annotation(
        &mut out,
        "notice",
        "rasp doctor",
        reason,
    ));
    let diagnostics: Vec<_> = posted(report)
        .into_iter()
        .map(Finding::diagnostic)
        .collect();
    drop(crate::output::annotations(&mut out, &diagnostics));
}

pub(crate) fn github(report: &Report, root: &Path) {
    let repo = Repo::from_env();
    append_summary(&body(report, &links(repo.as_ref(), root, None)));
    let Some(repo) = repo else {
        fall_back(
            report,
            "no GitHub token, so no check run or pull request comment: set RASP_GITHUB_TOKEN or GITHUB_TOKEN; the job summary has the result",
        );
        return;
    };
    let pull = PullRequest::from_env();
    if pull.as_ref().is_some_and(|pull| pull.fork) {
        fall_back(
            report,
            "this pull request comes from a fork, whose token is read-only, so no check run or comment; the job summary has the result",
        );
        return;
    }
    let text = github::clip(
        &body(report, &links(Some(&repo), root, Some(COMMENT_CAP))),
        COMMENT_LIMIT,
    );
    let name = env("RASP_CHECK_NAME").unwrap_or_else(|| "rasp doctor".to_owned());
    let check = github::Check {
        name: &name,
        failed: !report.summary.gate.passed,
        title: comment::check_title(report),
        summary: &text,
        annotations: posted(report)
            .into_iter()
            .filter_map(|finding| {
                let path = github::repo_path(repo.workspace(), root, &finding.path)?;
                Annotation::new(path, &finding.diagnostic())
            })
            .collect(),
    };
    match github::publish(&repo, &check) {
        Ok(url) => say(&format!("check run {name}: {url}")),
        Err(error) => fall_back(
            report,
            &format!(
                "could not create the check run {name} ({error:#}); give the token checks: write"
            ),
        ),
    }
    if let Some(pull) = pull {
        match github::upsert_comment(&repo, pull.number, MARKER, &text) {
            Ok(url) => say(&format!("pull request comment: {url}")),
            Err(error) => {
                let mut out = std::io::stdout().lock();
                drop(crate::output::annotation(
                    &mut out,
                    "notice",
                    "rasp doctor",
                    &format!(
                        "could not post the pull request comment ({error:#}); give the token pull-requests: write"
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::prefix;
    use std::path::Path;

    #[test]
    fn links_point_from_the_repository_root() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(top.join("web")).unwrap();
        assert_eq!(prefix(Some(&top), &top.join("web")), "web/");
        assert_eq!(prefix(Some(&top), &top), "");
        assert_eq!(prefix(None, &top), "");
        assert_eq!(prefix(Some(Path::new("/no/such/place")), &top), "");
    }
}
