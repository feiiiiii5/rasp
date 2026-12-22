use std::ffi::OsString;
use std::ops::Range;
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
pub(crate) struct Invocation {
    pub(crate) user_args: Vec<OsString>,
    pub(crate) files: Vec<PathBuf>,
    pub(crate) stdin: bool,
    pub(crate) range: Option<String>,
    pub(crate) standalone: bool,
}

pub(crate) struct Formattable {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) too_deep: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Blocks;

impl Blocks {
    pub(crate) fn format(
        &self,
        _: &Path,
        _: &str,
        _: impl FnOnce(&str, fn(&str) -> bool) -> Vec<Range<usize>>,
    ) -> Option<String> {
        None
    }

    pub(crate) fn key(&self, _: &Path) -> String {
        String::new()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Discovered {
    pub(crate) blocks: Blocks,
    pub(crate) others: Option<Others>,
}

#[derive(Debug)]
pub(crate) struct Others;

pub(crate) const fn discovered(_: &[OsString], _: &[String]) -> Result<Discovered> {
    Ok(Discovered {
        blocks: Blocks,
        others: None,
    })
}

pub(crate) const fn without_markdown(
    invocation: Invocation,
    _: &[String],
) -> Result<Invocation, clap::Error> {
    Ok(invocation)
}

pub(crate) const fn formattable(
    _: &Path,
    _: &[OsString],
    _: &[String],
    _: Option<Others>,
) -> Result<Formattable> {
    Ok(Formattable {
        files: Vec::new(),
        too_deep: Vec::new(),
    })
}

pub(crate) const fn flag_takes_value(_: &str) -> Option<bool> {
    None
}

pub(crate) fn is_python(_: &Path) -> bool {
    false
}

#[derive(Debug, Clone)]
pub(crate) struct Unreadable {
    pub(crate) holds_python: bool,
    never: std::convert::Infallible,
}

impl Unreadable {
    pub(crate) fn message(&self, _: &Path, _: &str) -> String {
        match self.never {}
    }

    pub(crate) fn covers(&self, _: &Path) -> bool {
        match self.never {}
    }
}

pub(crate) fn overrides(
    _: &Config,
    _: &Path,
    _: &[PathBuf],
    _: &[OsString],
) -> Result<(Vec<String>, Vec<Unreadable>)> {
    Ok((Vec::new(), Vec::new()))
}

pub(crate) fn parse(
    _: Mode,
    user_args: &[OsString],
    _: &[String],
) -> Result<Invocation, clap::Error> {
    Ok(Invocation {
        user_args: user_args.to_vec(),
        files: user_args
            .iter()
            .filter(|arg| !arg.to_string_lossy().starts_with('-'))
            .map(PathBuf::from)
            .collect(),
        stdin: false,
        range: None,
        standalone: false,
    })
}

pub(crate) fn run(_: Invocation) -> Result<u8> {
    Ok(0)
}

pub(crate) fn run_here(_: Invocation) -> Result<u8> {
    Ok(0)
}

impl Invocation {
    pub(crate) fn with_args(&self, user_args: &[OsString]) -> Result<Self, clap::Error> {
        Ok(Self {
            user_args: user_args.to_vec(),
            files: self.files.clone(),
            stdin: self.stdin,
            range: self.range.clone(),
            standalone: self.standalone,
        })
    }
}

pub(crate) fn explain(_: &str, _: &[OsString]) -> Result<ExitCode> {
    bail!("this build has no Python support")
}

#[derive(Debug)]
pub(crate) struct RuffCode {
    pub(crate) code: String,
    pub(crate) stable: usize,
    pub(crate) all: usize,
}

pub(crate) fn ruff_code(code: &str) -> Option<RuffCode> {
    Some(RuffCode {
        code: code.to_owned(),
        stable: 1,
        all: 1,
    })
}

pub(crate) const fn is_named(_: &Path, _: Mode) -> bool {
    false
}
