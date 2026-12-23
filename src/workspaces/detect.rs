use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde_json::Value as Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Pnpm,
    Npm,
    Yarn,
    Bun,
    Cargo,
    Go,
    Uv,
    Nx,
}

impl Kind {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Npm => "npm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
            Self::Cargo => "cargo",
            Self::Go => "go",
            Self::Uv => "uv",
            Self::Nx => "nx",
        }
    }

    pub(crate) const fn is_js(self) -> bool {
        matches!(
            self,
            Self::Pnpm | Self::Npm | Self::Yarn | Self::Bun | Self::Nx
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) deps: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) kinds: BTreeSet<Kind>,
    pub(crate) tools: BTreeSet<&'static str>,
    pub(crate) members: Vec<Member>,
    pub(crate) patterns: BTreeMap<Kind, Vec<String>>,
}

pub(crate) fn read(path: &Path) -> Result<Option<String>> {
    match crate::engine::read_text(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn json(path: &Path) -> Result<Option<Json>> {
    read(path)?
        .map(|text| {
            serde_json::from_str(&text).with_context(|| format!("invalid {}", path.display()))
        })
        .transpose()
}

fn toml_file(path: &Path) -> Result<Option<toml::Table>> {
    read(path)?
        .map(|text| {
            text.parse()
                .with_context(|| format!("invalid {}", path.display()))
        })
        .transpose()
}

fn normalize(pattern: &str) -> String {
    let trimmed = pattern
        .trim()
        .trim_start_matches("./")
        .trim_end_matches('/');
    if trimmed.is_empty() {
        ".".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn matcher(patterns: &[String]) -> Result<(GlobSet, GlobSet)> {
    let mut include = GlobSetBuilder::new();
    let mut exclude = GlobSetBuilder::new();
    for pattern in patterns {
        let (negated, body) = pattern
            .strip_prefix('!')
            .map_or((false, pattern.as_str()), |rest| (true, rest));
        let glob = GlobBuilder::new(&normalize(body))
            .literal_separator(true)
            .build()
            .with_context(|| format!("bad workspace pattern `{pattern}`"))?;
        if negated {
            _ = exclude.add(glob);
        } else {
            _ = include.add(glob);
        }
    }
    Ok((include.build()?, exclude.build()?))
}

pub(crate) fn matches(patterns: &[String], path: &str) -> bool {
    matcher(patterns).is_ok_and(|(include, exclude)| {
        let path = if path.is_empty() { "." } else { path };
        include.is_match(path) && !exclude.is_match(path)
    })
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn depth(patterns: &[String]) -> Option<usize> {
    let mut max = 0;
    for pattern in patterns {
        if pattern.contains("**") {
            return None;
        }
        max = max.max(
            normalize(pattern.trim_start_matches('!'))
                .split('/')
                .count(),
        );
    }
    Some(max)
}

fn is_below_the_root(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
}

pub(crate) fn expand(root: &Path, patterns: &[String], manifest: &str) -> Result<Vec<String>> {
    let (include, exclude) = matcher(patterns)?;
    let mut found = Vec::new();
    if include.is_match(".") && root.join(manifest).is_file() {
        found.push(String::new());
    }
    let mut walker = ignore::WalkBuilder::new(root);
    _ = walker
        .hidden(true)
        .parents(true)
        .max_depth(depth(patterns))
        .filter_entry(|entry| entry.file_name() != "node_modules" && entry.file_name() != "target");
    for entry in walker.build().filter_map(Result::ok) {
        if !entry.file_type().is_some_and(|t| t.is_dir()) || entry.depth() == 0 {
            continue;
        }
        let rel = relative(root, entry.path());
        if include.is_match(&rel)
            && !exclude.is_match(&rel)
            && entry.path().join(manifest).is_file()
        {
            found.push(rel);
        }
    }
    found.extend(
        patterns
            .iter()
            .filter(|pattern| !pattern.contains(['*', '?', '[', '{', '!']))
            .map(|pattern| normalize(pattern))
            .filter(|path| is_below_the_root(path) && !exclude.is_match(path))
            .filter(|path| root.join(path).join(manifest).is_file()),
    );
    found.sort();
    found.dedup();
    Ok(found)
}

fn strings(value: Option<&Json>) -> Vec<String> {
    value.and_then(Json::as_array).map_or_default(|items| {
        items
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect()
    })
}

fn js_member(root: &Path, path: &str, kind: Kind) -> Result<Option<Member>> {
    let Some(manifest) = json(&root.join(path).join("package.json"))? else {
        return Ok(None);
    };
    let name = manifest
        .get("name")
        .and_then(Json::as_str)
        .map_or_else(|| last_segment(path), str::to_owned);
    let mut deps = Vec::new();
    for field in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(map) = manifest.get(field).and_then(Json::as_object) {
            deps.extend(map.keys().cloned());
        }
    }
    Ok(Some(Member {
        path: path.to_owned(),
        name,
        kind,
        deps,
    }))
}

fn last_segment(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn js_kind(root: &Path, package: Option<&Json>) -> Kind {
    if let Some(manager) = package
        .and_then(|p| p.get("packageManager"))
        .and_then(Json::as_str)
    {
        for (prefix, kind) in [
            ("pnpm@", Kind::Pnpm),
            ("yarn@", Kind::Yarn),
            ("bun@", Kind::Bun),
            ("npm@", Kind::Npm),
        ] {
            if manager.starts_with(prefix) {
                return kind;
            }
        }
    }
    if root.join("bun.lock").exists() || root.join("bun.lockb").exists() {
        Kind::Bun
    } else if root.join("yarn.lock").exists() {
        Kind::Yarn
    } else if root.join("pnpm-lock.yaml").exists() {
        Kind::Pnpm
    } else {
        Kind::Npm
    }
}

fn js(root: &Path, found: &mut Found) -> Result<()> {
    let package = json(&root.join("package.json"))?;
    let pnpm = read(&root.join("pnpm-workspace.yaml"))?;
    let (kind, patterns) = if let Some(text) = pnpm {
        let doc: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&text).context("invalid pnpm-workspace.yaml")?;
        let patterns = doc
            .get("packages")
            .and_then(serde_yaml_ng::Value::as_sequence)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            });
        (Kind::Pnpm, patterns)
    } else {
        let Some(workspaces) = package.as_ref().and_then(|p| p.get("workspaces")) else {
            return Ok(());
        };
        let patterns = if workspaces.is_array() {
            strings(Some(workspaces))
        } else {
            strings(workspaces.get("packages"))
        };
        (js_kind(root, package.as_ref()), patterns)
    };
    _ = found.kinds.insert(kind);
    for path in expand(root, &patterns, "package.json")? {
        if let Some(member) = js_member(root, &path, kind)? {
            found.members.push(member);
        }
    }
    drop(found.patterns.insert(kind, patterns));
    Ok(())
}

fn cargo_deps(manifest: &toml::Table) -> Vec<String> {
    let mut deps = Vec::new();
    let mut tables: Vec<&toml::Table> = vec![manifest];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        tables.extend(targets.values().filter_map(toml::Value::as_table));
    }
    for table in tables {
        for field in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(map) = table.get(field).and_then(toml::Value::as_table) {
                for (key, value) in map {
                    let real = value
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(key);
                    deps.push(real.to_owned());
                }
            }
        }
    }
    deps
}

fn cargo(root: &Path, found: &mut Found) -> Result<()> {
    let Some(manifest) = toml_file(&root.join("Cargo.toml"))? else {
        return Ok(());
    };
    let Some(workspace) = manifest.get("workspace").and_then(toml::Value::as_table) else {
        return Ok(());
    };
    let list = |key: &str| -> Vec<String> {
        workspace
            .get(key)
            .and_then(toml::Value::as_array)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    let mut patterns = list("members");
    patterns.extend(list("exclude").into_iter().map(|e| format!("!{e}")));
    _ = found.kinds.insert(Kind::Cargo);
    let mut paths = expand(root, &patterns, "Cargo.toml")?;
    if manifest.contains_key("package") && !paths.iter().any(String::is_empty) {
        paths.insert(0, String::new());
    }
    for path in paths {
        let Some(member) = toml_file(&root.join(&path).join("Cargo.toml"))? else {
            continue;
        };
        let Some(name) = member
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
        else {
            continue;
        };
        found.members.push(Member {
            path,
            name: name.to_owned(),
            kind: Kind::Cargo,
            deps: cargo_deps(&member),
        });
    }
    drop(found.patterns.insert(Kind::Cargo, patterns));
    Ok(())
}

fn go_directives(text: &str, keyword: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut block = false;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or_default().trim();
        if block {
            if line == ")" {
                block = false;
            } else if let Some(first) = line.split_whitespace().next() {
                items.push(first.trim_matches('"').to_owned());
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix(keyword)
            && rest.starts_with([' ', '\t', '('])
        {
            let rest = rest.trim();
            if rest == "(" {
                block = true;
            } else if let Some(first) = rest.split_whitespace().next() {
                items.push(first.trim_matches('"').to_owned());
            }
        }
    }
    items
}

fn go(root: &Path, found: &mut Found) -> Result<()> {
    let Some(text) = read(&root.join("go.work"))? else {
        return Ok(());
    };
    _ = found.kinds.insert(Kind::Go);
    let mut patterns = Vec::new();
    for dir in go_directives(&text, "use") {
        let path = normalize(&dir);
        let path = if path == "." { String::new() } else { path };
        let Some(module) = read(&root.join(&path).join("go.mod"))? else {
            continue;
        };
        let Some(name) = go_directives(&module, "module").into_iter().next() else {
            continue;
        };
        patterns.push(if path.is_empty() {
            ".".to_owned()
        } else {
            path.clone()
        });
        found.members.push(Member {
            path,
            name,
            kind: Kind::Go,
            deps: go_directives(&module, "require"),
        });
    }
    drop(found.patterns.insert(Kind::Go, patterns));
    Ok(())
}

pub(crate) fn pep503(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | '.') {
            dash = true;
        } else {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

fn requirement_name(spec: &str) -> Option<String> {
    let end = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(spec.len());
    let name = spec.get(..end)?.trim();
    (!name.is_empty()).then(|| pep503(name))
}

fn str_array(value: Option<&toml::Value>) -> Vec<&str> {
    value
        .and_then(toml::Value::as_array)
        .map_or_default(|items| items.iter().filter_map(toml::Value::as_str).collect())
}

fn grouped_specs(groups: Option<&toml::Value>) -> impl Iterator<Item = &str> {
    groups
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .flat_map(|group| str_array(Some(group)))
}

fn python_deps(
    project: &toml::Table,
    manifest: &toml::Table,
    lock: Option<&toml::Table>,
) -> Vec<String> {
    let uv = manifest.get("tool").and_then(|tool| tool.get("uv"));
    let mut specs = str_array(project.get("dependencies"));
    specs.extend(grouped_specs(project.get("optional-dependencies")));
    specs.extend(grouped_specs(manifest.get("dependency-groups")));
    specs.extend(str_array(uv.and_then(|uv| uv.get("dev-dependencies"))));
    specs.extend(str_array(
        manifest
            .get("build-system")
            .and_then(|build| build.get("requires")),
    ));
    let mut deps: Vec<String> = specs.into_iter().filter_map(requirement_name).collect();
    if has_built_dependencies(project) {
        let sources = uv
            .and_then(|uv| uv.get("sources"))
            .and_then(toml::Value::as_table);
        deps.extend(
            project
                .get("name")
                .and_then(toml::Value::as_str)
                .and_then(|name| locked_deps(lock?, &pep503(name)))
                .unwrap_or_else(|| {
                    sources
                        .into_iter()
                        .flat_map(toml::Table::keys)
                        .map(|name| pep503(name))
                        .collect()
                }),
        );
    }
    deps
}

fn has_built_dependencies(project: &toml::Table) -> bool {
    str_array(project.get("dynamic"))
        .iter()
        .any(|field| matches!(*field, "dependencies" | "optional-dependencies"))
}

fn locked_deps(lock: &toml::Table, member: &str) -> Option<Vec<String>> {
    let package = lock.get("package")?.as_array()?.iter().find(|package| {
        package.get("name").and_then(toml::Value::as_str) == Some(member)
            && package
                .get("source")
                .is_some_and(|source| source.get("registry").is_none())
    })?;
    let extras = package
        .get("optional-dependencies")
        .and_then(toml::Value::as_table);
    Some(
        package
            .get("dependencies")
            .into_iter()
            .chain(extras.into_iter().flat_map(toml::Table::values))
            .filter_map(toml::Value::as_array)
            .flatten()
            .filter_map(|dep| dep.get("name")?.as_str())
            .map(str::to_owned)
            .collect(),
    )
}

fn uv(root: &Path, found: &mut Found) -> Result<()> {
    let Some(manifest) = toml_file(&root.join("pyproject.toml"))? else {
        return Ok(());
    };
    let Some(workspace) = manifest
        .get("tool")
        .and_then(|t| t.get("uv"))
        .and_then(|u| u.get("workspace"))
        .and_then(toml::Value::as_table)
    else {
        return Ok(());
    };
    let list = |key: &str| -> Vec<String> {
        workspace
            .get(key)
            .and_then(toml::Value::as_array)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    };
    let mut patterns = list("members");
    patterns.extend(list("exclude").into_iter().map(|e| format!("!{e}")));
    _ = found.kinds.insert(Kind::Uv);
    let mut paths = expand(root, &patterns, "pyproject.toml")?;
    if manifest.contains_key("project") && !paths.iter().any(String::is_empty) {
        paths.insert(0, String::new());
    }
    let lock = std::cell::LazyCell::new(|| {
        read(&root.join("uv.lock"))
            .ok()??
            .parse::<toml::Table>()
            .ok()
    });
    for path in paths {
        let Some(member) = toml_file(&root.join(&path).join("pyproject.toml"))? else {
            continue;
        };
        let Some(project) = member.get("project").and_then(toml::Value::as_table) else {
            continue;
        };
        let Some(name) = project.get("name").and_then(toml::Value::as_str) else {
            continue;
        };
        found.members.push(Member {
            path,
            name: pep503(name),
            kind: Kind::Uv,
            deps: python_deps(
                project,
                &member,
                has_built_dependencies(project)
                    .then(|| lock.as_ref())
                    .flatten(),
            ),
        });
    }
    drop(found.patterns.insert(Kind::Uv, patterns));
    Ok(())
}

fn nx(root: &Path, found: &mut Found) -> Result<()> {
    if !root.join("nx.json").is_file() {
        return Ok(());
    }
    _ = found.tools.insert("nx");
    let mut walker = ignore::WalkBuilder::new(root);
    _ = walker
        .hidden(true)
        .filter_entry(|entry| entry.file_name() != "node_modules" && entry.file_name() != "dist");
    let mut any = false;
    for entry in walker.build().filter_map(Result::ok) {
        if entry.file_name() != "project.json" {
            continue;
        }
        let Some(dir) = entry.path().parent() else {
            continue;
        };
        let Some(project) = json(entry.path())? else {
            continue;
        };
        let path = relative(root, dir);
        let name = project
            .get("name")
            .and_then(Json::as_str)
            .map_or_else(|| last_segment(&path), str::to_owned);
        let deps = strings(project.get("implicitDependencies"))
            .into_iter()
            .filter(|d| !d.starts_with('!'))
            .collect();
        any = true;
        found.members.push(Member {
            path,
            name,
            kind: Kind::Nx,
            deps,
        });
    }
    if any {
        _ = found.kinds.insert(Kind::Nx);
    }
    Ok(())
}

pub(crate) fn declares(dir: &Path) -> bool {
    if dir.join("pnpm-workspace.yaml").is_file()
        || dir.join("go.work").is_file()
        || dir.join("nx.json").is_file()
    {
        return true;
    }
    let package = read(&dir.join("package.json"))
        .ok()
        .flatten()
        .is_some_and(|text| {
            serde_json::from_str::<Json>(&text).is_ok_and(|p| p.get("workspaces").is_some())
        });
    let cargo = read(&dir.join("Cargo.toml"))
        .ok()
        .flatten()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|t| t.contains_key("workspace"));
    let uv = read(&dir.join("pyproject.toml"))
        .ok()
        .flatten()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|t| {
            t.get("tool")
                .and_then(|t| t.get("uv"))
                .and_then(|u| u.get("workspace"))
                .is_some()
        });
    package || cargo || uv
}

pub(crate) fn find_root(start: &Path) -> Result<PathBuf> {
    let stop = crate::cli::git_toplevel(start).ok();
    let mut dir = Some(start);
    while let Some(current) = dir {
        if declares(current) {
            return Ok(current.to_path_buf());
        }
        if stop.as_deref() == Some(current) {
            break;
        }
        dir = current.parent();
    }
    bail!(
        "no workspace found from {}; rasp reads pnpm-workspace.yaml, package.json workspaces, Cargo.toml [workspace], go.work, uv [tool.uv.workspace] and nx.json",
        start.display()
    )
}

pub(crate) fn scan(root: &Path) -> Result<Found> {
    let mut found = Found::default();
    js(root, &mut found)?;
    cargo(root, &mut found)?;
    go(root, &mut found)?;
    uv(root, &mut found)?;
    nx(root, &mut found)?;
    if root.join("turbo.json").is_file() || root.join("turbo.jsonc").is_file() {
        _ = found.tools.insert("turbo");
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{go_directives, matches, pep503, requirement_name};

    #[test]
    fn parses_go_directives() {
        let work = "go 1.22\n\nuse (\n\t./api\n\t./lib // shared\n)\nuse ./tools\n";
        assert_eq!(
            go_directives(work, "use"),
            ["./api", "./lib", "./tools"],
            "use"
        );
        let module = "module example.com/api\n\nrequire example.com/lib v0.0.0\n";
        assert_eq!(
            go_directives(module, "module"),
            ["example.com/api"],
            "module"
        );
        assert_eq!(
            go_directives(module, "require"),
            ["example.com/lib"],
            "require"
        );
    }

    #[test]
    fn python_names_and_patterns() {
        assert_eq!(pep503("My_Pkg.Core"), "my-pkg-core", "pep503");
        assert_eq!(
            requirement_name("Foo_bar>=1; python_version>'3'").as_deref(),
            Some("foo-bar"),
            "req"
        );
        let patterns = vec!["packages/*".to_owned(), "!packages/legacy".to_owned()];
        assert!(matches(&patterns, "packages/a"), "one level");
        assert!(!matches(&patterns, "packages/a/b"), "not nested");
        assert!(!matches(&patterns, "packages/legacy"), "negated");
    }
}
