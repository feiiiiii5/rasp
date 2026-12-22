mod commit_msg;
pub(crate) mod config;
pub(crate) mod git;
mod install;
mod migrate;
pub(crate) mod run;
mod unstaged;

pub(crate) use git::toplevel;

use std::process::ExitCode;

use anyhow::Result;
use clap::Subcommand;

use self::config::HookConfig;

#[derive(Debug, Subcommand)]
pub(crate) enum HooksCommand {
    #[command(about = "Write git hook scripts for every [hooks.<name>] table in rasp.toml")]
    Install {
        #[arg(long, help = "Back up and replace hooks that rasp did not write")]
        force: bool,
    },
    #[command(about = "Remove the git hook scripts rasp wrote and restore any backups")]
    Uninstall,
    #[command(about = "Run one hook now, the way git runs it")]
    Run {
        #[arg(
            long,
            help = "Use every tracked file instead of the files git would pass"
        )]
        all_files: bool,
        #[arg(help = "Hook name, like pre-commit or commit-msg")]
        hook: String,
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Arguments git passes to the hook"
        )]
        args: Vec<String>,
    },
    #[command(about = "List configured hooks and whether they are installed")]
    List {
        #[arg(long)]
        json: bool,
    },
    #[command(
        about = "Import hooks from .husky/, lefthook.yml, .pre-commit-config.yaml, simple-git-hooks and lint-staged"
    )]
    Migrate {
        #[arg(long, help = "Print the rasp.toml tables instead of writing them")]
        dry_run: bool,
        #[arg(long, help = "Delete the old configs and unset a husky core.hooksPath")]
        remove_sources: bool,
    },
}

pub(crate) fn command(command: HooksCommand) -> Result<ExitCode> {
    match command {
        HooksCommand::Install { force } => install::install(force),
        HooksCommand::Uninstall => install::uninstall(),
        HooksCommand::Run {
            all_files,
            hook,
            args,
        } => run::run(&run::Options {
            hook,
            args,
            all_files,
        }),
        HooksCommand::List { json } => install::list(json),
        HooksCommand::Migrate {
            dry_run,
            remove_sources,
        } => migrate::run(dry_run, remove_sources),
    }
}

fn config_summary(hook: &HookConfig) -> String {
    let mut parts = Vec::new();
    if hook
        .conventional
        .as_ref()
        .and_then(config::Conventional::rules)
        .is_some()
    {
        parts.push("conventional commits".to_owned());
    }
    if !hook.commands.is_empty() {
        parts.push(crate::style::plural(hook.commands.len(), "command"));
    }
    parts.join(", ")
}
