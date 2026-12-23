use std::ffi::OsString;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Termination};

use anyhow::Result;
use oxlint::cli::{
    CliRunResult, CliRunner, LintCommand, init_tracing, lint_command, skip_files_with,
    skip_folders_with,
};

mod config;

#[derive(Debug)]
pub(crate) struct Invocation {
    command: LintCommand,
    args: Vec<OsString>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Finished {
    Linted(u8),
    Broken,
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
        .map(|command| Invocation {
            command,
            args: args.to_vec(),
        })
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

    pub(crate) fn as_json(&self, args: &[OsString]) -> Result<Self> {
        let mut json = parse(args).map_err(|rejected| {
            anyhow::anyhow!("oxlint rejected its arguments: {:?}", rejected.0)
        })?;
        json.command.paths.clone_from(&self.command.paths);
        json.command
            .ignore_options
            .ignore_pattern
            .clone_from(&self.command.ignore_options.ignore_pattern);
        json.accept_no_files();
        Ok(json)
    }

    pub(crate) fn accept_no_files(&mut self) {
        self.command.misc_options.no_error_on_unmatched_pattern |=
            self.command.paths.iter().all(|path| path.exists());
    }

    pub(crate) fn args(&self) -> &[OsString] {
        &self.args
    }
}

pub(crate) fn is_lintable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| oxc_linter::loader::LINTABLE_EXTENSIONS.contains(&ext))
}

pub(crate) fn run(invocation: Invocation) -> Result<Finished> {
    let command = invocation.command;
    init_tracing();
    if command.lsp {
        tokio::runtime::Runtime::new()?.block_on(oxlint::lsp::run_lsp(None));
        return Ok(Finished::Linted(0));
    }
    command.handle_threads();
    let mut stdout = BufWriter::new(std::io::stdout());
    let mut stderr = BufWriter::new(std::io::stderr());
    let result = runner(command)
        .with_config_loader(Some(config::loader()))
        .run(&mut stdout, &mut stderr);
    stdout.flush()?;
    stderr.flush()?;
    Ok(finished(result))
}

const fn could_not_run(result: &CliRunResult) -> bool {
    matches!(
        result,
        CliRunResult::JsPluginWorkspaceSetupFailed
            | CliRunResult::InvalidOptionConfig
            | CliRunResult::InvalidOptionTsConfig
            | CliRunResult::InvalidOptionTypeCheckWithoutTypeAware
            | CliRunResult::InvalidOptionTypeCheckOnlyWithFix
            | CliRunResult::InvalidOptionTypeCheckOnlyWithSuppressionUpdate
            | CliRunResult::InvalidOptionSeverityWithoutFilter
            | CliRunResult::InvalidOptionSeverityWithoutPluginName
            | CliRunResult::InvalidOptionSeverityWithoutRuleName
            | CliRunResult::ConfigFileInitFailed
            | CliRunResult::TsGoLintError
    )
}

fn finished(result: CliRunResult) -> Finished {
    if could_not_run(&result) {
        _ = result.report();
        Finished::Broken
    } else {
        Finished::Linted(u8::from(result.report() != ExitCode::SUCCESS))
    }
}

pub(crate) fn run_into(invocation: Invocation, out: &mut Vec<u8>) -> Result<u8> {
    let command = invocation.command;
    init_tracing();
    crate::child::watch_signals();
    command.handle_threads();
    let mut stdout = Vec::new();
    let mut stderr = BufWriter::new(std::io::stderr());
    let result = runner(command)
        .with_config_loader(Some(config::loader()))
        .run(&mut stdout, &mut stderr);
    stderr.flush()?;
    if could_not_run(&result) {
        anyhow::bail!("oxlint failed: {}", String::from_utf8_lossy(&stdout).trim());
    }
    out.append(&mut stdout);
    Ok(u8::from(result.report() != ExitCode::SUCCESS))
}

fn runner(command: LintCommand) -> CliRunner {
    skip_files_with(crate::skipped::too_large);
    CliRunner::new(command, None)
}

pub(crate) fn skip_vendored() {
    skip_folders_with(crate::engine::is_vendored);
}

pub(crate) const VERSION: &str = oxlint::cli::VERSION;

pub(crate) fn plugin(name: &str) -> Option<&'static str> {
    let normalized = oxc_linter::normalize_plugin_name(name);
    let plugin = match normalized.as_ref() {
        "@next" | "@next/next" | "next" => oxc_linter::LintPlugins::NEXTJS,
        other => oxc_linter::LintPlugins::try_from(other).ok()?,
    };
    let shown: &'static str = plugin.into();
    (!shown.is_empty()).then_some(shown)
}

pub(crate) fn rule(name: &str) -> Option<(String, Option<&'static str>)> {
    let canonical = oxc_linter::normalize_rule_name(name);
    let found = oxc_linter::rules::RULES.iter().find(|rule| {
        let full = format!("{}/{}", rule.plugin_name(), rule.name());
        oxc_linter::normalize_rule_name(&full) == canonical
    })?;
    let plugin = match found.plugin_name() {
        "eslint" => None,
        other => plugin(other),
    };
    Some((canonical, plugin))
}

pub(crate) fn validate(config: &serde_json::Value) -> Result<()> {
    serde_json::from_value::<oxc_linter::Oxlintrc>(config.clone())
        .map(drop)
        .map_err(|error| anyhow::anyhow!("the generated .oxlintrc.json is invalid: {error}"))
}

pub(crate) fn capture(root: &Path, args: &[OsString]) -> Result<Vec<u8>> {
    let command = parse(args)
        .map_err(|rejected| anyhow::anyhow!("oxlint rejected its arguments: {:?}", rejected.0))?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    _ = runner(command.command)
        .with_cwd(root.to_path_buf())
        .run(&mut stdout, &mut stderr);
    if stdout.is_empty() && !stderr.is_empty() {
        anyhow::bail!("oxlint failed: {}", String::from_utf8_lossy(&stderr).trim());
    }
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_running_thread_pool_is_reused() {
        rayon::join(|| (), || ());
        super::parse(&[]).unwrap().command.handle_threads();
    }

    #[test]
    fn maps_eslint_names_to_oxlint() {
        assert_eq!(super::plugin("@typescript-eslint"), Some("typescript"));
        assert_eq!(super::plugin("react-hooks"), Some("react"));
        assert_eq!(super::plugin("eslint-plugin-jsx-a11y"), Some("jsx-a11y"));
        assert_eq!(super::plugin("@next/next"), Some("nextjs"));
        assert_eq!(super::plugin("local-rules"), None);
        assert_eq!(
            super::rule("no-debugger"),
            Some(("no-debugger".to_owned(), None))
        );
        assert_eq!(
            super::rule("@typescript-eslint/no-explicit-any"),
            Some(("typescript/no-explicit-any".to_owned(), Some("typescript")))
        );
        assert_eq!(super::rule("no-restricted-syntax"), None);
    }
}
