use std::ffi::OsString;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Termination};

use anyhow::Result;
use oxlint::cli::{CliRunner, LintCommand, init_tracing, lint_command};

mod config;

#[derive(Debug)]
pub(crate) struct Invocation {
    command: LintCommand,
}

#[derive(Debug)]
pub(crate) struct Rejected(bpaf::ParseFailure);

impl Rejected {
    pub(crate) fn report(self) -> ExitCode {
        self.0.print_message(100);
        let code = self.0.exit_code();
        ExitCode::from(u8::try_from(code).unwrap_or(2))
    }
}

pub(crate) fn parse(args: &[OsString]) -> Result<Invocation, Rejected> {
    lint_command()
        .run_inner(bpaf::Args::from(args).set_name("rasp lint"))
        .map(|command| Invocation { command })
        .map_err(Rejected)
}

pub(crate) fn flag_takes_value(flag: &str) -> Option<bool> {
    let parses = |args: &[&str]| {
        lint_command()
            .run_inner(bpaf::Args::from(args))
            .map(|command| command.paths)
    };
    if parses(&[flag]).is_ok() {
        return Some(false);
    }
    let probe = "rasp-flag-probe";
    parses(&[flag, probe]).map_or_else(
        |_| parses(&[flag, "1"]).is_ok().then_some(true),
        |paths| Some(!paths.iter().any(|path| path == Path::new(probe))),
    )
}

impl Invocation {
    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.command.paths
    }

    pub(crate) const fn standalone(&self) -> bool {
        let command = &self.command;
        command.list_rules
            || command.lsp
            || command.misc_options.print_config
            || command.basic_options.init
    }

    pub(crate) fn replace_paths(&mut self, paths: Vec<PathBuf>) {
        self.command.paths = paths;
    }
}

pub(crate) fn is_lintable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| oxc_linter::loader::LINTABLE_EXTENSIONS.contains(&ext))
}

pub(crate) fn run(invocation: Invocation) -> Result<u8> {
    let command = invocation.command;
    init_tracing();
    if command.lsp {
        tokio::runtime::Runtime::new()?.block_on(oxlint::lsp::run_lsp(None));
        return Ok(0);
    }
    command.handle_threads();
    let mut stdout = BufWriter::new(std::io::stdout());
    let mut stderr = BufWriter::new(std::io::stderr());
    let result = CliRunner::new(command, None)
        .with_config_loader(Some(config::loader()))
        .run(&mut stdout, &mut stderr);
    stdout.flush()?;
    stderr.flush()?;
    Ok(u8::from(result.report() != ExitCode::SUCCESS))
}
