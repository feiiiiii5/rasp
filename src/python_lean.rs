use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Result, bail};

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Check,
    Format,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag mirrors an independent ruff option"
)]
pub(crate) struct Invocation {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) stdin: bool,
    pub(crate) machine_output: bool,
    pub(crate) fix: bool,
    pub(crate) check: bool,
    pub(crate) diff: bool,
    pub(crate) range: Option<String>,
    pub(crate) quiet: bool,
}

pub(crate) fn is_python(_: &Path) -> bool {
    false
}

pub(crate) fn overrides(_: &Config) -> Vec<String> {
    Vec::new()
}

pub(crate) fn parse(
    _: Mode,
    user_args: &[OsString],
    _: &[String],
) -> Result<Invocation, clap::Error> {
    let flag = |name: &str| user_args.iter().any(|arg| arg == name);
    Ok(Invocation {
        files: user_args
            .iter()
            .filter(|arg| !arg.to_string_lossy().starts_with('-'))
            .map(PathBuf::from)
            .collect(),
        stdin: false,
        machine_output: false,
        fix: flag("--fix"),
        check: flag("--check"),
        diff: false,
        range: None,
        quiet: flag("--quiet") || flag("-q"),
    })
}

pub(crate) fn run(_: Invocation) -> Result<u8> {
    Ok(0)
}

pub(crate) fn explain(_: &str, _: &[OsString]) -> Result<ExitCode> {
    bail!("this build has no Python support")
}
