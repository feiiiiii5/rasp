use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use globset::Glob;

use super::config::{self, Pipeline, Step, Task, Workspaces};
use crate::config::Config;
use crate::workspaces::{self, Workspace};

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub(crate) id: String,
    pub(crate) task: String,
    pub(crate) package: Option<String>,
    pub(crate) dir: PathBuf,
    pub(crate) spec: Task,
    pub(crate) deps: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Task,
    Pipeline,
}

impl Kind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Pipeline => "pipeline",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Graph {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) description: Option<String>,
    pub(crate) parallel: usize,
    pub(crate) fail_fast: bool,
    pub(crate) nodes: Vec<Node>,
    pub(crate) levels: Vec<Vec<usize>>,
    pub(crate) affected: Option<AffectedScope>,
}

#[derive(Debug, Clone)]
pub(crate) struct AffectedScope {
    pub(crate) base: String,
    pub(crate) all: bool,
    pub(crate) packages: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct Options<'a> {
    pub(crate) root: &'a Path,
    pub(crate) config: &'a Config,
    pub(crate) target: &'a str,
    pub(crate) affected: Option<&'a str>,
    pub(crate) parallel: Option<usize>,
    pub(crate) fail_fast: Option<bool>,
}

pub(crate) fn task_spec(config: &Config, name: &str) -> Option<Task> {
    config
        .tasks
        .get(name)
        .cloned()
        .or_else(|| Step::from_name(name).map(Task::builtin))
}

pub(crate) fn pipeline_spec(config: &Config, name: &str) -> Option<Pipeline> {
    config.pipelines.get(name).cloned().or_else(|| {
        (name == config::DEFAULT_PIPELINE && task_spec(config, name).is_none())
            .then(config::default_ci)
    })
}

pub(crate) fn known_targets(config: &Config) -> (Vec<String>, Vec<String>) {
    let mut pipelines: BTreeSet<String> = config.pipelines.keys().cloned().collect();
    if task_spec(config, config::DEFAULT_PIPELINE).is_none() {
        _ = pipelines.insert(config::DEFAULT_PIPELINE.to_owned());
    }
    let mut tasks: BTreeSet<String> = config.tasks.keys().cloned().collect();
    tasks.extend(Step::ALL.iter().map(|step| step.name().to_owned()));
    (pipelines.into_iter().collect(), tasks.into_iter().collect())
}

fn validate(config: &Config) -> Result<()> {
    for (name, task) in &config.tasks {
        if name.is_empty() || name.contains('#') || name.starts_with('^') {
            bail!("task name `{name}` may not be empty, contain `#` or start with `^`");
        }
        if task.run.is_some() && task.step.is_some() {
            bail!("task `{name}` sets both `run` and `step`; pick one");
        }
        if task.step.is_none() && !task.args.is_empty() {
            bail!("task `{name}` sets `args` without a `step`");
        }
        if let Some(cwd) = &task.cwd
            && task.per_package()
        {
            bail!(
                "task `{name}` sets both `cwd` ({cwd}) and `workspaces`; workspace tasks run in each package"
            );
        }
    }
    for (name, pipeline) in &config.pipelines {
        if pipeline.tasks.is_empty() {
            bail!("pipeline `{name}` has no tasks");
        }
        if pipeline.parallel == Some(0) {
            bail!("pipeline `{name}` sets parallel = 0; use 1 or more");
        }
        if config.tasks.contains_key(name) {
            bail!("`{name}` is both a task and a pipeline; rename one");
        }
    }
    Ok(())
}

struct Builder<'a> {
    root: &'a Path,
    config: &'a Config,
    workspace: Option<Workspace>,
    selected: Option<BTreeSet<String>>,
    nodes: Vec<Node>,
    index: BTreeMap<String, usize>,
    visiting: Vec<String>,
}

impl std::fmt::Debug for Builder<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Builder")
            .field("nodes", &self.nodes.len())
            .finish()
    }
}

impl Builder<'_> {
    fn workspace(&mut self) -> Result<&Workspace> {
        if self.workspace.is_none() {
            let loaded = Workspace::load(self.root)
                .context("a task sets `workspaces`, but rasp found no monorepo workspace here")?;
            self.workspace = Some(loaded);
        }
        self.workspace.as_ref().context("workspace failed to load")
    }

    fn spec(&self, name: &str) -> Result<Task> {
        task_spec(self.config, name).with_context(|| {
            let (_, tasks) = known_targets(self.config);
            format!("unknown task `{name}`; known tasks: {}", tasks.join(", "))
        })
    }

    fn packages_for(&mut self, spec: &Task, top_level: bool) -> Result<Vec<(String, PathBuf)>> {
        let selected = if top_level {
            self.selected.clone()
        } else {
            None
        };
        let only = match &spec.workspaces {
            Some(Workspaces::Only(only)) => Some(only.clone()),
            _ => None,
        };
        let workspace = self.workspace()?;
        let mut picked = Vec::new();
        for package in &workspace.packages {
            let listed = only.as_ref().map_or_else(
                || package.path != ".",
                |patterns| {
                    patterns
                        .iter()
                        .any(|pattern| matches_package(pattern, &package.name, &package.path))
                },
            );
            if !listed {
                continue;
            }
            if let Some(selected) = &selected
                && !selected.contains(&package.name)
            {
                continue;
            }
            picked.push((package.name.clone(), workspace.abs(package)));
        }
        Ok(picked)
    }

    fn package_dir(&mut self, package: &str) -> Result<PathBuf> {
        let workspace = self.workspace()?;
        workspace
            .packages
            .iter()
            .find(|p| p.name == package || p.aliases.iter().any(|a| a == package))
            .map(|p| workspace.abs(p))
            .with_context(|| format!("no workspace package named `{package}`"))
    }

    fn package_name(&mut self, package: &str) -> Result<String> {
        let workspace = self.workspace()?;
        workspace
            .packages
            .iter()
            .find(|p| p.name == package || p.aliases.iter().any(|a| a == package))
            .map(|p| p.name.clone())
            .with_context(|| format!("no workspace package named `{package}`"))
    }

    fn package_dependencies(&mut self, package: &str) -> Result<Vec<String>> {
        let workspace = self.workspace()?;
        Ok(workspace
            .packages
            .iter()
            .find(|p| p.name == package)
            .map_or_default(|p| p.dependencies.clone()))
    }

    fn expand(&mut self, name: &str, top_level: bool) -> Result<Vec<usize>> {
        if let Some((task, package)) = name.split_once('#') {
            let spec = self.spec(task)?;
            if !spec.per_package() {
                bail!("`{name}` names a package, but task `{task}` does not set `workspaces`");
            }
            let package = self.package_name(package)?;
            let dir = self.package_dir(&package)?;
            return Ok(vec![self.instance(task, Some((package, dir)))?]);
        }
        let spec = self.spec(name)?;
        if spec.per_package() {
            let packages = self.packages_for(&spec, top_level)?;
            packages
                .into_iter()
                .map(|package| self.instance(name, Some(package)))
                .collect()
        } else {
            Ok(vec![self.instance(name, None)?])
        }
    }

    fn instance(&mut self, task: &str, package: Option<(String, PathBuf)>) -> Result<usize> {
        let id = match &package {
            Some((name, _)) => format!("{task}#{name}"),
            None => task.to_owned(),
        };
        if let Some(index) = self.index.get(&id) {
            return Ok(*index);
        }
        if self.visiting.contains(&id) {
            let mut cycle = self.visiting.clone();
            cycle.push(id);
            bail!("task dependency cycle: {}", cycle.join(" -> "));
        }
        self.visiting.push(id.clone());
        let spec = self.spec(task)?;
        let dir = match (&package, &spec.cwd) {
            (Some((_, dir)), _) => dir.clone(),
            (None, Some(cwd)) => self.root.join(cwd),
            (None, None) => self.root.to_path_buf(),
        };
        let mut deps = BTreeSet::new();
        for dep in &spec.deps {
            for index in self.dependency(task, &id, package.as_ref().map(|p| p.0.as_str()), dep)? {
                _ = deps.insert(index);
            }
        }
        drop(self.visiting.pop());
        let index = self.nodes.len();
        self.nodes.push(Node {
            id: id.clone(),
            task: task.to_owned(),
            package: package.map(|p| p.0),
            dir,
            spec,
            deps: deps.into_iter().collect(),
        });
        _ = self.index.insert(id, index);
        Ok(index)
    }

    fn dependency(
        &mut self,
        task: &str,
        id: &str,
        package: Option<&str>,
        dep: &str,
    ) -> Result<Vec<usize>> {
        if let Some(upstream) = dep.strip_prefix('^') {
            let Some(package) = package else {
                bail!(
                    "task `{task}` depends on `{dep}`, but `^` only works in tasks that set `workspaces`"
                );
            };
            let spec = self.spec(upstream)?;
            if !spec.per_package() {
                bail!("`{dep}` in `{id}` needs task `{upstream}` to set `workspaces`");
            }
            let mut found = Vec::new();
            let allowed: Vec<String> = self
                .packages_for(&spec, false)?
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            for dependency in self.package_dependencies(package)? {
                if allowed.contains(&dependency) {
                    let dir = self.package_dir(&dependency)?;
                    found.push(self.instance(upstream, Some((dependency, dir)))?);
                }
            }
            return Ok(found);
        }
        if dep.contains('#') {
            return self.expand(dep, false);
        }
        let spec = self.spec(dep)?;
        match (spec.per_package(), package) {
            (true, Some(package)) => {
                let allowed = self
                    .packages_for(&spec, false)?
                    .into_iter()
                    .find(|(name, _)| name == package);
                match allowed {
                    Some(found) => Ok(vec![self.instance(dep, Some(found))?]),
                    None => Ok(Vec::new()),
                }
            }
            _ => self.expand(dep, false),
        }
    }
}

fn matches_package(pattern: &str, name: &str, path: &str) -> bool {
    if pattern == name || pattern == path {
        return true;
    }
    Glob::new(pattern).is_ok_and(|glob| {
        let matcher = glob.compile_matcher();
        matcher.is_match(name) || matcher.is_match(path)
    })
}

fn levels(nodes: &[Node]) -> Result<Vec<Vec<usize>>> {
    let mut depth = vec![None::<usize>; nodes.len()];
    let mut remaining: BTreeSet<usize> = (0..nodes.len()).collect();
    while !remaining.is_empty() {
        let mut progressed = false;
        for index in remaining.clone() {
            let Some(node) = nodes.get(index) else {
                continue;
            };
            let resolved: Option<Vec<usize>> = node
                .deps
                .iter()
                .map(|dep| depth.get(*dep).copied().flatten())
                .collect();
            if let Some(dep_depths) = resolved {
                let level = dep_depths.iter().map(|d| d + 1).max().unwrap_or(0);
                if let Some(slot) = depth.get_mut(index) {
                    *slot = Some(level);
                }
                _ = remaining.remove(&index);
                progressed = true;
            }
        }
        if !progressed {
            let stuck: Vec<&str> = remaining
                .iter()
                .filter_map(|i| nodes.get(*i))
                .map(|n| n.id.as_str())
                .collect();
            bail!("task dependency cycle among {}", stuck.join(", "));
        }
    }
    let max = depth.iter().flatten().copied().max().map_or(0, |m| m + 1);
    let mut levels = vec![Vec::new(); max];
    for (index, level) in depth.iter().enumerate() {
        if let Some(level) = level
            && let Some(bucket) = levels.get_mut(*level)
        {
            bucket.push(index);
        }
    }
    for bucket in &mut levels {
        bucket.sort_by(|a, b| {
            let name = |i: &usize| nodes.get(*i).map_or_default(|n| n.id.clone());
            name(a).cmp(&name(b))
        });
    }
    Ok(levels)
}

fn default_parallel() -> usize {
    std::thread::available_parallelism().map_or(2, std::num::NonZero::get)
}

pub(crate) fn build(options: &Options<'_>) -> Result<Graph> {
    validate(options.config)?;
    let (kind, requested, description, parallel, fail_fast) = if let Some(pipeline) =
        pipeline_spec(options.config, options.target)
    {
        (
            Kind::Pipeline,
            pipeline.tasks.clone(),
            pipeline.description.clone(),
            pipeline.parallel,
            pipeline.fail_fast.unwrap_or(true),
        )
    } else if options.target.contains('#') || task_spec(options.config, options.target).is_some() {
        let description = task_spec(
            options.config,
            options.target.split('#').next().unwrap_or_default(),
        )
        .and_then(|t| t.description);
        (
            Kind::Task,
            vec![options.target.to_owned()],
            description,
            None,
            true,
        )
    } else {
        let (pipelines, tasks) = known_targets(options.config);
        bail!(
            "no task or pipeline named `{}`; pipelines: {}; tasks: {}",
            options.target,
            pipelines.join(", "),
            tasks.join(", ")
        );
    };
    let mut builder = Builder {
        root: options.root,
        config: options.config,
        workspace: None,
        selected: None,
        nodes: Vec::new(),
        index: BTreeMap::new(),
        visiting: Vec::new(),
    };
    let mut affected = None;
    if let Some(base) = options.affected {
        let needs_workspace = requested.iter().any(|name| {
            task_spec(options.config, name.split('#').next().unwrap_or_default())
                .is_some_and(|t| t.per_package())
        }) || options.config.tasks.values().any(Task::per_package);
        if needs_workspace {
            let workspace = builder.workspace()?;
            let found = workspaces::affected(workspace, base)?;
            let packages: BTreeSet<String> = found
                .packages
                .iter()
                .filter_map(|i| workspace.packages.get(*i))
                .map(|p| p.name.clone())
                .collect();
            affected = Some(AffectedScope {
                base: base.to_owned(),
                all: found.all,
                packages: packages.clone(),
            });
            builder.selected = Some(packages);
        } else {
            affected = Some(AffectedScope {
                base: base.to_owned(),
                all: false,
                packages: BTreeSet::new(),
            });
        }
    }
    for name in &requested {
        drop(builder.expand(name, true)?);
    }
    let nodes = builder.nodes;
    let levels = levels(&nodes)?;
    Ok(Graph {
        name: options.target.to_owned(),
        kind,
        description,
        parallel: options
            .parallel
            .or(parallel)
            .unwrap_or_else(default_parallel)
            .max(1),
        fail_fast: options.fail_fast.unwrap_or(fail_fast),
        nodes,
        levels,
        affected,
    })
}
