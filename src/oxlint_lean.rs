use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;

#[derive(Debug)]
pub(crate) struct Invocation {
    paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rejected;

impl Rejected {
    pub(crate) fn report(self) -> ExitCode {
        ExitCode::from(2)
    }
}

pub(crate) fn parse(_: &[OsString]) -> Result<Invocation, Rejected> {
    Err(Rejected)
}

impl Invocation {
    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub(crate) const fn standalone(&self) -> bool {
        false
    }

    pub(crate) fn replace_paths(&mut self, paths: Vec<PathBuf>) {
        self.paths = paths;
    }
}

pub(crate) const fn flag_takes_value(_: &str) -> Option<bool> {
    None
}

pub(crate) fn is_lintable(_: &Path) -> bool {
    false
}

pub(crate) fn run(_: Invocation) -> Result<u8> {
    Ok(0)
}
