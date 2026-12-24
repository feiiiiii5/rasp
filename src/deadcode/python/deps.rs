use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use rayon::prelude::*;
use ruff_python_ast::statement_visitor::{StatementVisitor, walk_stmt};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use super::super::report::Finding;
use super::declared::{Dependency, Project, Settings};

pub(crate) fn normalize(name: &str) -> String {
    name.to_lowercase().replace(['-', '.'], "_")
}

fn site_packages(root: &Path) -> Vec<PathBuf> {
    let mut envs: Vec<PathBuf> = [".venv", "venv", "env", ".env"]
        .iter()
        .map(|d| root.join(d))
        .collect();
    if let Some(virtual_env) = std::env::var_os("VIRTUAL_ENV") {
        envs.insert(0, PathBuf::from(virtual_env));
    }
    let mut out = Vec::new();
    for env in envs {
        for lib in ["lib", "Lib", "lib64"] {
            let Ok(read) = std::fs::read_dir(env.join(lib)) else {
                continue;
            };
            for entry in read.flatten() {
                let site = entry.path().join("site-packages");
                if site.is_dir() {
                    out.push(site);
                }
            }
            let direct = env.join(lib).join("site-packages");
            if direct.is_dir() {
                out.push(direct);
            }
        }
    }
    out
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "wheel RECORD paths are case sensitive"
)]
fn installed(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for site in site_packages(root) {
        let Ok(read) = std::fs::read_dir(&site) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name
                .strip_suffix(".dist-info")
                .or_else(|| name.strip_suffix(".egg-info"))
            else {
                continue;
            };
            let metadata = std::fs::read_to_string(path.join("METADATA"))
                .or_else(|_| std::fs::read_to_string(path.join("PKG-INFO")))
                .unwrap_or_default();
            let package = metadata
                .lines()
                .find_map(|l| l.strip_prefix("Name:"))
                .map_or_else(
                    || stem.split('-').next().unwrap_or(stem).to_owned(),
                    |n| n.trim().to_owned(),
                );
            let mut modules: BTreeSet<String> = std::fs::read_to_string(path.join("top_level.txt"))
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            if modules.is_empty() {
                for line in std::fs::read_to_string(path.join("RECORD"))
                    .unwrap_or_default()
                    .lines()
                {
                    let file = line.split(',').next().unwrap_or("");
                    let top = file.split('/').next().unwrap_or("");
                    if top.is_empty()
                        || top.ends_with(".dist-info")
                        || top.ends_with(".data")
                        || top == ".."
                        || top == "__pycache__"
                    {
                        continue;
                    }
                    let module = top.strip_suffix(".py").unwrap_or(top);
                    if file.contains('/') || file.ends_with(".py") {
                        _ = modules.insert(module.to_owned());
                    }
                }
            }
            if modules.is_empty() {
                _ = modules.insert(normalize(&package));
            }
            map.entry(normalize(&package)).or_default().extend(modules);
        }
    }
    map
}

fn has_python_files(dir: &Path, deep: bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|ext| ext == "py")
            || (deep && path.is_dir() && has_python_files(&path, deep))
    })
}

fn first_party(root: &Path, project: &Project) -> BTreeSet<String> {
    let mut out = project.settings.known_first_party.clone();
    out.extend(project.name.clone());
    for source in [root.to_path_buf(), root.join("src")] {
        let Ok(read) = std::fs::read_dir(&source) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if has_python_files(&path, project.settings.namespace_packages) {
                    _ = out.insert(name);
                }
            } else if let Some(stem) = name.strip_suffix(".py") {
                _ = out.insert(stem.to_owned());
            }
        }
    }
    out
}

#[derive(Debug)]
struct ImportSite {
    module: String,
    file: String,
    line: usize,
    col: usize,
    ignored: Vec<String>,
}

#[derive(Default)]
struct Imports {
    found: Vec<(String, u32)>,
    importers: BTreeSet<String>,
    typing: BTreeSet<String>,
}

impl Imports {
    fn add(&mut self, module: &str, start: u32) {
        let top = module.split('.').next().unwrap_or_default();
        self.found.push((top.to_owned(), start));
    }

    fn only_for_type_checkers(&self, test: &Expr) -> bool {
        match test {
            Expr::Name(name) => name.id == "TYPE_CHECKING",
            Expr::Attribute(attribute) => {
                attribute.attr.as_str() == "TYPE_CHECKING"
                    && matches!(&*attribute.value, Expr::Name(name) if self.typing.contains(name.id.as_str()))
            }
            _ => false,
        }
    }

    fn imported_by_call<'a>(&self, value: &'a Expr) -> Option<&'a str> {
        let call = value.as_call_expr()?;
        let function = match &*call.func {
            Expr::Name(name) => name.id.to_string(),
            Expr::Attribute(attribute) => {
                format!("{}.{}", attribute.value.as_name_expr()?.id, attribute.attr)
            }
            _ => return None,
        };
        if !self.importers.contains(&function) {
            return None;
        }
        let module = call.arguments.args.first()?.as_string_literal_expr()?;
        Some(module.value.to_str())
    }
}

impl<'a> StatementVisitor<'a> for Imports {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let start = stmt.start().to_u32();
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    self.add(alias.name.as_str(), alias.start().to_u32());
                    let name = alias.asname.as_ref().unwrap_or(&alias.name);
                    match alias.name.as_str() {
                        "importlib" => {
                            _ = self.importers.insert(format!("{name}.import_module"));
                        }
                        "typing" => _ = self.typing.insert(name.to_string()),
                        _ => {}
                    }
                }
            }
            Stmt::ImportFrom(import) => {
                if let Some(module) = import.module.as_ref().filter(|_| import.level == 0) {
                    self.add(module.as_str(), start);
                    if module.as_str() == "importlib" {
                        self.importers.extend(
                            import
                                .names
                                .iter()
                                .filter(|alias| alias.name.as_str() == "import_module")
                                .map(|alias| {
                                    alias.asname.as_ref().unwrap_or(&alias.name).to_string()
                                }),
                        );
                    }
                }
            }
            Stmt::Expr(expression) => {
                if let Some(module) = self.imported_by_call(&expression.value) {
                    self.add(module, start);
                }
            }
            Stmt::If(guard) if self.only_for_type_checkers(&guard.test) => {}
            _ => walk_stmt(self, stmt),
        }
    }
}

fn position(source: &str, offset: u32) -> (usize, usize) {
    let before = source.get(..offset as usize).unwrap_or("");
    let line = before.matches('\n').count() + 1;
    let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    (line, col)
}

static IGNORE: LazyLock<Option<regex::Regex>> =
    LazyLock::new(|| regex::Regex::new(r"#\s*deptry:\s*ignore(?:\[([A-Z0-9,\s]+)\])?").ok());

fn ignored_rules(source: &str, line: usize) -> Vec<String> {
    let text = source.lines().nth(line - 1).unwrap_or_default();
    IGNORE
        .as_ref()
        .and_then(|pattern| pattern.captures(text))
        .map_or_default(|found| {
            found.get(1).map_or_else(
                || vec!["ALL".to_owned()],
                |rules| {
                    let rules = rules.as_str().split(',');
                    rules.map(|rule| rule.trim().to_owned()).collect()
                },
            )
        })
}

fn notebook_code(raw: &str) -> String {
    let Ok(notebook) = serde_json::from_str::<serde_json::Value>(raw) else {
        return String::new();
    };
    let mut out = String::new();
    for cell in notebook
        .get("cells")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        if cell.get("cell_type").and_then(serde_json::Value::as_str) != Some("code") {
            continue;
        }
        let text = match cell.get("source") {
            Some(serde_json::Value::Array(lines)) => lines
                .iter()
                .filter_map(serde_json::Value::as_str)
                .collect::<String>(),
            Some(serde_json::Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        for line in text.lines() {
            let trimmed = line.trim_start();
            if !(trimmed.starts_with('%') || trimmed.starts_with('!')) {
                out.push_str(line);
            }
            out.push('\n');
        }
    }
    out
}

fn imports(root: &Path, cwd: &Path, exclude: &[regex::Regex], notebooks: bool) -> Vec<ImportSite> {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .build();
    let files: Vec<PathBuf> = walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
        .map(ignore::DirEntry::into_path)
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e == "py" || (notebooks && e == "ipynb"))
        })
        .filter(|p| {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            !exclude.iter().any(|r| r.is_match(&rel))
        })
        .collect();
    let mut sites: Vec<ImportSite> = files
        .par_iter()
        .flat_map_iter(|path| {
            let raw = super::read_source(path).unwrap_or_default();
            let source = if path.extension().is_some_and(|e| e == "ipynb") {
                notebook_code(&raw)
            } else {
                raw
            };
            let mut visitor = Imports::default();
            if let Ok(parsed) = ruff_python_parser::parse_module(&source) {
                visitor.visit_body(&parsed.syntax().body);
            }
            let file = path
                .strip_prefix(cwd)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            visitor
                .found
                .into_iter()
                .map(|(module, start)| {
                    let (line, col) = position(&source, start);
                    ImportSite {
                        module,
                        file: file.clone(),
                        line,
                        col,
                        ignored: ignored_rules(&source, line),
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();
    sites.sort_by(|a, b| (&a.file, a.line, a.col).cmp(&(&b.file, b.line, b.col)));
    sites
}

fn providers<'a>(
    dependencies: &'a [Dependency],
    installed: &BTreeMap<String, BTreeSet<String>>,
    settings: &Settings,
) -> BTreeMap<String, Vec<&'a str>> {
    let mut out: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for dependency in dependencies {
        let key = normalize(&dependency.name);
        let mut modules = BTreeSet::new();
        if let Some(mapped) = settings.module_map.get(&key) {
            modules.extend(mapped.iter().cloned());
        } else if let Some(found) = installed.get(&key) {
            modules.extend(found.iter().cloned());
        } else {
            _ = modules.insert(dependency.name.replace('-', "_").to_lowercase());
        }
        if installed.contains_key(&key) {
            _ = modules.insert(key);
        }
        for module in modules {
            out.entry(module).or_default().push(&dependency.name);
        }
    }
    out
}

fn known_module(name: &str) -> bool {
    ruff_python_stdlib::sys::is_known_standard_library(13, name)
        || ruff_python_stdlib::sys::is_builtin_module(13, name)
}

pub(crate) fn analyze(root: &Path, cwd: &Path) -> Vec<Finding> {
    let project = super::declared::read(root, cwd);
    let Some(declared) = &project.declared else {
        return Vec::new();
    };
    let settings = &project.settings;
    let installed = installed(root);
    let local = first_party(root, &project);
    let exclude: Vec<regex::Regex> = settings
        .exclude
        .iter()
        .filter_map(|p| regex::Regex::new(&format!("^(?:{p})")).ok())
        .collect();
    let main = providers(&declared.main, &installed, settings);
    let dev = providers(&declared.dev, &installed, settings);
    let installed_modules: BTreeSet<&String> = installed.values().flatten().collect();
    let ignored = |rule: &str, name: &str| {
        settings.ignore.contains(rule)
            || settings
                .per_rule
                .get(rule)
                .is_some_and(|names| names.contains(name))
    };
    let mut findings = Vec::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for site in imports(root, cwd, &exclude, !settings.ignore_notebooks) {
        let module = site.module.as_str();
        if let Some(packages) = main.get(module) {
            used.extend(packages);
            continue;
        }
        if module.is_empty()
            || module == "__future__"
            || local.contains(module)
            || known_module(module)
        {
            continue;
        }
        let present =
            installed.contains_key(&normalize(module)) || installed_modules.contains(&site.module);
        let (code, reason) = match dev.get(module) {
            Some(packages) if packages.len() > 1 && !present => continue,
            Some(_) => ("DEP004", "but declared as a dev dependency"),
            None if present => ("DEP003", "but it is a transitive dependency"),
            None => ("DEP001", "but missing from the dependency definitions"),
        };
        if ignored(code, module)
            || site
                .ignored
                .iter()
                .any(|rule| rule == code || rule == "ALL")
        {
            continue;
        }
        findings.push(Finding {
            lang: "python",
            file: site.file.clone(),
            line: site.line,
            col: Some(site.col),
            last_line: site.line,
            code: code.to_owned(),
            kind: "dependency".to_owned(),
            name: module.to_owned(),
            message: format!("'{module}' imported {reason}"),
            confidence: None,
        });
    }
    let mut seen = BTreeSet::new();
    for dependency in &declared.main {
        let name = dependency.name.as_str();
        if !seen.insert((name, &dependency.file, dependency.line)) {
            continue;
        }
        let unused = !used.contains(name);
        for (code, applies, reason) in [
            (
                "DEP002",
                unused,
                "defined as a dependency but not used in the codebase",
            ),
            (
                "DEP005",
                known_module(name),
                "is defined as a dependency but it is included in the Python standard library.",
            ),
        ] {
            if !applies || ignored(code, name) {
                continue;
            }
            findings.push(Finding {
                lang: "python",
                file: dependency.file.clone(),
                line: dependency.line,
                col: None,
                last_line: dependency.line,
                code: code.to_owned(),
                kind: "dependency".to_owned(),
                name: name.to_owned(),
                message: format!("'{name}' {reason}"),
                confidence: None,
            });
        }
    }
    findings
}
