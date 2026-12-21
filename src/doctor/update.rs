use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Result, bail};

use super::lock::{self, Lock};
use super::pack::{Loaded, Mode, Resolver, Source};
use super::store::{self, Store};
use crate::diagnostic::Severity;
use crate::style::plural;

#[derive(Debug, clap::Args)]
pub(crate) struct UpdateArgs {
    #[arg(
        long,
        help = "Only report: exit 1 when the lock would change, and write nothing"
    )]
    check: bool,
    #[arg(
        long,
        value_name = "PATH",
        help = "Use this rasp.toml instead of searching for one"
    )]
    config: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ListArgs {
    #[arg(
        long,
        value_name = "PATH",
        help = "Use this rasp.toml instead of searching for one"
    )]
    config: Option<PathBuf>,
}

pub(super) struct Project {
    pub(super) root: PathBuf,
    pub(super) config: crate::config::Config,
    pub(super) specs: Vec<super::config::PackEntry>,
}

pub(super) fn project(config: Option<&Path>) -> Result<Project> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let loaded = crate::config::load(&cwd, config)?;
    let root = loaded.root.canonicalize().unwrap_or(loaded.root);
    let specs = super::specs(&[], &loaded.config.doctor);
    Ok(Project {
        root,
        config: loaded.config,
        specs,
    })
}

pub(crate) fn run_packs(
    root: &Path,
    specs: &[super::config::PackEntry],
    locked: bool,
) -> Result<Vec<Loaded>> {
    let locked = locked || crate::style::in_ci();
    let lock = lock::read(root)?;
    if locked && lock.is_none() {
        bail!(
            "rasp doctor needs {} in CI and with --locked; run rasp doctor update and commit it",
            lock::PATH
        );
    }
    let store = Store::new().ok();
    Resolver::with(
        root,
        Mode::Run {
            lock: lock.as_ref(),
            locked,
        },
        store.as_ref(),
    )?
    .resolve(specs)
}

pub(super) const fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Off => "off",
        Severity::Warn => "warn",
        Severity::Error => "error",
    }
}

fn pack_changes(before: &[Loaded], after: &[Loaded]) -> Vec<String> {
    let versions = |packs: &[Loaded]| -> BTreeMap<String, String> {
        packs
            .iter()
            .map(|loaded| (loaded.pack.name.clone(), loaded.pack.version.to_string()))
            .collect()
    };
    let (old, new) = (versions(before), versions(after));
    let mut lines = Vec::new();
    for (name, version) in &new {
        match old.get(name) {
            None => lines.push(format!("  + {name} {version}")),
            Some(was) if was != version => lines.push(format!("  {name} {was} -> {version}")),
            Some(_) => {}
        }
    }
    for (name, version) in &old {
        if !new.contains_key(name) {
            lines.push(format!("  - {name} {version}"));
        }
    }
    lines
}

fn rule_changes(
    before: &BTreeMap<String, Severity>,
    after: &BTreeMap<String, Severity>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (rule, now) in after {
        match before.get(rule) {
            None => lines.push(format!("  + {rule} {}", level(*now))),
            Some(was) if was != now => {
                lines.push(format!("  ~ {rule} {} -> {}", level(*was), level(*now)));
            }
            Some(_) => {}
        }
    }
    for (rule, was) in before {
        if !after.contains_key(rule) {
            lines.push(format!("  - {rule} {}", level(*was)));
        }
    }
    lines
}

fn score(project: &Project, packs: &[Loaded]) -> Result<u8> {
    let paths = [project.root.clone()];
    Ok(super::evaluate(
        &project.root,
        &paths,
        &super::effective(&project.root, packs, &project.config),
        &project.config,
    )?
    .scored
    .score)
}

pub(crate) fn update(args: &UpdateArgs) -> Result<ExitCode> {
    let project = project(args.config.as_deref())?;
    for entry in &project.specs {
        drop(super::remote::token(entry.spec(), entry.options())?);
    }
    let old = lock::read(&project.root)?;
    let store = Store::new()?;
    let mut current = project.specs.clone();
    for entry in old.iter().flat_map(|old| &old.packs) {
        if !current.iter().any(|known| known.spec() == entry.spec) {
            current.push(super::config::PackEntry::Spec(entry.spec.clone()));
        }
    }
    let before = Resolver::with(
        &project.root,
        Mode::Run {
            lock: old.as_ref(),
            locked: false,
        },
        Some(&store),
    )
    .and_then(|resolver| resolver.pinned_only().resolve(&current))
    .unwrap_or_else(|error| {
        store::warn(&format!("cannot load the current packs: {error:#}"));
        Vec::new()
    });
    let index = store.refresh()?;
    let after = Resolver::with(&project.root, Mode::Update { index: &index }, Some(&store))?
        .resolution(&project.specs)?;
    let new = Lock::new(after.locks);
    let changed = old.as_ref() != Some(&new);
    if index.expired(jiff::Timestamp::now()) {
        store::warn(&format!(
            "the pack index expired at {}; keeping the locked packs",
            index.expires
        ));
        if changed {
            bail!(
                "the pack index expired at {}, so rasp doctor update will not move {}",
                index.expires,
                lock::PATH
            );
        }
    }
    let mut out = std::io::stdout().lock();
    if !changed {
        writeln!(out, "The packs in {} are up to date", lock::PATH)?;
        crate::footer::say(format!("Checked {}", plural(new.packs.len(), "pack")));
        return Ok(ExitCode::SUCCESS);
    }
    let packs = pack_changes(&before, &after.packs);
    if !packs.is_empty() {
        writeln!(out, "Packs:")?;
        for line in packs {
            writeln!(out, "{line}")?;
        }
    }
    let rules = rule_changes(
        &super::effective(&project.root, &before, &project.config).levels(),
        &super::effective(&project.root, &after.packs, &project.config).levels(),
    );
    if !rules.is_empty() {
        writeln!(out, "Rules:")?;
        for line in rules {
            writeln!(out, "{line}")?;
        }
    }
    if args.check {
        writeln!(out, "rasp doctor update would change {}", lock::PATH)?;
        return Ok(ExitCode::from(1));
    }
    let (was, now) = (score(&project, &before)?, score(&project, &after.packs)?);
    writeln!(out, "Score {was} -> {now}")?;
    lock::write(&project.root, &new)?;
    writeln!(out, "Wrote {}", lock::PATH)?;
    crate::footer::say(format!("Locked {}", plural(new.packs.len(), "pack")));
    Ok(ExitCode::SUCCESS)
}

pub(super) fn trust(signer: Option<&str>, pinned: bool) -> String {
    let pin = if pinned {
        "pinned by hash"
    } else {
        "not pinned yet"
    };
    match signer {
        Some(signer) if signer.starts_with("ed25519:") => format!("signed by {signer}, {pin}"),
        _ => format!("unsigned, {pin}"),
    }
}

pub(crate) fn list(args: &ListArgs) -> Result<ExitCode> {
    let project = project(args.config.as_deref())?;
    let lock = lock::read(&project.root)?;
    let store = Store::new().ok();
    let resolution = Resolver::with(
        &project.root,
        Mode::Run {
            lock: lock.as_ref(),
            locked: false,
        },
        store.as_ref(),
    )?
    .resolution(&project.specs)?;
    let signers: BTreeMap<&str, &str> = resolution
        .locks
        .iter()
        .map(|locked| (locked.name.as_str(), locked.signer.as_str()))
        .collect();
    let rows: Vec<(String, String, String)> = resolution
        .packs
        .iter()
        .map(|loaded| {
            let source = match &loaded.source {
                Source::Locked => format!(
                    "locked, signed by {}",
                    signers.get(loaded.pack.name.as_str()).unwrap_or(&"?")
                ),
                Source::BuiltIn => "built into rasp".to_owned(),
                Source::Cache => "pack cache".to_owned(),
                Source::Index => "index".to_owned(),
                Source::Local(spec) => spec.clone(),
                Source::Url(url) => {
                    let signer = signers.get(loaded.pack.name.as_str()).copied();
                    let pinned = lock.as_ref().is_some_and(|lock| lock.find(url).is_some());
                    format!("{url}, {}", trust(signer, pinned))
                }
            };
            (
                loaded.pack.name.clone(),
                loaded.pack.version.to_string(),
                source,
            )
        })
        .collect();
    let name_width = rows.iter().map(|row| row.0.len()).max().unwrap_or(0);
    let version_width = rows.iter().map(|row| row.1.len()).max().unwrap_or(0);
    let mut out = std::io::stdout().lock();
    for (name, version, source) in rows {
        writeln!(
            out,
            "{name:<name_width$}  {version:<version_width$}  {source}"
        )?;
    }
    if lock.is_none() {
        writeln!(
            out,
            "No {} yet; run rasp doctor update to pin these packs",
            lock::PATH
        )?;
    }
    crate::footer::say(format!("Listed {}", plural(resolution.packs.len(), "pack")));
    Ok(ExitCode::SUCCESS)
}
