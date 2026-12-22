use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::deps::normalize;

static URL_NAME: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"[#&]egg=([A-Za-z0-9_-]+)|/([^/]*?)\.git|/([^/]*?)/archive/").ok()
});

#[derive(Debug)]
pub(super) struct Dependency {
    pub(super) name: String,
    pub(super) file: String,
    pub(super) line: usize,
}

#[derive(Debug, Default)]
pub(super) struct Declared {
    pub(super) main: Vec<Dependency>,
    pub(super) dev: Vec<Dependency>,
}

#[derive(Debug)]
pub(super) struct Settings {
    pub(super) ignore: BTreeSet<String>,
    pub(super) per_rule: BTreeMap<String, BTreeSet<String>>,
    pub(super) known_first_party: BTreeSet<String>,
    pub(super) exclude: Vec<String>,
    pub(super) module_map: BTreeMap<String, Vec<String>>,
    pub(super) ignore_notebooks: bool,
    pub(super) namespace_packages: bool,
    optional_dev_groups: Vec<String>,
    regular_groups: Vec<String>,
    requirements: Option<Vec<String>>,
    dev_requirements: Vec<String>,
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(text)) => vec![text.clone()],
        Some(toml::Value::Array(items)) => items
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn table(value: Option<&toml::Value>) -> impl Iterator<Item = (&String, &toml::Value)> {
    value.and_then(toml::Value::as_table).into_iter().flatten()
}

impl Settings {
    fn read(deptry: Option<&toml::Value>) -> Self {
        let get = |key: &str| deptry.and_then(|settings| settings.get(key));
        let list = |key: &str| strings(get(key));
        let listed = |key: &str, default: &[&str]| {
            if get(key).is_some() {
                list(key)
            } else {
                default.iter().map(ToString::to_string).collect()
            }
        };
        let flag = |key: &str| get(key).and_then(toml::Value::as_bool) == Some(true);
        let mut exclude = listed(
            "exclude",
            &[
                "venv",
                r"\.venv",
                r"\.direnv",
                "tests",
                r"\.git",
                r"setup\.py",
            ],
        );
        exclude.extend(list("extend_exclude"));
        let mut optional_dev_groups = list("optional_dependencies_dev_groups");
        optional_dev_groups.extend(list("pep621_dev_dependency_groups"));
        Self {
            ignore: list("ignore").into_iter().collect(),
            per_rule: table(get("per_rule_ignores"))
                .map(|(rule, names)| (rule.clone(), strings(Some(names)).into_iter().collect()))
                .collect(),
            known_first_party: list("known_first_party").into_iter().collect(),
            exclude,
            module_map: table(get("package_module_name_map"))
                .map(|(package, modules)| (normalize(package), strings(Some(modules))))
                .collect(),
            ignore_notebooks: flag("ignore_notebooks"),
            namespace_packages: flag("experimental_namespace_package"),
            optional_dev_groups,
            regular_groups: list("non_dev_dependency_groups"),
            requirements: get("requirements_files").map(|files| strings(Some(files))),
            dev_requirements: listed(
                "requirements_files_dev",
                &["dev-requirements.txt", "requirements-dev.txt"],
            ),
        }
    }
}

fn requirement_name(spec: &str) -> Option<String> {
    let spec = spec.trim();
    let end = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(spec.len());
    let (name, rest) = spec.split_at_checked(end)?;
    if !rest.contains("://") || rest.trim_start().starts_with(['@', '[']) {
        return (!name.is_empty()).then(|| name.to_owned());
    }
    let found = URL_NAME.as_ref()?.captures(spec)?;
    found
        .iter()
        .skip(1)
        .flatten()
        .next()
        .map(|name| name.as_str().to_owned())
}

fn shown(path: &Path, cwd: &Path) -> String {
    path.strip_prefix(cwd)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn line_of(text: &str, name: &str) -> usize {
    let part_of_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.lines()
        .position(|line| {
            line.match_indices(name).any(|(start, _)| {
                let before = line.get(..start).unwrap_or_default();
                let after = line.get(start + name.len()..).unwrap_or_default();
                (before.trim().is_empty() || before.ends_with(['"', '\'']))
                    && !after.starts_with(part_of_name)
            })
        })
        .map_or(1, |index| index + 1)
}

struct Reader<'a> {
    root: &'a Path,
    cwd: &'a Path,
    text: String,
    doc: toml::Table,
    settings: &'a Settings,
}

impl Reader<'_> {
    fn dependency(&self, name: String) -> Dependency {
        Dependency {
            file: shown(&self.root.join("pyproject.toml"), self.cwd),
            line: line_of(&self.text, &name),
            name,
        }
    }

    fn specs(&self, value: Option<&toml::Value>) -> Vec<Dependency> {
        strings(value)
            .iter()
            .filter_map(|spec| requirement_name(spec))
            .map(|name| self.dependency(name))
            .collect()
    }

    fn poetry_table(&self, value: Option<&toml::Value>) -> Vec<Dependency> {
        table(value)
            .filter(|(name, _)| *name != "python")
            .map(|(name, _)| self.dependency(name.clone()))
            .collect()
    }

    fn requirements(&self, path: &Path, seen: &mut BTreeSet<PathBuf>, out: &mut Vec<Dependency>) {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        let Ok(text) = crate::engine::read_text(path) else {
            return;
        };
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if let Some(include) = ["--requirement", "-r"]
                .iter()
                .find_map(|option| line.strip_prefix(option))
            {
                let include = include.trim_start_matches(['=', ' ', '\t']);
                let include = include.split_whitespace().next().unwrap_or_default();
                let folder = path.parent().unwrap_or(self.root);
                self.requirements(&folder.join(include), seen, out);
                continue;
            }
            let editable = ["--editable", "-e"]
                .iter()
                .find_map(|option| line.strip_prefix(option));
            let spec = editable
                .unwrap_or(line)
                .trim_start_matches(['=', ' ', '\t']);
            if spec.starts_with(['#', '-', '.']) || (editable.is_some() && !spec.contains("://")) {
                continue;
            }
            if let Some(name) = requirement_name(spec) {
                out.push(Dependency {
                    name,
                    file: shown(path, self.cwd),
                    line: index + 1,
                });
            }
        }
    }

    fn requirements_files(&self, files: &[String]) -> Vec<Dependency> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for file in files {
            self.requirements(&self.root.join(file), &mut seen, &mut out);
        }
        out
    }

    fn in_requirements(&self) -> Option<Declared> {
        let files = self.settings.requirements.clone().unwrap_or_else(|| {
            let source = "requirements.in".to_owned();
            if self.root.join(&source).is_file() {
                vec![source]
            } else {
                vec!["requirements.txt".to_owned()]
            }
        });
        files
            .iter()
            .any(|file| self.root.join(file).is_file())
            .then(|| Declared {
                main: self.requirements_files(&files),
                dev: self.requirements_files(&self.settings.dev_requirements),
            })
    }

    fn in_pyproject_file(&self) -> Option<Declared> {
        let tool = |name: &str| self.doc.get("tool").and_then(|tools| tools.get(name));
        let project = self.doc.get("project");
        let of_project = |key: &str| project.and_then(|project| project.get(key));
        let dynamic = strings(of_project("dynamic"));
        let from_files = self
            .doc
            .get("build-system")
            .and_then(|build| build.get("build-backend"))
            .and_then(toml::Value::as_str)
            == Some("setuptools.build_meta");
        let setuptools = |key: &str| tool("setuptools")?.get("dynamic")?.get(key);
        let poetry = tool("poetry");

        let mut declared = Declared::default();
        let files = setuptools("dependencies")
            .and_then(|dependencies| dependencies.get("file"))
            .filter(|_| from_files);
        if !dynamic.iter().any(|key| key == "dependencies") {
            declared.main = self.specs(of_project("dependencies"));
        } else if files.is_some() {
            declared.main = self.requirements_files(&strings(files));
        } else if poetry.is_none() {
            crate::skipped::report(
                &self.root.join("pyproject.toml"),
                &"its dependencies are dynamic, so the dependency checks cannot run",
            );
            return None;
        }
        if declared.main.is_empty()
            && let Some(poetry) = poetry
        {
            declared.main = self.poetry_table(poetry.get("dependencies"));
        }

        let from_files = from_files && dynamic.iter().any(|key| key == "optional-dependencies");
        let optional = if from_files {
            setuptools("optional-dependencies")
        } else {
            of_project("optional-dependencies")
        };
        for (group, specs) in table(optional) {
            let dependencies = if from_files {
                self.requirements_files(&strings(specs.get("file")))
            } else {
                self.specs(Some(specs))
            };
            if self.settings.optional_dev_groups.contains(group) {
                declared.dev.extend(dependencies);
            } else {
                declared.main.extend(dependencies);
            }
        }
        for (group, specs) in table(self.doc.get("dependency-groups")) {
            if self.settings.regular_groups.contains(group) {
                declared.main.extend(self.specs(Some(specs)));
            } else {
                declared.dev.extend(self.specs(Some(specs)));
            }
        }

        if let Some(poetry) = poetry {
            let mut seen = BTreeSet::new();
            let groups = table(poetry.get("group")).map(|(_, group)| group.get("dependencies"));
            for dependencies in std::iter::once(poetry.get("dev-dependencies")).chain(groups) {
                let dependencies = self.poetry_table(dependencies);
                declared.dev.extend(
                    dependencies
                        .into_iter()
                        .filter(|dependency| seen.insert(dependency.name.clone())),
                );
            }
        } else if let Some(specs) = tool("uv").and_then(|uv| uv.get("dev-dependencies")) {
            declared.dev.extend(self.specs(Some(specs)));
        } else {
            for (_, specs) in table(tool("pdm").and_then(|pdm| pdm.get("dev-dependencies"))) {
                declared.dev.extend(self.specs(Some(specs)));
            }
        }
        Some(declared)
    }
}

pub(super) struct Project {
    pub(super) name: Option<String>,
    pub(super) settings: Settings,
    pub(super) declared: Option<Declared>,
}

pub(super) fn read(root: &Path, cwd: &Path) -> Project {
    let text = crate::engine::read_text(root.join("pyproject.toml")).unwrap_or_default();
    let doc = text.parse::<toml::Table>().unwrap_or_default();
    let tool = |name: &str| doc.get("tool").and_then(|tools| tools.get(name));
    let settings = Settings::read(tool("deptry"));
    let project = doc.get("project").and_then(toml::Value::as_table);
    let in_pyproject = tool("poetry").is_some()
        || ["uv", "pdm"]
            .iter()
            .any(|name| tool(name).is_some_and(|tool| tool.get("dev-dependencies").is_some()))
        || project.is_some_and(|project| !project.is_empty());
    let name = project
        .and_then(|project| project.get("name"))
        .or_else(|| tool("poetry")?.get("name"))
        .and_then(toml::Value::as_str)
        .map(normalize);
    let reader = Reader {
        root,
        cwd,
        text,
        doc,
        settings: &settings,
    };
    let declared = if in_pyproject {
        reader.in_pyproject_file()
    } else {
        reader.in_requirements()
    };
    Project {
        name,
        settings,
        declared,
    }
}
