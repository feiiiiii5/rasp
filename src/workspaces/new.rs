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
    crate::write::replace(&path, content)
        .with_context(|| format!("cannot write {}", path.display()))?;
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
    let workspace_package = crate::engine::read_text(root.join("Cargo.toml"))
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
    let requires = crate::engine::read_text(root.join("pyproject.toml"))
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

struct Registration {
    path: PathBuf,
    text: String,
    label: &'static str,
}

fn registration(root: &Path, kind: Kind, dir: &str) -> Result<Registration> {
    let (file, label) = match kind {
        Kind::Pnpm => ("pnpm-workspace.yaml", "pnpm-workspace.yaml"),
        Kind::Npm | Kind::Yarn | Kind::Bun => ("package.json", "package.json workspaces"),
        Kind::Cargo => ("Cargo.toml", "Cargo.toml [workspace] members"),
        Kind::Uv => (
            "pyproject.toml",
            "pyproject.toml [tool.uv.workspace] members",
        ),
        Kind::Go | Kind::Nx => bail!("cannot register packages in {}", kind.label()),
    };
    let path = root.join(file);
    let current = crate::engine::read_text(&path)?;
    let text = match kind {
        Kind::Pnpm => pnpm_entry(&current, dir)?,
        Kind::Cargo => toml_entry(&path, &current, &["workspace", "members"], dir)?,
        Kind::Uv => toml_entry(
            &path,
            &current,
            &["tool", "uv", "workspace", "members"],
            dir,
        )?,
        _ => package_json_entry(&current, dir)?,
    };
    Ok(Registration { path, text, label })
}

fn part<R: std::slice::SliceIndex<str, Output = str>>(text: &str, range: R) -> &str {
    text.get(range).unwrap_or_default()
}

fn pnpm_packages(text: &str) -> Result<Vec<String>> {
    let doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(text).context("invalid pnpm-workspace.yaml")?;
    let Some(items) = doc.get("packages") else {
        return Ok(Vec::new());
    };
    let items = items
        .as_sequence()
        .context("pnpm-workspace.yaml packages is not a list")?;
    Ok(items
        .iter()
        .map(|item| item.as_str().unwrap_or_default().to_owned())
        .collect())
}

fn pnpm_entry(text: &str, dir: &str) -> Result<String> {
    let mut expected = pnpm_packages(text)?;
    expected.push(dir.to_owned());
    let edited = add_pnpm_package(text, dir)?;
    if pnpm_packages(&edited).ok().as_ref() != Some(&expected) {
        bail!("rasp could not add {dir} to pnpm-workspace.yaml; add it to packages by hand");
    }
    Ok(edited)
}

fn styled(dir: &str, quote: Option<u8>) -> String {
    let plain = dir.starts_with(|c: char| c.is_ascii_alphanumeric())
        && dir
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
    match quote {
        Some(b'\'') => format!("'{dir}'"),
        None if plain => dir.to_owned(),
        _ => format!("\"{dir}\""),
    }
}

fn packages_key(text: &str) -> Option<(usize, usize)> {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("packages") {
            let after = rest.trim_start_matches([' ', '\t']);
            if let Some(value) = after.strip_prefix(':')
                && (value.is_empty() || value.starts_with([' ', '\t', '\n', '\r']))
            {
                return Some((offset, offset + line.len() - value.len()));
            }
        }
        offset += line.len();
    }
    None
}

fn add_pnpm_package(text: &str, dir: &str) -> Result<String> {
    let Some((key, value)) = packages_key(text) else {
        let mut out = text.to_owned();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        _ = writeln!(out, "packages:\n  - {}", styled(dir, Some(b'"')));
        return Ok(out);
    };
    let line_end = part(text, value..)
        .find('\n')
        .map_or(text.len(), |at| value + at);
    let rest = part(text, value..line_end).trim_start();
    if rest.starts_with('[') {
        return add_to_flow(
            text,
            value + part(text, value..).find('[').unwrap_or(0),
            dir,
        );
    }
    if !rest.trim_end().is_empty() && !rest.starts_with('#') {
        bail!("pnpm-workspace.yaml packages is not a list rasp can edit; add {dir} to it by hand");
    }
    Ok(add_to_block(text, key, dir))
}

fn add_to_block(text: &str, key: usize, dir: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = part(text, ..key).matches('\n').count();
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
    let first = lines
        .get(start + 1..end)
        .and_then(|items| items.iter().find(|l| l.trim_start().starts_with('-')));
    let indent = first.map_or("  ", |l| {
        l.get(..l.len() - l.trim_start().len()).unwrap_or("  ")
    });
    let quote = first.map_or(Some(b'"'), |l| {
        l.trim_start()
            .trim_start_matches('-')
            .trim_start()
            .bytes()
            .next()
            .filter(|c| matches!(c, b'"' | b'\''))
    });
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    out.insert(end, format!("{indent}- {}", styled(dir, quote)));
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

fn add_to_flow(text: &str, open: usize, dir: &str) -> Result<String> {
    let bytes = text.as_bytes();
    let mut at = open + 1;
    let mut last_end = open + 1;
    let mut last = b'[';
    let mut quote = None;
    let mut first = true;
    let mut close = None;
    while let Some(&c) = bytes.get(at) {
        match c {
            b']' => {
                close = Some(at);
                break;
            }
            b'[' | b'{' => bail!(
                "pnpm-workspace.yaml packages is not a list rasp can edit; add {dir} to it by hand"
            ),
            b'#' if at
                .checked_sub(1)
                .and_then(|before| bytes.get(before))
                .is_some_and(u8::is_ascii_whitespace) =>
            {
                at = part(text, at..).find('\n').map_or(text.len(), |n| at + n);
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {}
            b'"' | b'\'' => {
                let mut end = at + 1;
                while let Some(&d) = bytes.get(end) {
                    if c == b'"' && d == b'\\' {
                        end += 2;
                        continue;
                    }
                    if d == c {
                        if c == b'\'' && bytes.get(end + 1) == Some(&b'\'') {
                            end += 2;
                            continue;
                        }
                        break;
                    }
                    end += 1;
                }
                if first {
                    quote = Some(c);
                    first = false;
                }
                at = end + 1;
                last = c;
                last_end = at;
                continue;
            }
            _ => {
                if first && c != b',' {
                    quote = None;
                    first = false;
                }
                last = c;
                last_end = at + 1;
            }
        }
        at += 1;
    }
    let Some(close) = close else {
        bail!("pnpm-workspace.yaml has an unclosed packages list");
    };
    if first {
        return Ok(format!(
            "{}{}{}",
            part(text, ..=open),
            styled(dir, Some(b'"')),
            part(text, close..)
        ));
    }
    let item = styled(dir, quote);
    let trailing = last == b',';
    let close_line = part(text, ..close).rfind('\n').map_or(0, |n| n + 1);
    if close_line > open && part(text, close_line..close).trim().is_empty() {
        let item_line = part(text, ..last_end).rfind('\n').map_or(0, |n| n + 1);
        let indent = if item_line > open {
            let line = part(text, item_line..);
            part(
                line,
                ..line.len() - line.trim_start_matches([' ', '\t']).len(),
            )
        } else {
            "  "
        };
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        return Ok(format!(
            "{}{}{}{indent}{item}{}{newline}{}",
            part(text, ..last_end),
            if trailing { "" } else { "," },
            part(text, last_end..close_line),
            if trailing { "," } else { "" },
            part(text, close_line..)
        ));
    }
    let inside = part(text, open..close);
    let spaced = inside.contains(", ") || !inside.contains(',');
    let gap = if spaced { " " } else { "" };
    Ok(if trailing {
        format!(
            "{}{gap}{item},{}",
            part(text, ..last_end),
            part(text, last_end..)
        )
    } else {
        format!(
            "{},{gap}{item}{}",
            part(text, ..last_end),
            part(text, last_end..)
        )
    })
}

fn package_json_entry(text: &str, dir: &str) -> Result<String> {
    let mut package: Json = serde_json::from_str(text)?;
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
    Ok(text)
}

fn toml_entry(path: &Path, text: &str, keys: &[&str], dir: &str) -> Result<String> {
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
    Ok(doc.to_string())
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
    let registration = if detect::matches(&patterns, &dir) {
        None
    } else {
        Some(registration(&workspace.root, kind, &dir)?)
    };
    let mut created = Vec::new();
    match template {
        Template::Ts => scaffold_ts(&workspace.root, &dir, &full_name, &mut created)?,
        Template::Rust => scaffold_rust(&workspace.root, &dir, &full_name, &mut created)?,
        Template::Py => scaffold_py(&workspace.root, &dir, &full_name, &mut created)?,
    }
    if let Some(registration) = &registration {
        crate::write::replace(&registration.path, &registration.text)?;
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "created {full_name} in {dir}")?;
    crate::footer::say(format!(
        "Created {}",
        crate::style::plural(created.len(), "file")
    ));
    for file in created {
        writeln!(out, "  {file}")?;
    }
    match registration {
        Some(registration) => writeln!(out, "added {dir} to {}", registration.label)?,
        None => writeln!(out, "{dir} is already covered by the workspace globs")?,
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{Template, pnpm_entry, target_dir, up};

    fn added(before: &str) -> String {
        pnpm_entry(before, "tools/docs").unwrap()
    }

    #[test]
    fn appends_inside_a_flow_list() {
        assert_eq!(
            added("packages: [\"packages/*\", \"apps/*\"]\n"),
            "packages: [\"packages/*\", \"apps/*\", \"tools/docs\"]\n"
        );
        assert_eq!(
            added("packages: ['packages/*','apps/*']\n"),
            "packages: ['packages/*','apps/*','tools/docs']\n"
        );
        assert_eq!(
            added("packages: [packages/*, apps/*]\n"),
            "packages: [packages/*, apps/*, tools/docs]\n"
        );
        assert_eq!(
            added("packages: [ \"apps/*\", ]\n"),
            "packages: [ \"apps/*\", \"tools/docs\", ]\n"
        );
    }

    #[test]
    fn fills_an_empty_list() {
        assert_eq!(added("packages: []\n"), "packages: [\"tools/docs\"]\n");
        assert_eq!(
            added("packages: [ ]\nonlyBuiltDependencies: [esbuild]\n"),
            "packages: [\"tools/docs\"]\nonlyBuiltDependencies: [esbuild]\n"
        );
        assert_eq!(
            added("catalog:\n  react: ^19\n"),
            "catalog:\n  react: ^19\npackages:\n  - \"tools/docs\"\n"
        );
    }

    #[test]
    fn appends_a_line_to_a_multi_line_flow_list() {
        assert_eq!(
            added("packages: [\n  \"packages/*\",\n  \"apps/*\"\n]\n"),
            "packages: [\n  \"packages/*\",\n  \"apps/*\",\n  \"tools/docs\"\n]\n"
        );
        assert_eq!(
            added("packages: [\n    'apps/*',\n]\n"),
            "packages: [\n    'apps/*',\n    'tools/docs',\n]\n"
        );
        assert_eq!(
            added("packages: [\n  \"apps/*\" # apps\n  # more later\n]\n"),
            "packages: [\n  \"apps/*\", # apps\n  # more later\n  \"tools/docs\"\n]\n"
        );
    }

    #[test]
    fn keeps_comments_around_the_key() {
        assert_eq!(
            added("# workspace\npackages: # globs\n  - 'apps/*'\n# end\n"),
            "# workspace\npackages: # globs\n  - 'apps/*'\n  - 'tools/docs'\n# end\n"
        );
        assert_eq!(
            added("# packages: [\"no\"]\npackages: [\"apps/*\"] # globs, ]\n"),
            "# packages: [\"no\"]\npackages: [\"apps/*\", \"tools/docs\"] # globs, ]\n"
        );
        assert_eq!(
            added("packages:\n  - apps/*\n\ncatalog: {}\n"),
            "packages:\n  - apps/*\n  - tools/docs\n\ncatalog: {}\n"
        );
    }

    #[test]
    fn refuses_lists_it_cannot_edit() {
        for text in [
            "packages: apps/*\n",
            "packages: [\"apps/*\"\n",
            "packages: [[\"apps/*\"]]\n",
            "base: &globs [\"apps/*\"]\npackages: *globs\n",
        ] {
            assert!(pnpm_entry(text, "tools/docs").is_err(), "{text}");
        }
    }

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
