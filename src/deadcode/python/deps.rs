use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use ruff_python_ast::Stmt;
use ruff_python_ast::statement_visitor::{StatementVisitor, walk_stmt};
use ruff_text_size::Ranged;

use super::super::report::Finding;

#[derive(Debug, Default)]
struct Declared {
    main: BTreeMap<String, usize>,
    dev: BTreeMap<String, usize>,
    file: String,
}

#[derive(Debug, Default)]
struct DeptryConfig {
    ignore: BTreeSet<String>,
    per_rule: BTreeMap<String, BTreeSet<String>>,
    known_first_party: BTreeSet<String>,
    exclude: Vec<String>,
    module_map: BTreeMap<String, Vec<String>>,
}

pub(crate) fn normalize(name: &str) -> String {
    name.to_lowercase().replace(['-', '.'], "_")
}

fn requirement_name(spec: &str) -> Option<String> {
    let spec = spec.trim();
    if spec.is_empty() || spec.starts_with('#') || spec.starts_with('-') {
        return None;
    }
    let end = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(spec.len());
    let name = spec.get(..end)?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn line_of(text: &str, needle: &str) -> usize {
    let quoted = [
        format!("\"{needle}"),
        format!("'{needle}"),
        format!("{needle} ="),
        format!("{needle}="),
    ];
    text.lines()
        .position(|l| {
            let t = l.trim_start();
            quoted
                .iter()
                .any(|q| t.starts_with(q.as_str()) || l.contains(&format!("\"{needle}")))
        })
        .map_or(1, |i| i + 1)
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value.and_then(toml::Value::as_array).map_or_default(|a| {
        a.iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

#[expect(clippy::too_many_lines, reason = "one pass over every manifest format")]
fn declared(root: &Path, cwd: &Path) -> (Declared, DeptryConfig) {
    let mut out = Declared::default();
    let mut config = DeptryConfig {
        exclude: [
            "venv",
            r"\.venv",
            r"\.direnv",
            "tests",
            r"\.git",
            "setup\\.py",
        ]
        .map(str::to_owned)
        .to_vec(),
        ..DeptryConfig::default()
    };
    let path = root.join("pyproject.toml");
    let text = crate::engine::read_text(&path).unwrap_or_default();
    let doc = text.parse::<toml::Table>().unwrap_or_default();
    out.file = path
        .strip_prefix(cwd)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
    let add = |map: &mut BTreeMap<String, usize>, spec: &str| {
        if let Some(name) = requirement_name(spec) {
            let line = line_of(&text, &name);
            _ = map.entry(name).or_insert(line);
        }
    };
    if let Some(project) = doc.get("project") {
        for spec in strings(project.get("dependencies")) {
            add(&mut out.main, &spec);
        }
        if let Some(optional) = project
            .get("optional-dependencies")
            .and_then(toml::Value::as_table)
        {
            for group in optional.values() {
                for spec in strings(Some(group)) {
                    add(&mut out.main, &spec);
                }
            }
        }
    }
    if let Some(groups) = doc.get("dependency-groups").and_then(toml::Value::as_table) {
        for group in groups.values() {
            for spec in strings(Some(group)) {
                add(&mut out.dev, &spec);
            }
        }
    }
    let tool = doc.get("tool");
    if let Some(poetry) = tool.and_then(|t| t.get("poetry")) {
        if let Some(deps) = poetry.get("dependencies").and_then(toml::Value::as_table) {
            for name in deps.keys().filter(|k| *k != "python") {
                let line = line_of(&text, name);
                _ = out.main.entry(name.clone()).or_insert(line);
            }
        }
        if let Some(deps) = poetry
            .get("dev-dependencies")
            .and_then(toml::Value::as_table)
        {
            for name in deps.keys() {
                let line = line_of(&text, name);
                _ = out.dev.entry(name.clone()).or_insert(line);
            }
        }
        if let Some(groups) = poetry.get("group").and_then(toml::Value::as_table) {
            for group in groups.values() {
                if let Some(deps) = group.get("dependencies").and_then(toml::Value::as_table) {
                    for name in deps.keys() {
                        let line = line_of(&text, name);
                        _ = out.dev.entry(name.clone()).or_insert(line);
                    }
                }
            }
        }
    }
    for spec in strings(
        tool.and_then(|t| t.get("uv"))
            .and_then(|u| u.get("dev-dependencies")),
    ) {
        add(&mut out.dev, &spec);
    }
    if let Some(groups) = tool
        .and_then(|t| t.get("pdm"))
        .and_then(|p| p.get("dev-dependencies"))
        .and_then(toml::Value::as_table)
    {
        for group in groups.values() {
            for spec in strings(Some(group)) {
                add(&mut out.dev, &spec);
            }
        }
    }
    if out.main.is_empty() && out.dev.is_empty() {
        for (name, dev) in [
            ("requirements.txt", false),
            ("requirements.in", false),
            ("requirements-dev.txt", true),
            ("dev-requirements.txt", true),
            ("requirements-test.txt", true),
            ("requirements_dev.txt", true),
        ] {
            let path = root.join(name);
            let Ok(reqs) = crate::engine::read_text(&path) else {
                continue;
            };
            if out.file.ends_with("pyproject.toml") && text.is_empty() {
                out.file = path
                    .strip_prefix(cwd)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
            }
            for (index, line) in reqs.lines().enumerate() {
                if let Some(req) = requirement_name(line) {
                    let map = if dev { &mut out.dev } else { &mut out.main };
                    _ = map.entry(req).or_insert(index + 1);
                }
            }
        }
    }
    if let Some(deptry) = tool.and_then(|t| t.get("deptry")) {
        config.ignore = strings(deptry.get("ignore")).into_iter().collect();
        config.known_first_party = strings(deptry.get("known_first_party"))
            .into_iter()
            .collect();
        if deptry.get("exclude").is_some() {
            config.exclude = strings(deptry.get("exclude"));
        }
        config.exclude.extend(strings(deptry.get("extend_exclude")));
        if let Some(rules) = deptry
            .get("per_rule_ignores")
            .and_then(toml::Value::as_table)
        {
            for (rule, names) in rules {
                drop(
                    config
                        .per_rule
                        .insert(rule.clone(), strings(Some(names)).into_iter().collect()),
                );
            }
        }
        if let Some(map) = deptry
            .get("package_module_name_map")
            .and_then(toml::Value::as_table)
        {
            for (package, modules) in map {
                let list = match modules {
                    toml::Value::String(s) => vec![s.clone()],
                    other => strings(Some(other)),
                };
                drop(config.module_map.insert(normalize(package), list));
            }
        }
    }
    (out, config)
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

fn first_party(root: &Path, config: &DeptryConfig) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = config.known_first_party.clone();
    let Ok(read) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && path.join("__init__.py").is_file() {
            _ = out.insert(name);
        } else if let Some(stem) = name.strip_suffix(".py") {
            _ = out.insert(stem.to_owned());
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
}

struct Imports<'s> {
    source: &'s str,
    found: Vec<(String, usize, usize)>,
}

impl Imports<'_> {
    fn position(&self, offset: u32) -> (usize, usize) {
        let before = self.source.get(..offset as usize).unwrap_or("");
        let line = before.matches('\n').count() + 1;
        let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
        (line, col)
    }
}

impl<'a> StatementVisitor<'a> for Imports<'_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Import(i) => {
                for alias in &i.names {
                    let (line, col) = self.position(alias.start().to_u32());
                    let top = alias
                        .name
                        .as_str()
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .to_owned();
                    self.found.push((top, line, col));
                }
            }
            Stmt::ImportFrom(i) if i.level == 0 => {
                if let Some(module) = &i.module {
                    let (line, col) = self.position(stmt.start().to_u32());
                    let top = module.as_str().split('.').next().unwrap_or("").to_owned();
                    self.found.push((top, line, col));
                }
            }
            _ => walk_stmt(self, stmt),
        }
    }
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

fn imports(root: &Path, cwd: &Path, exclude: &[regex::Regex]) -> Vec<ImportSite> {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .build();
    let files: Vec<PathBuf> = walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
        .map(ignore::DirEntry::into_path)
        .filter(|p| p.extension().is_some_and(|e| e == "py" || e == "ipynb"))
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
            let raw = std::fs::read_to_string(path).unwrap_or_default();
            let source = if path.extension().is_some_and(|e| e == "ipynb") {
                notebook_code(&raw)
            } else {
                raw
            };
            let mut visitor = Imports {
                source: &source,
                found: Vec::new(),
            };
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
                .map(|(module, line, col)| ImportSite {
                    module,
                    file: file.clone(),
                    line,
                    col,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    sites.sort_by(|a, b| (&a.file, a.line, a.col).cmp(&(&b.file, b.line, b.col)));
    sites
}

fn modules_of(
    package: &str,
    installed: &BTreeMap<String, BTreeSet<String>>,
    config: &DeptryConfig,
) -> BTreeSet<String> {
    let key = normalize(package);
    if let Some(mapped) = config.module_map.get(&key) {
        return mapped.iter().cloned().collect();
    }
    installed
        .get(&key)
        .cloned()
        .unwrap_or_else(|| BTreeSet::from([key.clone()]))
}

pub(crate) fn analyze(root: &Path, cwd: &Path) -> Vec<Finding> {
    let (declared, config) = declared(root, cwd);
    if declared.main.is_empty() && declared.dev.is_empty() {
        return Vec::new();
    }
    let installed = installed(root);
    let local = first_party(root, &config);
    let exclude: Vec<regex::Regex> = config
        .exclude
        .iter()
        .filter_map(|p| regex::Regex::new(&format!("^(?:{p})")).ok())
        .collect();
    let sites = imports(root, cwd, &exclude);
    let main_modules: BTreeMap<String, &String> = declared
        .main
        .keys()
        .flat_map(|p| {
            modules_of(p, &installed, &config)
                .into_iter()
                .map(move |m| (m, p))
        })
        .collect();
    let dev_modules: BTreeMap<String, &String> = declared
        .dev
        .keys()
        .flat_map(|p| {
            modules_of(p, &installed, &config)
                .into_iter()
                .map(move |m| (m, p))
        })
        .collect();
    let installed_modules: BTreeSet<String> = installed.values().flatten().cloned().collect();
    let ignored = |rule: &str, name: &str| {
        config.ignore.contains(name) || config.per_rule.get(rule).is_some_and(|s| s.contains(name))
    };
    let mut findings = Vec::new();
    let mut used_packages: BTreeSet<&String> = BTreeSet::new();
    for site in &sites {
        let module = site.module.as_str();
        if module.is_empty()
            || module == "__future__"
            || local.contains(module)
            || ruff_python_stdlib::sys::is_known_standard_library(13, module)
            || ruff_python_stdlib::sys::is_builtin_module(13, module)
        {
            continue;
        }
        if let Some(package) = main_modules.get(module) {
            _ = used_packages.insert(package);
            continue;
        }
        #[expect(
            clippy::option_if_let_else,
            reason = "three distinct outcomes read clearer as a chain"
        )]
        let (code, message) = if let Some(package) = dev_modules.get(module) {
            (
                "DEP004",
                format!("'{package}' imported but declared as a dev dependency"),
            )
        } else if installed_modules.contains(module) {
            (
                "DEP003",
                format!("'{module}' imported but it is a transitive dependency"),
            )
        } else {
            (
                "DEP001",
                format!("'{module}' imported but missing from the dependency definitions"),
            )
        };
        if ignored(code, module) {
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
            message,
            confidence: None,
        });
    }
    for (package, line) in &declared.main {
        if used_packages.contains(package) || ignored("DEP002", package) {
            continue;
        }
        findings.push(Finding {
            lang: "python",
            file: declared.file.clone(),
            line: *line,
            col: None,
            last_line: *line,
            code: "DEP002".to_owned(),
            kind: "dependency".to_owned(),
            name: package.clone(),
            message: format!("'{package}' defined as a dependency but not used in the codebase"),
            confidence: None,
        });
    }
    findings
}
