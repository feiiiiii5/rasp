use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value as Json, json};

use super::Workspace;
use super::detect::{self, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Template {
    Ts,
    Py,
    Rust,
}

impl Template {
    const fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Ts => &[Kind::Pnpm, Kind::Npm, Kind::Yarn, Kind::Bun],
            Self::Py => &[Kind::Uv],
            Self::Rust => &[Kind::Cargo],
        }
    }

    const fn default_parent(self) -> &'static str {
        match self {
            Self::Ts | Self::Py => "packages",
            Self::Rust => "crates",
        }
    }
}

fn infer(workspace: &Workspace) -> Result<Template> {
    let mut options = Vec::new();
    if workspace
        .managers
        .iter()
        .any(|k| k.is_js() && *k != Kind::Nx)
    {
        options.push(Template::Ts);
    }
    if workspace.managers.contains(&Kind::Cargo) {
        options.push(Template::Rust);
    }
    if workspace.managers.contains(&Kind::Uv) {
        options.push(Template::Py);
    }
    match options.as_slice() {
        [one] => Ok(*one),
        [] => bail!(
            "this workspace has no pnpm, npm, yarn, bun, Cargo or uv config to add a package to"
        ),
        _ => bail!("this workspace mixes several package managers; pass --template ts, py or rust"),
    }
}

fn patterns_for(workspace: &Workspace, template: Template) -> Option<(Kind, Vec<String>)> {
    template.kinds().iter().find_map(|kind| {
        workspace
            .patterns
            .get(kind)
            .map(|patterns| (*kind, patterns.clone()))
    })
}

fn unscoped(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn target_dir(patterns: &[String], template: Template, name: &str) -> String {
    let leaf = unscoped(name);
    patterns
        .iter()
        .filter(|p| !p.starts_with('!'))
        .find_map(|p| {
            let p = p.trim_start_matches("./").trim_end_matches('/');
            p.strip_suffix("/**")
                .or_else(|| p.strip_suffix("/*"))
                .filter(|base| !base.contains('*'))
                .map(|base| format!("{base}/{leaf}"))
        })
        .unwrap_or_else(|| format!("{}/{leaf}", template.default_parent()))
}

fn shared_scope(workspace: &Workspace) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for package in &workspace.packages {
        if let Some((scope, _)) = package.name.split_once('/')
            && scope.starts_with('@')
        {
            *counts.entry(scope).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(scope, _)| scope.to_owned())
}

fn write(root: &Path, relative: &str, content: &str, created: &mut Vec<String>) -> Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, content).with_context(|| format!("cannot write {}", path.display()))?;
    created.push(relative.to_owned());
    Ok(())
}

fn up(dir: &str) -> String {
    dir.split('/').map(|_| "..").collect::<Vec<_>>().join("/")
}

fn scaffold_ts(root: &Path, dir: &str, name: &str, created: &mut Vec<String>) -> Result<()> {
    let manifest = json!({
        "name": name,
        "version": "0.0.0",
        "private": true,
        "type": "module",
        "exports": { ".": "./src/index.ts" },
        "types": "./src/index.ts",
    });
    let mut text = serde_json::to_string_pretty(&manifest)?;
    text.push('\n');
    write(root, &format!("{dir}/package.json"), &text, created)?;
    let tsconfig = ["tsconfig.base.json", "tsconfig.json"]
        .iter()
        .find(|base| root.join(base).is_file())
        .map_or_else(
            || {
                json!({
                    "compilerOptions": {
                        "target": "ES2022",
                        "module": "ESNext",
                        "moduleResolution": "Bundler",
                        "strict": true,
                        "noEmit": true,
                        "skipLibCheck": true
                    },
                    "include": ["src"]
                })
            },
            |base| json!({ "extends": format!("{}/{base}", up(dir)), "include": ["src"] }),
        );
    let mut text = serde_json::to_string_pretty(&tsconfig)?;
    text.push('\n');
    write(root, &format!("{dir}/tsconfig.json"), &text, created)?;
    write(
        root,
        &format!("{dir}/src/index.ts"),
        &format!("export const name = \"{name}\";\n"),
        created,
    )
}

fn scaffold_rust(root: &Path, dir: &str, name: &str, created: &mut Vec<String>) -> Result<()> {
    let workspace_package = std::fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|t| {
            t.get("workspace")
                .and_then(|w| w.get("package"))
                .and_then(toml::Value::as_table)
                .cloned()
        })
        .unwrap_or_default();
    let mut text = format!("[package]\nname = \"{name}\"\n");
    for (key, fallback) in [("version", "\"0.1.0\""), ("edition", "\"2024\"")] {
        if workspace_package.contains_key(key) {
            _ = writeln!(text, "{key}.workspace = true");
        } else {
            _ = writeln!(text, "{key} = {fallback}");
        }
    }
    for key in ["license", "rust-version", "repository", "authors"] {
        if workspace_package.contains_key(key) {
            _ = writeln!(text, "{key}.workspace = true");
        }
    }
    text.push_str("\n[dependencies]\n");
    write(root, &format!("{dir}/Cargo.toml"), &text, created)?;
    write(
        root,
        &format!("{dir}/src/lib.rs"),
        &format!(
            "pub const NAME: &str = \"{name}\";\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn has_a_name() {{\n        assert_eq!(super::NAME, \"{name}\");\n    }}\n}}\n"
        ),
        created,
    )
}

fn scaffold_py(root: &Path, dir: &str, name: &str, created: &mut Vec<String>) -> Result<()> {
    let requires = std::fs::read_to_string(root.join("pyproject.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|t| {
            t.get("project")
                .and_then(|p| p.get("requires-python"))
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| ">=3.10".to_owned());
    let module = detect::pep503(name).replace('-', "_");
    let text = format!(
        "[project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrequires-python = \"{requires}\"\ndependencies = []\n\n[build-system]\nrequires = [\"hatchling\"]\nbuild-backend = \"hatchling.build\"\n"
    );
    write(root, &format!("{dir}/pyproject.toml"), &text, created)?;
    write(
        root,
        &format!("{dir}/src/{module}/__init__.py"),
        &format!("NAME = \"{name}\"\n"),
        created,
    )?;
    write(root, &format!("{dir}/src/{module}/py.typed"), "", created)
}

fn register_pnpm(root: &Path, dir: &str) -> Result<()> {
    let path = root.join("pnpm-workspace.yaml");
    let text = std::fs::read_to_string(&path)?;
    let lines: Vec<&str> = text.lines().collect();
    let entry = format!("  - \"{dir}\"");
    let Some(start) = lines.iter().position(|l| l.trim_end() == "packages:") else {
        let mut out = text.clone();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        _ = writeln!(out, "packages:\n{entry}");
        std::fs::write(&path, out)?;
        return Ok(());
    };
    let mut end = start + 1;
    while lines
        .get(end)
        .is_some_and(|l| l.trim().is_empty() || l.starts_with([' ', '\t', '-']))
    {
        end += 1;
    }
    while end > start + 1 && lines.get(end - 1).is_some_and(|l| l.trim().is_empty()) {
        end -= 1;
    }
    let indent = lines
        .get(start + 1..end)
        .and_then(|items| items.iter().find(|l| l.trim_start().starts_with('-')))
        .map_or("  ", |l| {
            l.get(..l.len() - l.trim_start().len()).unwrap_or("  ")
        });
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    out.insert(end, format!("{indent}- \"{dir}\""));
    let mut joined = out.join("\n");
    joined.push('\n');
    std::fs::write(&path, joined)?;
    Ok(())
}

fn register_package_json(root: &Path, dir: &str) -> Result<()> {
    let path = root.join("package.json");
    let mut package: Json = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let workspaces = package
        .get_mut("workspaces")
        .context("package.json has no workspaces")?;
    let list = if workspaces.is_array() {
        workspaces
    } else {
        workspaces
            .get_mut("packages")
            .context("package.json workspaces has no packages list")?
    };
    if let Some(items) = list.as_array_mut() {
        items.push(Json::String(dir.to_owned()));
    }
    let mut text = serde_json::to_string_pretty(&package)?;
    text.push('\n');
    std::fs::write(&path, text)?;
    Ok(())
}

fn register_toml(path: &Path, keys: &[&str], dir: &str) -> Result<()> {
    let text = std::fs::read_to_string(path)?;
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .with_context(|| format!("invalid {}", path.display()))?;
    let mut item = doc.as_item_mut();
    for key in keys {
        item = item
            .get_mut(key)
            .with_context(|| format!("{} has no {}", path.display(), keys.join(".")))?;
    }
    let Some(array) = item.as_array_mut() else {
        bail!("{} {} is not an array", path.display(), keys.join("."));
    };
    let multiline = text.contains(&format!(
        "{} = [\n",
        keys.last().copied().unwrap_or_default()
    ));
    array.push(dir);
    if multiline {
        for value in array.iter_mut() {
            value.decor_mut().set_prefix("\n  ");
            value.decor_mut().set_suffix("");
        }
        array.set_trailing("\n");
        array.set_trailing_comma(true);
    }
    std::fs::write(path, doc.to_string())?;
    Ok(())
}

fn register(root: &Path, kind: Kind, dir: &str) -> Result<String> {
    Ok(match kind {
        Kind::Pnpm => {
            register_pnpm(root, dir)?;
            "pnpm-workspace.yaml".to_owned()
        }
        Kind::Npm | Kind::Yarn | Kind::Bun => {
            register_package_json(root, dir)?;
            "package.json workspaces".to_owned()
        }
        Kind::Cargo => {
            register_toml(&root.join("Cargo.toml"), &["workspace", "members"], dir)?;
            "Cargo.toml [workspace] members".to_owned()
        }
        Kind::Uv => {
            register_toml(
                &root.join("pyproject.toml"),
                &["tool", "uv", "workspace", "members"],
                dir,
            )?;
            "pyproject.toml [tool.uv.workspace] members".to_owned()
        }
        Kind::Go | Kind::Nx => bail!("cannot register packages in {}", kind.label()),
    })
}

pub(crate) fn package(
    name: &str,
    template: Option<Template>,
    dir: Option<&Path>,
) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let workspace = Workspace::load(&cwd)?;
    let template = match template {
        Some(template) => template,
        None => infer(&workspace)?,
    };
    let Some((kind, patterns)) = patterns_for(&workspace, template) else {
        bail!(
            "this workspace has no {} workspace config to add the package to",
            match template {
                Template::Ts => "pnpm, npm, yarn or bun",
                Template::Py => "uv",
                Template::Rust => "Cargo",
            }
        );
    };
    let full_name = match template {
        Template::Ts if !name.starts_with('@') => shared_scope(&workspace)
            .map_or_else(|| name.to_owned(), |scope| format!("{scope}/{name}")),
        Template::Rust | Template::Py if name.contains('/') => {
            bail!(
                "`{name}` is not a valid {} package name",
                if template == Template::Rust {
                    "Cargo"
                } else {
                    "Python"
                }
            )
        }
        _ => name.to_owned(),
    };
    if workspace.packages.iter().any(|p| p.name == full_name) {
        bail!("the workspace already has a package named {full_name}");
    }
    let dir = dir.map_or_else(
        || target_dir(&patterns, template, &full_name),
        |d| {
            d.to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_owned()
        },
    );
    let absolute: PathBuf = workspace.root.join(&dir);
    if absolute
        .read_dir()
        .is_ok_and(|mut entries| entries.next().is_some())
    {
        bail!("{dir} already exists and is not empty");
    }
    let mut created = Vec::new();
    match template {
        Template::Ts => scaffold_ts(&workspace.root, &dir, &full_name, &mut created)?,
        Template::Rust => scaffold_rust(&workspace.root, &dir, &full_name, &mut created)?,
        Template::Py => scaffold_py(&workspace.root, &dir, &full_name, &mut created)?,
    }
    let registered = if detect::matches(&patterns, &dir) {
        None
    } else {
        Some(register(&workspace.root, kind, &dir)?)
    };
    let mut out = std::io::stdout().lock();
    writeln!(out, "created {full_name} in {dir}")?;
    for file in created {
        writeln!(out, "  {file}")?;
    }
    match registered {
        Some(config) => writeln!(out, "added {dir} to {config}")?,
        None => writeln!(out, "{dir} is already covered by the workspace globs")?,
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{Template, target_dir, up};

    #[test]
    fn picks_directories() {
        let patterns = vec!["apps/*".to_owned(), "packages/**".to_owned()];
        assert_eq!(
            target_dir(&patterns, Template::Ts, "@acme/ui"),
            "apps/ui",
            "first glob"
        );
        assert_eq!(
            target_dir(&[], Template::Rust, "core"),
            "crates/core",
            "default"
        );
        assert_eq!(up("packages/ui"), "../..", "up");
    }
}
