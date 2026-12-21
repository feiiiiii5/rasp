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
    pub(crate) terse: bool,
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

    pub(crate) fn print_terse(&self, paths: bool, errors: bool) -> Result<()> {
        let mut out = std::io::stdout().lock();
        let mut err = std::io::stderr().lock();
        for line in self.stdout.lines() {
            if line.trim().is_empty() || summary(line).is_some() {
                continue;
            }
            match unformatted(line) {
                Some(path) => {
                    if paths {
                        writeln!(out, "{path}")?;
                    }
                }
                None => {
                    if errors {
                        writeln!(err, "error: {line}")?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn unformatted(line: &str) -> Option<&str> {
    let (location, _) = line.split_once(": unformatted: ")?;
    let (location, _column) = location.rsplit_once(':')?;
    let (path, _line) = location.rsplit_once(':')?;
    Some(path)
}

fn sets_output_format(args: &[std::ffi::OsString]) -> bool {
    args.iter().any(|arg| {
        arg.to_str()
            .is_some_and(|text| text.starts_with("--output-format"))
    })
}

const WAIT: &str = "RASP_RUFF_WAIT";
const GO: &[u8] = b"go";

pub(crate) fn run_captured(
    invocation: &crate::python::Invocation,
    terse: bool,
) -> Result<Captured> {
    let (mut command, terse) = command(invocation, terse)?;
    let started = std::time::Instant::now();
    let output = command.output()?;
    Ok(captured(&output, started, terse))
}

pub(crate) struct Waiting {
    child: std::process::Child,
    terse: bool,
}

pub(crate) fn spawn_waiting(
    invocation: &crate::python::Invocation,
    terse: bool,
) -> Result<Waiting> {
    let (mut command, terse) = command(invocation, terse)?;
    _ = command
        .env(WAIT, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    Ok(Waiting {
        child: command.spawn()?,
        terse,
    })
}

impl Waiting {
    pub(crate) fn go(mut self) -> Result<Captured> {
        let started = std::time::Instant::now();
        if let Some(mut stdin) = self.child.stdin.take() {
            stdin.write_all(GO)?;
        }
        let output = self.child.wait_with_output()?;
        Ok(captured(&output, started, self.terse))
    }

    pub(crate) fn skip(mut self) {
        drop(self.child.stdin.take());
        drop(self.child.wait_with_output());
    }
}

pub(crate) fn wait_for_go() -> Result<bool> {
    if std::env::var_os(WAIT).is_none() {
        return Ok(true);
    }
    let mut signal = Vec::new();
    _ = std::io::Read::read_to_end(&mut std::io::stdin().lock(), &mut signal)?;
    Ok(signal == GO)
}

fn command(
    invocation: &crate::python::Invocation,
    terse: bool,
) -> Result<(std::process::Command, bool)> {
    let terse = terse && !sets_output_format(&invocation.user_args);
    let mut args = invocation.user_args.clone();
    if terse {
        args.retain(|arg| arg != "-q" && arg != "--quiet");
        args.insert(0, "concise".into());
        args.insert(0, "--output-format".into());
    }
    let mut command = crate::child::rasp()?;
    _ = command
        .arg("fmt")
        .args(&args)
        .env(CHILD, "1")
        .env(RUFF_ONLY, "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit());
    if terse {
        _ = command.env_remove("CLICOLOR_FORCE").env("NO_COLOR", "1");
    } else if crate::style::Style::stdout().color {
        _ = command.env("CLICOLOR_FORCE", "1");
    }
    Ok((command, terse))
}

fn captured(output: &std::process::Output, started: std::time::Instant, terse: bool) -> Captured {
    let stdout = crate::slash::tool_text(&String::from_utf8_lossy(&output.stdout)).into_owned();
    let tally = stdout.lines().rev().find_map(summary);
    Captured {
        code: output
            .status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(2),
        stdout,
        tally,
        duration: started.elapsed(),
        terse,
    }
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
