use std::fmt::Write as _;
pub(crate) mod detect;
mod new;

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Subcommand};
use serde::Serialize;

use self::detect::{Found, Kind};
use crate::cli::real_toplevel;
use crate::selection::{Untracked, touched, untracked, within_reach};
use crate::style::Style;

pub(crate) use self::new::Template;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) kinds: Vec<Kind>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) aliases: Vec<String>,
    pub(crate) dependencies: Vec<String>,
    pub(crate) dependents: Vec<String>,
}

type Merged = (String, BTreeSet<Kind>, BTreeSet<String>, Vec<String>);

#[derive(Debug, Serialize)]
pub(crate) struct Workspace {
    #[serde(serialize_with = "crate::slash::serialize")]
    pub(crate) root: PathBuf,
    pub(crate) managers: Vec<Kind>,
    pub(crate) tools: Vec<&'static str>,
    pub(crate) packages: Vec<Package>,
    #[serde(skip)]
    pub(crate) patterns: BTreeMap<Kind, Vec<String>>,
}

impl Workspace {
    pub(crate) fn load(start: &Path) -> Result<Self> {
        let root = detect::find_root(start)?;
        let found = detect::scan(&root)?;
        Ok(Self::build(root, found))
    }

    fn build(root: PathBuf, found: Found) -> Self {
        let mut by_path: BTreeMap<String, Merged> = BTreeMap::new();
        for member in found.members {
            let entry = by_path.entry(member.path.clone()).or_insert_with(|| {
                (
                    member.name.clone(),
                    BTreeSet::new(),
                    BTreeSet::new(),
                    Vec::new(),
                )
            });
            _ = entry.1.insert(member.kind);
            if member.name != entry.0 {
                _ = entry.2.insert(member.name.clone());
            }
            entry.3.extend(member.deps);
        }
        let mut owner: BTreeMap<String, String> = BTreeMap::new();
        for (path, (name, _, aliases, _)) in &by_path {
            for alias in std::iter::once(name).chain(aliases) {
                _ = owner.entry(alias.clone()).or_insert_with(|| path.clone());
            }
        }
        let mut packages: Vec<Package> = by_path
            .iter()
            .map(|(path, (name, kinds, aliases, raw))| {
                let dependencies: BTreeSet<String> = raw
                    .iter()
                    .filter_map(|dep| owner.get(dep))
                    .filter(|target| *target != path)
                    .filter_map(|target| by_path.get(target).map(|t| t.0.clone()))
                    .collect();
                Package {
                    name: name.clone(),
                    path: if path.is_empty() {
                        ".".to_owned()
                    } else {
                        path.clone()
                    },
                    kinds: kinds.iter().copied().collect(),
                    aliases: aliases.iter().cloned().collect(),
                    dependencies: dependencies.into_iter().collect(),
                    dependents: Vec::new(),
                }
            })
            .collect();
        let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for package in &packages {
            for dep in &package.dependencies {
                _ = dependents
                    .entry(dep.clone())
                    .or_default()
                    .insert(package.name.clone());
            }
        }
        for package in &mut packages {
            package.dependents = dependents
                .remove(&package.name)
                .map_or_default(|set| set.into_iter().collect());
        }
        Self {
            root,
            managers: found.kinds.into_iter().collect(),
            tools: found.tools.into_iter().collect(),
            packages,
            patterns: found.patterns,
        }
    }

    pub(crate) fn owner_of(&self, relative: &str) -> Option<usize> {
        self.packages
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.path == "." || relative == p.path || relative.starts_with(&format!("{}/", p.path))
            })
            .max_by_key(|(_, p)| if p.path == "." { 0 } else { p.path.len() + 1 })
            .map(|(index, _)| index)
    }

    fn index_by_name(&self) -> BTreeMap<&str, usize> {
        self.packages
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.as_str(), i))
            .collect()
    }

    pub(crate) fn with_dependents(&self, start: &BTreeSet<usize>) -> BTreeSet<usize> {
        let names = self.index_by_name();
        let mut seen = start.clone();
        let mut queue: VecDeque<usize> = start.iter().copied().collect();
        while let Some(index) = queue.pop_front() {
            let Some(package) = self.packages.get(index) else {
                continue;
            };
            for dependent in &package.dependents {
                if let Some(next) = names.get(dependent.as_str())
                    && seen.insert(*next)
                {
                    queue.push_back(*next);
                }
            }
        }
        seen
    }

    pub(crate) fn abs(&self, package: &Package) -> PathBuf {
        if package.path == "." {
            self.root.clone()
        } else {
            self.root.join(&package.path)
        }
    }
}

const GLOBAL_FILES: &[&str] = &[
    "package.json",
    "pnpm-workspace.yaml",
    "pnpm-lock.yaml",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    ".yarnrc.yml",
    "bun.lock",
    "bun.lockb",
    "Cargo.toml",
    "Cargo.lock",
    "go.work",
    "go.work.sum",
    "pyproject.toml",
    "uv.lock",
    "turbo.json",
    "turbo.jsonc",
    "nx.json",
    "rasp.toml",
    ".rasp.toml",
    "tsconfig.json",
    "tsconfig.base.json",
];

#[derive(Debug)]
pub(crate) struct Affected {
    pub(crate) all: bool,
    pub(crate) direct: BTreeSet<usize>,
    pub(crate) packages: BTreeSet<usize>,
    pub(crate) files: Vec<PathBuf>,
    pub(crate) unreadable: Vec<PathBuf>,
    pub(crate) changed: usize,
}

pub(crate) fn affected(workspace: &Workspace, base: &str) -> Result<Affected> {
    let top = real_toplevel(&workspace.root)?;
    let root = workspace
        .root
        .canonicalize()
        .unwrap_or_else(|_| workspace.root.clone());
    let Untracked {
        files: new,
        unreadable,
    } = untracked(&top)?;
    let changed: BTreeSet<PathBuf> = touched(&top, base)?.into_iter().chain(new).collect();
    let mut direct = BTreeSet::new();
    let mut files = Vec::new();
    let mut all = false;
    for file in &changed {
        let Ok(relative) = file.strip_prefix(&root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if GLOBAL_FILES.contains(&relative.as_str()) {
            all = true;
        }
        if let Some(index) = workspace.owner_of(&relative)
            && workspace.packages.get(index).is_some_and(|p| p.path != ".")
        {
            _ = direct.insert(index);
        }
        files.push(file.clone());
    }
    let packages = if all {
        (0..workspace.packages.len()).collect()
    } else {
        workspace.with_dependents(&direct)
    };
    Ok(Affected {
        all,
        direct,
        packages,
        files,
        unreadable,
        changed: changed.len(),
    })
}

pub(crate) fn affected_files(start: &Path, base: &str) -> Result<Option<HashSet<PathBuf>>> {
    let workspace = Workspace::load(start)?;
    let affected = affected(&workspace, base)?;
    if affected.all {
        return Ok(None);
    }
    let mut files = affected.files;
    files.extend(affected.unreadable);
    for index in &affected.packages {
        let Some(package) = workspace.packages.get(*index) else {
            continue;
        };
        if package.path == "." {
            continue;
        }
        let walk = ignore::WalkBuilder::new(workspace.abs(package))
            .hidden(false)
            .git_global(false)
            .filter_entry(|entry| entry.file_name() != ".git")
            .build();
        for entry in walk {
            match entry {
                Ok(entry) if entry.file_type().is_some_and(|kind| !kind.is_dir()) => {
                    files.push(entry.into_path());
                }
                Ok(_) => {}
                Err(error) => files.extend(failed_at(&error).map(Path::to_path_buf)),
            }
        }
    }
    Ok(Some(within_reach(files)))
}

fn failed_at(error: &ignore::Error) -> Option<&Path> {
    match error {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            failed_at(err)
        }
        _ => None,
    }
}

#[derive(Debug, Args)]
pub(crate) struct WorkspacesArgs {
    #[arg(long, help = "Print the package graph as JSON")]
    json: bool,
    #[arg(
        long,
        num_args = 0..=1,
        default_missing_value = "HEAD",
        value_name = "REF",
        help = "Only list packages changed since REF (default HEAD) and the packages that depend on them"
    )]
    affected: Option<String>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum NewCommand {
    #[command(about = "Create a package and register it in the workspace config")]
    Package {
        #[arg(help = "Package name, like web or @acme/web")]
        name: String,
        #[arg(
            long,
            value_enum,
            help = "Package template, inferred from the workspace when left out"
        )]
        template: Option<Template>,
        #[arg(
            long,
            help = "Directory for the package, relative to the workspace root"
        )]
        dir: Option<PathBuf>,
    },
}

pub(crate) fn new_command(command: NewCommand) -> Result<ExitCode> {
    match command {
        NewCommand::Package {
            name,
            template,
            dir,
        } => new::package(&name, template, dir.as_deref()),
    }
}

pub(crate) fn run(args: &WorkspacesArgs) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let workspace = Workspace::load(&cwd)?;
    let affected = args
        .affected
        .as_deref()
        .map(|base| affected(&workspace, base))
        .transpose()?;
    let mut out = std::io::stdout().lock();
    if args.json {
        let mut value = serde_json::to_value(&workspace)?;
        if let Some(affected) = &affected {
            let names = |set: &BTreeSet<usize>| -> Vec<String> {
                set.iter()
                    .filter_map(|i| workspace.packages.get(*i))
                    .map(|p| p.name.clone())
                    .collect()
            };
            if let Some(object) = value.as_object_mut() {
                drop(object.insert(
                    "affected".to_owned(),
                    serde_json::json!({
                        "base": args.affected,
                        "all": affected.all,
                        "changed_files": affected.changed,
                        "changed": names(&affected.direct),
                        "packages": names(&affected.packages),
                    }),
                ));
            }
        }
        writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    let style = Style::stdout();
    let managers: Vec<&str> = workspace.managers.iter().map(|k| k.label()).collect();
    let mut header = format!(
        "{} workspace at {}",
        managers.join(" + "),
        crate::slash::path(&workspace.root)
    );
    if !workspace.tools.is_empty() {
        _ = write!(header, " ({})", workspace.tools.join(", "));
    }
    writeln!(out, "{}", style.bold(&header))?;
    let shown: Vec<usize> = match &affected {
        Some(a) => a.packages.iter().copied().collect(),
        None => (0..workspace.packages.len()).collect(),
    };
    let width = shown
        .iter()
        .filter_map(|i| workspace.packages.get(*i))
        .map(|p| p.name.len())
        .max()
        .unwrap_or(0);
    let path_width = shown
        .iter()
        .filter_map(|i| workspace.packages.get(*i))
        .map(|p| p.path.len())
        .max()
        .unwrap_or(0);
    for index in &shown {
        let Some(package) = workspace.packages.get(*index) else {
            continue;
        };
        let kinds: Vec<&str> = package.kinds.iter().map(|k| k.label()).collect();
        let mut line = format!(
            "  {:width$}  {}  {}",
            package.name,
            style.dim(&format!("{:path_width$}", package.path)),
            style.cyan(&kinds.join(","))
        );
        if !package.dependencies.is_empty() {
            _ = write!(line, "  -> {}", package.dependencies.join(", "));
        }
        if let Some(a) = &affected
            && a.direct.contains(index)
        {
            _ = write!(line, "  {}", style.yellow("changed"));
        }
        writeln!(out, "{}", line.trim_end())?;
    }
    let count = crate::style::plural(shown.len(), "package");
    match &affected {
        Some(a) if a.all => writeln!(
            out,
            "{count} affected: a workspace-wide file changed since {}",
            args.affected.as_deref().unwrap_or("HEAD")
        )?,
        Some(a) => writeln!(
            out,
            "{count} affected by {} since {}",
            crate::style::plural(a.changed, "changed file"),
            args.affected.as_deref().unwrap_or("HEAD")
        )?,
        None => {}
    }
    crate::footer::say(match &affected {
        Some(_) => format!(
            "Checked {}",
            crate::style::plural(workspace.packages.len(), "package")
        ),
        None => format!("Found {count}"),
    });
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::Workspace;
    use super::detect::{Found, Kind, Member};

    fn member(path: &str, name: &str, deps: &[&str]) -> Member {
        Member {
            path: path.to_owned(),
            name: name.to_owned(),
            kind: Kind::Pnpm,
            deps: deps.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    #[test]
    fn builds_graph_and_closure() {
        let found = Found {
            members: vec![
                member("packages/ui", "ui", &["react"]),
                member("packages/utils", "utils", &[]),
                member("apps/web", "web", &["ui", "utils"]),
                member("packages/ui-kit", "ui-kit", &["ui"]),
            ],
            ..Found::default()
        };
        let ws = Workspace::build(PathBuf::from("/r"), found);
        let web = ws.packages.iter().find(|p| p.name == "web").unwrap();
        assert_eq!(web.dependencies, ["ui", "utils"], "deps");
        let ui = ws.owner_of("packages/ui/src/a.ts").unwrap();
        assert_eq!(ws.packages[ui].name, "ui", "longest owner");
        assert_eq!(
            ws.owner_of("packages/ui-kit/x")
                .map(|i| ws.packages[i].name.clone()),
            Some("ui-kit".to_owned()),
            "prefix is not a parent"
        );
        let closure: BTreeSet<String> = ws
            .with_dependents(&BTreeSet::from([ui]))
            .into_iter()
            .map(|i| ws.packages[i].name.clone())
            .collect();
        assert_eq!(
            closure,
            BTreeSet::from(["ui".to_owned(), "web".to_owned(), "ui-kit".to_owned()]),
            "closure"
        );
    }
}
