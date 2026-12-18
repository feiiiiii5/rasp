use std::io::Write as _;

use anyhow::Result;

pub(crate) const CHILD: &str = "RASP_RUFF_CHILD";
const RUFF_ONLY: &str = "RASP_RUFF_ONLY";

pub(crate) fn ruff_only() -> bool {
    std::env::var_os(RUFF_ONLY).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Tally {
    pub(crate) changed: usize,
    pub(crate) unchanged: usize,
}

pub(crate) struct Captured {
    pub(crate) code: u8,
    pub(crate) stdout: String,
    pub(crate) tally: Option<Tally>,
    pub(crate) duration: std::time::Duration,
}

impl Captured {
    pub(crate) fn print(&self, without_summary: bool) -> Result<()> {
        let mut out = std::io::stdout().lock();
        for line in self.stdout.split_inclusive('\n') {
            if without_summary && summary(line.trim_end()).is_some() {
                continue;
            }
            out.write_all(line.as_bytes())?;
        }
        Ok(())
    }
}

pub(crate) fn run_captured(invocation: &crate::python::Invocation) -> Result<Captured> {
    let started = std::time::Instant::now();
    let mut command = std::process::Command::new(std::env::current_exe()?);
    _ = command
        .arg("fmt")
        .args(&invocation.user_args)
        .env(CHILD, "1")
        .env(RUFF_ONLY, "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit());
    if crate::style::Style::stdout().color {
        _ = command.env("CLICOLOR_FORCE", "1");
    }
    let output = command.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let tally = stdout.lines().rev().find_map(summary);
    Ok(Captured {
        code: output
            .status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(2),
        stdout,
        tally,
        duration: started.elapsed(),
    })
}

fn summary(line: &str) -> Option<Tally> {
    let mut tally = Tally::default();
    for part in line.split(", ") {
        let (count, rest) = part.split_once(' ')?;
        let count: usize = count.parse().ok()?;
        let phrase = rest
            .strip_prefix("files ")
            .or_else(|| rest.strip_prefix("file "))?;
        match phrase {
            "would be reformatted" | "reformatted" => tally.changed = count,
            "already formatted" | "left unchanged" => tally.unchanged = count,
            _ => return None,
        }
    }
    Some(tally)
}

#[cfg(test)]
mod summary_tests {
    use super::{Tally, summary};

    #[test]
    fn reads_every_summary_ruff_writes() {
        let tally = |changed, unchanged| Some(Tally { changed, unchanged });
        assert_eq!(
            summary("1 file would be reformatted, 2 files already formatted"),
            tally(1, 2)
        );
        assert_eq!(
            summary("3 files reformatted, 1 file left unchanged"),
            tally(3, 1)
        );
        assert_eq!(summary("2 files would be reformatted"), tally(2, 0));
        assert_eq!(summary("1 file reformatted"), tally(1, 0));
        assert_eq!(summary("4 files already formatted"), tally(0, 4));
        assert_eq!(summary("1 file left unchanged"), tally(0, 1));
    }

    #[test]
    fn ignores_lines_that_are_not_a_summary() {
        for line in [
            "",
            "[]",
            "unformatted: File would be reformatted",
            " --> ugly.py:1:6",
            "1 + x = {}",
            "2 files need formatting",
            "x files reformatted",
        ] {
            assert_eq!(summary(line), None, "{line}");
        }
    }
}
