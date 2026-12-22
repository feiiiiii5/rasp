use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Provider {
    Github,
}

fn action_ref() -> String {
    format!("v{}", env!("CARGO_PKG_VERSION"))
}

pub(crate) fn workflow(pipeline: &str, reusable: bool) -> String {
    let version = action_ref();
    let header = "name: rasp\n\non:\n  pull_request:\n  push:\n    branches: [main]\n\npermissions:\n  contents: read\n\n";
    if reusable {
        return format!(
            "{header}jobs:\n  rasp:\n    uses: pulkitxm/rasp/.github/workflows/rasp.yml@{version}\n    with:\n      pipeline: {pipeline}\n      version: {version}\n"
        );
    }
    format!(
        "{header}jobs:\n  rasp:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v5\n        with:\n          fetch-depth: 0\n      - uses: pulkitxm/rasp@{version}\n        with:\n          version: {version}\n          pipeline: {pipeline}\n"
    )
}

pub(crate) fn run(
    root: &Path,
    provider: Provider,
    pipeline: &str,
    reusable: bool,
    force: bool,
) -> Result<ExitCode> {
    match provider {
        Provider::Github => {
            let dir = root.join(".github").join("workflows");
            let path = dir.join("rasp.yml");
            if path.exists() && !force {
                bail!(
                    "{} already exists; pass --force to replace it",
                    path.display()
                );
            }
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
            crate::write::replace(&path, workflow(pipeline, reusable))
                .with_context(|| format!("cannot write {}", path.display()))?;
            let mut out = std::io::stdout().lock();
            crate::footer::say("Wrote .github/workflows/rasp.yml");
            writeln!(
                out,
                ".github/workflows/rasp.yml: runs `rasp run {pipeline}` on pull requests and pushes to main{}",
                if reusable {
                    " through the reusable workflow"
                } else {
                    ""
                }
            )?;
            let gitignore = root.join(".gitignore");
            let existing = std::fs::read_to_string(&gitignore).unwrap_or_default();
            if !existing.lines().any(|line| {
                matches!(
                    line.trim(),
                    ".rasp" | ".rasp/" | ".rasp/cache" | ".rasp/cache/"
                )
            }) {
                let mut text = existing;
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(".rasp/cache/\n");
                crate::write::replace(&gitignore, text)?;
                writeln!(out, ".gitignore: added .rasp/cache/")?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
