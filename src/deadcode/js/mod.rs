#![expect(
    clippy::excessive_nesting,
    reason = "AST, glob and graph walks mirror nested node shapes"
)]

mod alias;
mod binaries;
pub(crate) mod config;
mod exports;
pub(crate) mod fix;
mod html;
mod pages;
mod parse;
pub(crate) mod plugins;
mod scripts;
mod tsconfig;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result};
use ignore::gitignore::Gitignore;
use oxc_resolver::{ResolveError, ResolveOptions, Resolver, TsconfigDiscovery};
use rayon::prelude::*;
use serde_json::Value as Json;

use self::config::{KnipConfig, Scope, matches_name};
use self::parse::{ExportKind, Import, ImportGlob, Module, ReExportKind};
use self::plugins::Plugin;
use super::glob::{Patterns, absolute, base_dir};
use super::report::{Issue, Kind, Position};

const PLATFORMS: &[&str] = &["native", "ios", "android", "web", "windows", "macos"];

const DEFAULT_EXTENSIONS: &str = "{js,mjs,cjs,jsx,ts,tsx,mts,cts}";
const IGNORED_DEPENDENCIES: &[&str] = &["knip", "typescript"];
const RUNTIMES: &[&str] = &["node", "bun", "deno"];
const DEFINITELY_TYPED_IGNORED: &[&str] = &["node", "bun", "jest"];

#[derive(Debug, Clone, Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent CLI flags")]
pub(crate) struct Options {
    pub(crate) config: Option<PathBuf>,
    pub(crate) production: bool,
    pub(crate) strict: bool,
    pub(crate) include_entry_exports: bool,
    pub(crate) workspace: Option<String>,
    pub(crate) include: Vec<String>,
    pub(crate) exclude: Vec<String>,
    pub(crate) only_dependencies: bool,
    pub(crate) only_exports: bool,
    pub(crate) only_files: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Analysis {
    pub(crate) issues: Vec<Issue>,
    pub(crate) fixes: fix::Plan,
    pub(crate) files: usize,
    pub(crate) workspaces: usize,
}

#[derive(Debug, Default)]
struct Ws {
    name: String,
    rel: String,
    dir: PathBuf,
    manifest: Json,
    manifest_text: String,
    deps: Vec<String>,
    dev: Vec<String>,
    peer: BTreeSet<String>,
    optional_peer: BTreeSet<String>,
    all: BTreeSet<String>,
    engines: BTreeSet<String>,
    private: bool,
    scope: Scope,
    plugins: Vec<Plugin>,
    ancestors: Vec<usize>,
    referenced: BTreeSet<String>,
    binaries: BTreeMap<String, BTreeSet<String>>,
    unnamed: BTreeSet<String>,
    held: bool,
    unjudged: BTreeSet<String>,
    hosts: BTreeMap<String, BTreeSet<String>>,
    has_types: BTreeSet<String>,
    entry: Vec<Patterns>,
    project: Patterns,
    ignore: Patterns,
}

pub(crate) fn package_name(specifier: &str) -> Option<String> {
    let specifier = specifier.strip_prefix("npm:").unwrap_or(specifier);
    if specifier.is_empty()
        || specifier.starts_with(['.', '/', '#', '~', '$'])
        || specifier.contains(':')
    {
        return None;
    }
    let mut parts = specifier.split('/');
    let first = parts.next()?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
            && !s.starts_with('.')
    };
    if let Some(scope) = first.strip_prefix('@') {
        let name = parts.next()?;
        (valid(scope) && valid(name)).then(|| format!("@{scope}/{name}"))
    } else {
        valid(first).then(|| first.to_owned())
    }
}

fn types_package(name: &str) -> String {
    match name.strip_prefix('@').and_then(|s| s.split_once('/')) {
        Some((scope, rest)) => format!("@types/{scope}__{rest}"),
        None => format!("@types/{name}"),
    }
}

fn from_types_package(name: &str) -> Option<String> {
    let typed = name.strip_prefix("@types/")?;
    Some(match typed.split_once("__") {
        Some((scope, rest)) => format!("@{scope}/{rest}"),
        None => typed.to_owned(),
    })
}

fn is_builtin(specifier: &str) -> bool {
    if specifier.starts_with("node:") {
        return true;
    }
    let name = specifier.split('/').next().unwrap_or(specifier);
    NODE_BUILTINS.contains(&name)
}

const NODE_BUILTINS: &[&str] = &[
    "assert",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "domain",
    "events",
    "fs",
    "http",
    "http2",
    "https",
    "inspector",
    "module",
    "net",
    "os",
    "path",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "repl",
    "stream",
    "string_decoder",
    "sys",
    "timers",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

fn names(value: Option<&Json>) -> Vec<String> {
    value
        .and_then(Json::as_object)
        .map_or_default(|m| m.keys().cloned().collect())
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

impl Ws {
    fn keeps(&self, dependency: &str) -> bool {
        self.unjudged.contains(dependency) || (self.held && self.unnamed.contains(dependency))
    }
}

fn find_manifest(start: &Path, root: &Path, package: &str) -> Option<Json> {
    let mut dir = Some(start);
    while let Some(current) = dir {
        let path = current
            .join("node_modules")
            .join(package)
            .join("package.json");
        if let Ok(text) = crate::engine::read_text(&path) {
            return serde_json::from_str(&text).ok();
        }
        if current == root {
            break;
        }
        dir = current.parent();
    }
    None
}

fn package_location(text: &str, section: &str, name: &str) -> Option<Position> {
    let key = format!("\"{section}\"");
    let start = text.find(&key)?;
    let open = start + text.get(start..)?.find('{')?;
    let mut depth = 0_usize;
    let mut end = open;
    for (index, ch) in text.get(open..)?.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = open + index;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = text.get(open..end)?;
    let needle = format!("\"{name}\"");
    let pos = open + body.find(&needle)? + 1;
    let before = text.get(..pos)?;
    let line = before.matches('\n').count() + 1;
    let col = pos - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    Some(Position { line, col, pos })
}

fn value_strings(value: &Json, out: &mut Vec<String>) {
    match value {
        Json::String(text) => out.push(text.clone()),
        Json::Array(items) => {
            for item in items {
                value_strings(item, out);
            }
        }
        Json::Object(map) => {
            for item in map.values() {
                value_strings(item, out);
            }
        }
        _ => {}
    }
}

fn collect_strings(value: &Json, out: &mut Vec<String>) {
    match value {
        Json::String(s) => out.push(s.clone()),
        Json::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        Json::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                collect_strings(v, out);
            }
        }
        _ => {}
    }
}

fn manifest_entries(manifest: &Json) -> Vec<String> {
    let mut out = Vec::new();
    for key in [
        "main", "module", "browser", "source", "types", "typings", "svelte",
    ] {
        if let Some(Json::String(s)) = manifest.get(key) {
            out.push(s.clone());
        }
    }
    match manifest.get("bin") {
        Some(Json::String(s)) => out.push(s.clone()),
        Some(Json::Object(map)) => {
            out.extend(map.values().filter_map(|v| v.as_str().map(str::to_owned)));
        }
        _ => {}
    }
    if let Some(exports) = manifest.get("exports") {
        value_strings(exports, &mut out);
    }
    out
}

fn source_candidates(dir: &Path, entry: &str) -> Vec<PathBuf> {
    let entry = entry.strip_prefix("./").unwrap_or(entry);
    let direct = PathBuf::from(absolute(dir, entry));
    if direct.is_file() {
        return vec![direct];
    }
    let mut out = Vec::new();
    for stem in source_stems(entry) {
        for ext in ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"] {
            let path = PathBuf::from(absolute(dir, &format!("{stem}.{ext}")));
            if path.is_file() {
                out.push(path);
                return out;
            }
        }
        for index in ["index.ts", "index.tsx", "index.js"] {
            let path = PathBuf::from(absolute(dir, &format!("{stem}/{index}")));
            if path.is_file() {
                out.push(path);
                return out;
            }
        }
    }
    out
}

fn source_stems(entry: &str) -> Vec<String> {
    let stem = entry
        .trim_end_matches(".d.ts")
        .trim_end_matches(".d.mts")
        .trim_end_matches(".d.cts");
    let stem = [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts", ".jsx", ".tsx"]
        .iter()
        .find_map(|ext| stem.strip_suffix(ext))
        .unwrap_or(stem);
    let mut stems = vec![stem.to_owned()];
    for build in ["dist/", "build/", "lib/", "out/", "esm/", "cjs/"] {
        if let Some(rest) = stem.strip_prefix(build) {
            stems.push(format!("src/{rest}"));
            stems.push(rest.to_owned());
            stems.push(format!("src/lib/{rest}"));
            for sub in ["esm/", "cjs/", "src/", "types/"] {
                if let Some(rest) = rest.strip_prefix(sub) {
                    stems.push(format!("src/{rest}"));
                }
            }
        }
    }
    stems
}

#[derive(Debug, Clone)]
enum Target {
    File(usize),
    External { package: String, resolved: bool },
    Unresolved,
    Skip,
}

#[derive(Debug)]
struct Node {
    path: PathBuf,
    rel: String,
    ws: Option<usize>,
    module: Module,
    import_targets: Vec<Target>,
    reexport_targets: Vec<Target>,
}

#[derive(Debug, Default, Clone)]
struct Used {
    all: bool,
    namespace_all: bool,
    names: HashMap<String, Option<BTreeSet<String>>>,
    namespaces: BTreeSet<String>,
}

struct Graph<'r> {
    gitignores: Mutex<HashMap<PathBuf, Arc<Gitignore>>>,
    root: PathBuf,
    resolvers: [&'r Resolver; 2],
    paths: Vec<alias::Mapping>,
    mappings: Vec<alias::Mapping>,
    nodes: Vec<Node>,
    index: HashMap<PathBuf, usize>,
    workspace_dirs: Vec<(PathBuf, usize)>,
    workspace_names: HashMap<String, usize>,
    workspace_paths: Vec<PathBuf>,
    string_files: HashSet<PathBuf>,
}

impl std::fmt::Debug for Graph<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Graph")
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

fn is_declaration(path: &Path) -> bool {
    path.to_str().is_some_and(|p| {
        [".d.ts", ".d.mts", ".d.cts"]
            .iter()
            .any(|ext| p.ends_with(ext))
    })
}

fn declared_script(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    [
        (".d.ts", ["js", "jsx"]),
        (".d.mts", ["mjs", "js"]),
        (".d.cts", ["cjs", "js"]),
    ]
    .iter()
    .find_map(|(ext, scripts)| Some((text.strip_suffix(ext)?, scripts)))
    .and_then(|(stem, scripts)| {
        scripts
            .iter()
            .map(|ext| PathBuf::from(format!("{stem}.{ext}")))
            .find(|script| script.is_file())
    })
}

fn is_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| parse::SCRIPT_EXTENSIONS.contains(&e))
}

const ASSET_EXTENSIONS: &[&str] = &[
    "avif", "css", "eot", "gif", "html", "ico", "jpeg", "jpg", "json", "less", "mp3", "otf", "png",
    "sass", "scss", "sh", "styl", "stylus", "svg", "ttf", "webp", "woff", "woff2", "yaml", "yml",
];

fn sanitize(specifier: &str) -> &str {
    if specifier.starts_with('/') {
        return specifier;
    }
    let start = specifier.trim_start_matches(['!', '-']);
    let skip = usize::from(start.starts_with('#'));
    let end = start
        .char_indices()
        .skip(skip)
        .find(|(_, c)| matches!(c, '!' | '?' | '#'))
        .map_or(start.len(), |(at, _)| at);
    start
        .get(..end)
        .filter(|clean| !clean.is_empty())
        .unwrap_or(specifier)
}

impl Graph<'_> {
    fn gitignore(&self, dir: &Path) -> Arc<Gitignore> {
        let mut known = self
            .gitignores
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(rules) = known.get(dir) {
            return Arc::clone(rules);
        }
        let rules = Arc::new(Gitignore::new(dir.join(".gitignore")).0);
        drop(known.insert(dir.to_path_buf(), Arc::clone(&rules)));
        rules
    }

    fn is_gitignored(&self, path: &Path) -> bool {
        path.ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(&self.root))
            .find_map(|dir| {
                let rules = self.gitignore(dir);
                let found = rules.matched_path_or_any_parents(path, false);
                (!found.is_none()).then(|| found.is_ignore())
            })
            .unwrap_or(false)
    }

    fn expected_missing(&self, from: &Path, specifier: &str) -> bool {
        let ext = Path::new(specifier).extension().and_then(|e| e.to_str());
        if ext.is_some_and(|ext| ASSET_EXTENSIONS.contains(&ext)) {
            return true;
        }
        let dir = from.parent().unwrap_or(&self.root);
        let path = absolute(dir, specifier);
        let path = Path::new(&path);
        let twins = match ext {
            Some("js") => ["js", "ts", "tsx"].as_slice(),
            Some("jsx") => &["jsx", "tsx"],
            Some("mjs") => &["mjs", "mts"],
            Some("cjs") => &["cjs", "cts"],
            _ => &[],
        };
        self.is_gitignored(path)
            || twins
                .iter()
                .any(|ext| self.is_gitignored(&path.with_extension(ext)))
    }

    fn owner(&self, path: &Path) -> Option<usize> {
        self.workspace_dirs
            .iter()
            .find(|(dir, _)| path.starts_with(dir))
            .map(|(_, ws)| *ws)
    }

    fn resolve(&self, from: &Path, specifier: &str) -> Result<PathBuf, bool> {
        let clean = sanitize(specifier);
        if clean != specifier
            && specifier.starts_with('.')
            && let Some(found) = from
                .parent()
                .map(|dir| dir.join(specifier))
                .filter(|path| path.is_file())
                .and_then(|path| dunce::canonicalize(path).ok())
        {
            return Ok(found);
        }
        for path in self.paths.iter().flat_map(|m| m.apply(from, clean)) {
            for resolver in self.resolvers {
                if let Ok(found) = resolver.resolve_file(from, &path) {
                    return Ok(found.into_path_buf());
                }
            }
        }
        let mut builtin = false;
        for resolver in self.resolvers {
            match resolver.resolve_file(from, clean) {
                Ok(resolution) => return Ok(resolution.into_path_buf()),
                Err(ResolveError::Builtin { .. }) => builtin = true,
                Err(_) => {}
            }
        }
        if builtin {
            return Err(true);
        }
        for path in self.mappings.iter().flat_map(|m| m.apply(from, clean)) {
            if let Ok(found) = self.resolvers[1].resolve_file(from, &path) {
                return Ok(found.into_path_buf());
            }
        }
        if let Some(found) = PLATFORMS.iter().find_map(|platform| {
            self.resolvers.iter().find_map(|resolver| {
                resolver
                    .resolve_file(from, &format!("{clean}.{platform}"))
                    .ok()
            })
        }) {
            return Ok(found.into_path_buf());
        }
        if let Some(name) = package_name(clean)
            && let Some(ws) = self.workspace_names.get(&name)
            && let Some(dir) = self.workspace_paths.get(*ws)
        {
            let sub = clean
                .get(name.len()..)
                .unwrap_or("")
                .trim_start_matches('/');
            if sub.is_empty() {
                let manifest = crate::engine::read_text(dir.join("package.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str::<Json>(&t).ok())
                    .unwrap_or(Json::Null);
                for entry in manifest_entries(&manifest) {
                    if let Some(found) = source_candidates(dir, &entry).into_iter().next() {
                        return Ok(found);
                    }
                }
                if let Some(found) = source_candidates(dir, "src/index.ts").into_iter().next() {
                    return Ok(found);
                }
            } else if let Ok(found) = self.resolvers[1].resolve(dir, &format!("./{sub}")) {
                return Ok(found.into_path_buf());
            } else if let Some(found) = source_candidates(dir, sub).into_iter().next() {
                return Ok(found);
            }
        }
        Err(false)
    }

    fn target(&self, from: &Path, specifier: &str) -> (Target, Option<PathBuf>) {
        if specifier.is_empty() {
            return (Target::Skip, None);
        }
        if let Some((scheme, _)) = specifier.split_once(':')
            && scheme != "node"
            && scheme != "npm"
            && !scheme.contains('/')
        {
            return (Target::Skip, None);
        }
        let resolved = self.resolve(from, specifier);
        let specifier = sanitize(specifier);
        match resolved {
            Ok(path) => {
                let in_modules = path.components().any(|c| c.as_os_str() == "node_modules");
                if !in_modules && path.starts_with(&self.root) {
                    if is_script(&path) {
                        return (Target::Skip, Some(path));
                    }
                    return (Target::Skip, None);
                }
                package_name(specifier).map_or((Target::Skip, None), |package| {
                    (
                        Target::External {
                            package,
                            resolved: true,
                        },
                        None,
                    )
                })
            }
            Err(true) => (Target::Skip, None),
            Err(false) => {
                if is_builtin(specifier) {
                    return (Target::Skip, None);
                }
                match package_name(specifier) {
                    Some(package)
                        if !specifier.starts_with('@') || !specifier.starts_with("@/") =>
                    {
                        (
                            Target::External {
                                package,
                                resolved: false,
                            },
                            None,
                        )
                    }
                    None if specifier
                        .strip_prefix('@')
                        .is_some_and(|rest| rest.starts_with(char::is_alphanumeric)) =>
                    {
                        (
                            Target::External {
                                package: specifier.to_owned(),
                                resolved: false,
                            },
                            None,
                        )
                    }
                    _ if self.expected_missing(from, specifier) => (Target::Skip, None),
                    _ => (Target::Unresolved, None),
                }
            }
        }
    }

    fn globbed(&self, from: &Path, glob: &ImportGlob) -> Vec<PathBuf> {
        let Some(folder) = from.parent() else {
            return Vec::new();
        };
        let project = self
            .owner(from)
            .and_then(|ws| self.workspace_paths.get(ws))
            .unwrap_or(&self.root);
        let filter = glob
            .filter
            .as_deref()
            .and_then(|filter| regex::Regex::new(filter).ok());
        let base = |mut pattern: &str| {
            let mut dir = if pattern.starts_with('/') {
                pattern = pattern.trim_start_matches('/');
                project.clone()
            } else {
                folder.to_path_buf()
            };
            loop {
                if let Some(rest) = pattern.strip_prefix("./") {
                    pattern = rest;
                } else if let Some(rest) = pattern.strip_prefix("../") {
                    pattern = rest;
                    _ = dir.pop();
                } else {
                    return (dir, pattern.to_owned());
                }
            }
        };
        let matched = |pattern: &str| {
            let (dir, pattern) = glob.folder.as_ref().map_or_else(
                || base(pattern),
                |folder| {
                    let (dir, rest) = base(&format!("{}/", folder.trim_end_matches('/')));
                    let rest = rest.trim_matches('/');
                    (dir.join(rest), pattern.to_owned())
                },
            );
            let mut files = config_matches(&dir, &[pattern]);
            files.retain(|path| {
                let name = format!("./{}", rel_path(&dir, path));
                is_script(path) && filter.as_ref().is_none_or(|filter| filter.is_match(&name))
            });
            files
        };
        let (excluded, wanted): (Vec<&String>, Vec<&String>) =
            glob.patterns.iter().partition(|p| p.starts_with('!'));
        let excluded: HashSet<PathBuf> = excluded
            .into_iter()
            .flat_map(|pattern| matched(pattern.trim_start_matches('!')))
            .collect();
        wanted
            .into_iter()
            .flat_map(|pattern| matched(pattern))
            .filter(|path| !excluded.contains(path) && path != from)
            .collect()
    }

    fn build(&mut self, entries: &BTreeSet<PathBuf>) {
        let mut frontier: Vec<PathBuf> = entries
            .iter()
            .filter(|p| p.is_file() && !self.index.contains_key(*p))
            .cloned()
            .collect();
        for path in &frontier {
            let index = self.nodes.len();
            _ = self.index.insert(path.clone(), index);
            self.nodes.push(Node {
                path: path.clone(),
                rel: rel_path(&self.root, path),
                ws: self.owner(path),
                module: Module::default(),
                import_targets: Vec::new(),
                reexport_targets: Vec::new(),
            });
        }
        while !frontier.is_empty() {
            let parsed: Vec<Parsed> = frontier
                .par_iter()
                .map(|path| {
                    let source = crate::engine::read_bytes(path)
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .unwrap_or_default();
                    let mut module = if is_script(path) {
                        parse::parse(path, &source, self.string_files.contains(path))
                    } else {
                        Module::default()
                    };
                    let mut imports: Vec<(Target, Option<PathBuf>)> = module
                        .imports
                        .iter()
                        .map(|i| self.target(path, &i.specifier))
                        .collect();
                    let found: Vec<PathBuf> = module
                        .globs
                        .iter()
                        .flat_map(|g| self.globbed(path, g))
                        .collect();
                    for file in found {
                        module.imports.push(Import {
                            specifier: String::new(),
                            pos: 0,
                            names: Vec::new(),
                            all: true,
                            type_only: false,
                            namespace: None,
                        });
                        imports.push((Target::Skip, Some(file)));
                    }
                    for (pos, url) in std::mem::take(&mut module.urls) {
                        let specifier = if url.starts_with(['.', '/']) {
                            url
                        } else {
                            format!("./{url}")
                        };
                        let (target, Some(file)) = self.target(path, &specifier) else {
                            continue;
                        };
                        module.imports.push(Import {
                            specifier,
                            pos,
                            names: Vec::new(),
                            all: true,
                            type_only: false,
                            namespace: None,
                        });
                        imports.push((target, Some(file)));
                    }
                    let reexports = module
                        .reexports
                        .iter()
                        .map(|r| self.target(path, &r.specifier))
                        .collect();
                    for at in 0..imports.len() {
                        if let Some((_, Some(file))) = imports.get(at)
                            && let Some(script) = declared_script(file)
                            && let Some(import) = module.imports.get(at).cloned()
                        {
                            module.imports.push(import);
                            imports.push((Target::Skip, Some(script)));
                        }
                    }
                    (path.clone(), module, imports, reexports)
                })
                .collect();
            let mut next = Vec::new();
            for (path, module, imports, reexports) in parsed {
                let mut link = |(target, file): (Target, Option<PathBuf>)| -> Target {
                    let Some(file) = file else {
                        return target;
                    };
                    if let Some(index) = self.index.get(&file) {
                        return Target::File(*index);
                    }
                    let index = self.nodes.len();
                    _ = self.index.insert(file.clone(), index);
                    self.nodes.push(Node {
                        rel: rel_path(&self.root, &file),
                        ws: self.owner(&file),
                        path: file.clone(),
                        module: Module::default(),
                        import_targets: Vec::new(),
                        reexport_targets: Vec::new(),
                    });
                    next.push(file);
                    Target::File(index)
                };
                let import_targets: Vec<Target> = imports.into_iter().map(&mut link).collect();
                let reexport_targets: Vec<Target> = reexports.into_iter().map(&mut link).collect();
                if let Some(node) = self.index.get(&path).and_then(|i| self.nodes.get_mut(*i)) {
                    node.module = module;
                    node.import_targets = import_targets;
                    node.reexport_targets = reexport_targets;
                }
            }
            frontier = next;
        }
    }
}

struct Marker<'g> {
    nodes: &'g [Node],
    used: Vec<Used>,
    seen: HashSet<(usize, String)>,
    seen_all: HashSet<usize>,
}

impl Marker<'_> {
    fn mark(
        &mut self,
        file: usize,
        name: &str,
        members: Option<&BTreeSet<String>>,
        namespace: Option<&str>,
    ) {
        if !self.seen.insert((file, format!("{name}\0{members:?}"))) {
            return;
        }
        let Some(node) = self.nodes.get(file) else {
            return;
        };
        if let Some(used) = self.used.get_mut(file) {
            if let Some(ns) = namespace {
                _ = used.namespaces.insert(ns.to_owned());
            }
            let slot = used
                .names
                .entry(name.to_owned())
                .or_insert_with(|| Some(BTreeSet::new()));
            match (slot.as_mut(), members) {
                (Some(set), Some(m)) => set.extend(m.iter().cloned()),
                _ => *slot = None,
            }
        }
        let local = node.module.exports.iter().any(|e| e.name == name);
        let mut forwarded = false;
        for (reexport, target) in node.module.reexports.iter().zip(&node.reexport_targets) {
            let Target::File(to) = target else {
                continue;
            };
            match &reexport.kind {
                ReExportKind::Named { imported, exported } if exported == name => {
                    forwarded = true;
                    let imported = imported.clone();
                    self.mark(*to, &imported, members, None);
                }
                ReExportKind::Namespace { exported } if exported == name => {
                    forwarded = true;
                    match members {
                        Some(m) => {
                            for member in m.clone() {
                                self.mark(*to, &member, None, Some(name));
                            }
                        }
                        None => self.mark_all(*to, true),
                    }
                }
                _ => {}
            }
        }
        if !local && !forwarded && name != "default" {
            let stars: Vec<usize> = node
                .module
                .reexports
                .iter()
                .zip(&node.reexport_targets)
                .filter_map(|(r, t)| match (&r.kind, t) {
                    (ReExportKind::Star, Target::File(to)) => Some(*to),
                    _ => None,
                })
                .collect();
            for to in stars {
                self.mark(to, name, members, namespace);
            }
        }
    }

    fn mark_all(&mut self, file: usize, namespace: bool) {
        if !self.seen_all.insert(file * 2 + usize::from(namespace)) {
            return;
        }
        if let Some(used) = self.used.get_mut(file) {
            if namespace {
                used.namespace_all = true;
            } else {
                used.all = true;
            }
        }
        let Some(node) = self.nodes.get(file) else {
            return;
        };
        for (reexport, target) in node.module.reexports.iter().zip(&node.reexport_targets) {
            let Target::File(to) = target else {
                continue;
            };
            match &reexport.kind {
                ReExportKind::Named { imported, .. } => {
                    let imported = imported.clone();
                    self.mark(*to, &imported, None, None);
                }
                ReExportKind::Star | ReExportKind::Namespace { .. } => {
                    self.mark_all(*to, namespace);
                }
            }
        }
    }
}

fn workspace_patterns(root: &Path, config: &KnipConfig) -> Vec<String> {
    let listed = crate::engine::read_text(root.join("pnpm-workspace.yaml"))
        .ok()
        .and_then(|text| serde_yaml_ng::from_str::<Json>(&text).ok())
        .and_then(|doc| doc.get("packages").cloned())
        .or_else(|| {
            let text = crate::engine::read_text(root.join("package.json")).ok()?;
            let manifest: Json = serde_json::from_str(&text).ok()?;
            let workspaces = manifest.get("workspaces")?;
            workspaces.get("packages").or(Some(workspaces)).cloned()
        });
    listed
        .as_ref()
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .chain(config.workspaces.iter().map(|(key, _)| key.as_str()))
        .map(|pattern| {
            let (sign, body) = pattern
                .strip_prefix('!')
                .map_or(("", pattern), |rest| ("!", rest));
            let body = body
                .strip_prefix("./")
                .unwrap_or(body)
                .trim_end_matches('/');
            format!("{sign}{body}/package.json")
        })
        .filter(|pattern| pattern != "./package.json")
        .collect()
}

fn discover_workspaces(root: &Path, config: &KnipConfig) -> Vec<Ws> {
    let mut dirs: Vec<(String, PathBuf)> = vec![(".".to_owned(), root.to_path_buf())];
    for manifest in config_matches(root, &workspace_patterns(root, config)) {
        if let Some(dir) = manifest.parent()
            && dir != root
            && crate::engine::read_text(&manifest)
                .is_ok_and(|text| serde_json::from_str::<Json>(&text).is_ok())
        {
            dirs.push((rel_path(root, dir), dir.to_path_buf()));
        }
    }
    dirs.retain(|(rel, dir)| {
        dir.join("package.json").is_file()
            && !config
                .ignore_workspaces
                .iter()
                .any(|p| super::glob::compile(p).is_some_and(|r| r.is_match(rel)))
    });
    dirs.sort();
    dirs.dedup();
    let mut list: Vec<Ws> = dirs
        .into_iter()
        .map(|(rel, dir)| {
            let manifest_text =
                crate::engine::read_text(dir.join("package.json")).unwrap_or_default();
            let manifest: Json = serde_json::from_str(&manifest_text).unwrap_or(Json::Null);
            let deps = names(manifest.get("dependencies"));
            let dev = names(manifest.get("devDependencies"));
            let peer: BTreeSet<String> = names(manifest.get("peerDependencies"))
                .into_iter()
                .collect();
            let optional = names(manifest.get("optionalDependencies"));
            let optional_peer: BTreeSet<String> = peer
                .iter()
                .filter(|p| {
                    manifest
                        .pointer(&format!(
                            "/peerDependenciesMeta/{}/optional",
                            p.replace('~', "~0").replace('/', "~1")
                        ))
                        .and_then(Json::as_bool)
                        == Some(true)
                })
                .cloned()
                .collect();
            let all: BTreeSet<String> = deps
                .iter()
                .chain(&dev)
                .chain(&peer)
                .chain(&optional)
                .cloned()
                .collect();
            Ws {
                name: manifest
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or(&rel)
                    .to_owned(),
                engines: names(manifest.get("engines")).into_iter().collect(),
                private: manifest
                    .get("private")
                    .and_then(Json::as_bool)
                    .unwrap_or(false),
                scope: config.workspace(&rel),
                rel,
                dir,
                manifest,
                manifest_text,
                deps: deps.into_iter().chain(optional).collect(),
                dev,
                peer,
                optional_peer,
                all,
                ..Ws::default()
            }
        })
        .collect();
    let dirs: Vec<PathBuf> = list.iter().map(|w| w.dir.clone()).collect();
    for ws in &mut list {
        let mut ancestors: Vec<usize> = dirs
            .iter()
            .enumerate()
            .filter(|(_, d)| **d != ws.dir && ws.dir.starts_with(d))
            .map(|(i, _)| i)
            .collect();
        ancestors
            .sort_by_key(|i| std::cmp::Reverse(dirs.get(*i).map_or(0, |d| d.as_os_str().len())));
        ws.ancestors = ancestors;
    }
    list
}

fn install_metadata(ws: &mut Ws, root: &Path, production: bool, lock: &binaries::Lock) {
    let packages: Vec<String> = ws
        .deps
        .iter()
        .chain(&ws.peer)
        .chain(if production { [].iter() } else { ws.dev.iter() })
        .cloned()
        .collect();
    for package in packages {
        let Some(manifest) = find_manifest(&ws.dir, root, &package) else {
            if !lock.contains_key(&package) {
                _ = ws.unjudged.insert(package.clone());
            }
            let known = binaries::describe(lock, &package, &ws.all);
            for name in known.binaries {
                _ = ws.binaries.entry(name).or_default().insert(package.clone());
            }
            for peer in known.peers {
                _ = ws.hosts.entry(peer).or_default().insert(package.clone());
            }
            if known.unnamed {
                _ = ws.unnamed.insert(package);
            }
            continue;
        };
        for name in binaries::binary_names(&package, manifest.get("bin")) {
            _ = ws.binaries.entry(name).or_default().insert(package.clone());
        }
        for peer in names(manifest.get("peerDependencies")) {
            _ = ws.hosts.entry(peer).or_default().insert(package.clone());
        }
        if !package.starts_with("@types/")
            && (manifest.get("types").is_some() || manifest.get("typings").is_some())
        {
            _ = ws.has_types.insert(package);
        }
    }
}

fn expand(patterns: &[String], production: bool) -> Vec<String> {
    patterns
        .iter()
        .filter_map(|p| match p.strip_suffix('!') {
            Some(stripped) => Some(stripped.to_owned()),
            None if production => None,
            None => Some(p.clone()),
        })
        .collect()
}

fn is_own_project(manifest: &Path) -> bool {
    crate::engine::read_text(manifest)
        .ok()
        .and_then(|text| serde_json::from_str::<Json>(&text).ok())
        .is_some_and(|manifest| {
            [
                "dependencies",
                "devDependencies",
                "peerDependencies",
                "scripts",
            ]
            .iter()
            .any(|key| manifest.get(key).is_some())
        })
}

fn project_files(root: &Path, owned: &HashSet<PathBuf>) -> (Vec<PathBuf>, HashSet<PathBuf>) {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .require_git(false)
        .parents(true)
        .filter_entry(|e| {
            let name = e.file_name();
            name != "node_modules" && name != ".git"
        })
        .build_parallel();
    let (tx, rx) = crossbeam_channel::unbounded();
    walker.run(|| {
        let tx = tx.clone();
        Box::new(move |entry| {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    crate::skipped::walk_error(&error);
                    return ignore::WalkState::Continue;
                }
            };
            if entry.file_type().is_some_and(|t| !t.is_dir())
                && (is_script(entry.path()) || entry.file_name() == "package.json")
            {
                drop(tx.send(entry.into_path()));
            }
            ignore::WalkState::Continue
        })
    });
    drop(tx);
    let (mut files, manifests): (Vec<PathBuf>, Vec<PathBuf>) =
        rx.into_iter().partition(|path| is_script(path));
    let separate: HashSet<PathBuf> = manifests
        .iter()
        .filter(|manifest| is_own_project(manifest))
        .filter_map(|manifest| manifest.parent())
        .filter(|dir| !owned.contains(*dir))
        .map(Path::to_path_buf)
        .collect();
    files.retain(|file| !is_separate(file, &separate, owned));
    files.sort();
    (files, separate)
}

fn is_separate(file: &Path, separate: &HashSet<PathBuf>, owned: &HashSet<PathBuf>) -> bool {
    file.ancestors()
        .skip(1)
        .take_while(|dir| !owned.contains(*dir))
        .any(|dir| separate.contains(dir))
}

fn implied_dependencies(plugin: &str, text: &str) -> Vec<String> {
    match plugin {
        "postcss" if text.contains("tailwindcss") => vec!["postcss".to_owned()],
        "vitest" | "vite" if text.contains("coverage") => {
            let provider = if text.contains("istanbul") {
                "istanbul"
            } else {
                "v8"
            };
            vec![format!("@vitest/coverage-{provider}")]
        }
        _ => Vec::new(),
    }
}

fn site_roots(manifest: &Json) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let scripts = manifest.get("scripts").and_then(Json::as_object);
    for script in scripts
        .into_iter()
        .flat_map(|scripts| scripts.values())
        .filter_map(Json::as_str)
    {
        for command in script.split("vitepress ").skip(1) {
            let command = command.split(['&', '|', ';']).next().unwrap_or("");
            out.extend(
                command
                    .split_whitespace()
                    .filter(|word| !matches!(*word, "dev" | "build" | "preview" | "serve"))
                    .map(|word| {
                        word.trim_matches(['"', '\''])
                            .trim_start_matches("./")
                            .trim_end_matches('/')
                    })
                    .filter(|root| !root.is_empty() && !root.starts_with(['-', '.', '/']))
                    .map(str::to_owned),
            );
        }
    }
    out
}

fn page_references(dir: &Path) -> (Vec<PathBuf>, Vec<String>) {
    let mut files = Vec::new();
    let mut packages = Vec::new();
    let Ok(import) = regex::Regex::new(
        r#"(?m)^\s*(?:import\b[^"'\n]*|\}\s*from\s*)["']([^"']+)["']|^<<<\s*(\S+?\.\w+)|\bimport\s*\(\s*(?:/\*[^*]*\*/\s*)*["']((?:\.|@/)[^"']+)["']"#,
    ) else {
        return (files, packages);
    };
    let walker = ignore::WalkBuilder::new(dir)
        .filter_entry(|e| e.file_name() != "node_modules")
        .build();
    for entry in walker.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let Ok(text) = crate::engine::read_text(path) else {
            continue;
        };
        for found in import.captures_iter(&text) {
            let Some(value) = found.iter().skip(1).flatten().next().map(|m| m.as_str()) else {
                continue;
            };
            let from = path.parent().unwrap_or(dir);
            if let Some(rest) = value.strip_prefix("@/") {
                files.extend(
                    from.ancestors()
                        .take_while(|p| p.starts_with(dir))
                        .map(|p| p.join(rest)),
                );
            } else if value.starts_with('.') {
                files.push(PathBuf::from(absolute(from, value)));
            } else {
                packages.push(value.to_owned());
            }
        }
    }
    (files, packages)
}

fn css_dependencies(dir: &Path) -> Vec<String> {
    let Ok(regex) = regex::Regex::new(
        r#"@(?:import|plugin|config|reference)\s+(?:url\()?["']?~?([^"'()\s.~/:;{}][^"'()\s:;{}]*)["')]"#,
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let walker = ignore::WalkBuilder::new(dir)
        .filter_entry(|e| e.file_name() != "node_modules")
        .build();
    for entry in walker.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|e| e == "css" || e == "scss" || e == "pcss")
            && let Ok(text) = std::fs::read_to_string(path)
        {
            out.extend(
                regex
                    .captures_iter(&text)
                    .filter_map(|c| c.get(1))
                    .filter_map(|m| package_name(m.as_str())),
            );
        }
    }
    out
}

const LINTERS: &[&str] = &[
    "biome",
    "eslint",
    "oxlint",
    "prettier",
    "remark",
    "stylelint",
];

fn config_inputs(root: &Path, ws: &Ws, plugin: &str, path: &Path) -> (Vec<PathBuf>, Patterns) {
    let source = crate::engine::read_text(path).unwrap_or_default();
    source_inputs(root, ws, plugin, path, &source)
}

fn mocha_settings(path: &Path, text: &str) -> Option<Json> {
    if is_script(path) {
        return parse::config_object(path, text);
    }
    let text = text.trim_start_matches('\u{feff}');
    let script = format!("module.exports = {text}");
    parse::config_object(Path::new("mocharc.js"), &script)
        .filter(Json::is_object)
        .or_else(|| serde_yaml_ng::from_str(text).ok())
}

fn mocha_tests(root: &Path, dir: &Path, settings: &Json) -> Patterns {
    let deep = settings.get("recursive").and_then(Json::as_bool) == Some(true);
    let mut specs = Vec::new();
    match settings.get("spec") {
        Some(spec) => value_strings(spec, &mut specs),
        None if deep => specs.push("test".to_owned()),
        None => {}
    }
    specs.retain(|spec| !spec.starts_with('!'));
    let mut left_out = Vec::new();
    for name in ["ignore", "exclude"] {
        if let Some(value) = settings.get(name) {
            value_strings(value, &mut left_out);
        }
    }
    let plain = |spec: &String| !spec.starts_with("./");
    left_out.retain(|spec| plain(spec) && specs.iter().all(plain));
    let inside = |spec: &str| {
        let path = PathBuf::from(absolute(dir, spec));
        let all = if deep { "**/*" } else { "*" };
        let folder = path.is_dir();
        rel_path(root, &if folder { path.join(all) } else { path })
    };
    let mut tests = Patterns::default();
    for spec in &specs {
        tests.add(&inside(spec));
    }
    for spec in &left_out {
        let path = absolute(dir, spec);
        tests.add(&format!("!{}", rel_path(root, Path::new(&path))));
    }
    tests
}

fn manifest_inputs(root: &Path, ws: &Ws) -> (Vec<PathBuf>, Vec<Patterns>) {
    let mut files = Vec::new();
    let mut patterns = Vec::new();
    for (key, settings) in [
        ("ava", &["files", "require"][..]),
        ("jest", &[]),
        ("mocha", &["file", "require", "spec"]),
    ] {
        let Some(object) = ws.manifest.get(key).and_then(Json::as_object) else {
            continue;
        };
        let value = Json::Object(
            object
                .iter()
                .filter(|(name, _)| settings.is_empty() || settings.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        );
        let source = format!("module.exports = {value}");
        let path = ws.dir.join("package.js");
        let (named, matched) = source_inputs(root, ws, key, &path, &source);
        files.extend(named);
        patterns.push(matched);
        if key == "mocha" {
            let settings = Json::Object(object.clone());
            patterns.push(mocha_tests(root, &ws.dir, &settings));
        }
    }
    (files, patterns)
}

fn source_inputs(
    root: &Path,
    ws: &Ws,
    plugin: &str,
    path: &Path,
    source: &str,
) -> (Vec<PathBuf>, Patterns) {
    let module = parse::parse(path, source, true);
    let dir = path.parent().unwrap_or(&ws.dir);
    let existing = |folder: &str| {
        let folder = PathBuf::from(absolute(dir, folder));
        folder.is_dir().then_some(folder)
    };
    let config = parse::config_object(path, source).unwrap_or_default();
    let configs = config
        .as_array()
        .map_or_else(|| std::slice::from_ref(&config), Vec::as_slice);
    let mut folders: Vec<PathBuf> = configs
        .iter()
        .flat_map(|config| [config.get("context"), config.get("rootDir")])
        .filter_map(|folder| existing(folder?.as_str()?))
        .collect();
    if folders.is_empty() {
        folders.extend(module.folders.iter().filter_map(|folder| existing(folder)));
        folders.push(dir.to_path_buf());
    }
    let bases: Vec<&Path> = folders
        .iter()
        .map(PathBuf::as_path)
        .chain([dir, ws.dir.as_path()])
        .collect();
    let clean = |text: &str| {
        text.trim_start_matches("<rootDir>/")
            .trim_start_matches("./")
            .to_owned()
    };
    let mut files = Vec::new();
    for input in &module.inputs {
        let value = &input.text;
        if (input.in_files && LINTERS.contains(&plugin))
            || value.contains(['*', '\n'])
            || value.is_empty()
            || Path::new(value).is_absolute()
            || module.imports.iter().any(|i| i.specifier == *value)
        {
            continue;
        }
        let relative = value.starts_with('.') || value.starts_with("<rootDir>/");
        let value = clean(value);
        for base in &bases {
            let target = base.join(&value);
            if target.is_file() && is_script(&target) {
                files.extend(dunce::canonicalize(&target));
                break;
            }
            if relative && !target.is_dir() {
                let found = ["ts", "tsx", "mts", "js", "jsx", "mjs", "cjs"]
                    .iter()
                    .map(|ext| base.join(format!("{value}.{ext}")))
                    .find(|p| p.is_file());
                if let Some(found) = found {
                    files.extend(dunce::canonicalize(found));
                    break;
                }
            }
        }
    }
    if plugin == "karma" && config.get("files").is_some_and(Json::is_array) {
        return (files, karma_files(root, dir, &config));
    }
    let mut patterns = Patterns::default();
    let loaded = module
        .inputs
        .iter()
        .filter(|input| matches!(plugin, "ava" | "karma") && input.in_files)
        .map(|input| &input.text)
        .filter(|text| text.starts_with('!') || text.contains('*'));
    for pattern in module.patterns.iter().chain(loaded) {
        let (sign, body) = pattern
            .strip_prefix('!')
            .map_or(("", pattern.as_str()), |rest| ("!", rest));
        for folder in &folders {
            let path = absolute(folder, &clean(body));
            let path = rel_path(root, Path::new(&path));
            patterns.add(&format!("{sign}{path}"));
            if sign == "!" && !body.contains('*') {
                patterns.add(&format!("!{path}/**"));
            }
        }
    }
    (files, patterns)
}

fn karma_files(root: &Path, dir: &Path, config: &Json) -> Patterns {
    let base = config.get("basePath").and_then(Json::as_str);
    let folder = PathBuf::from(absolute(dir, base.unwrap_or_default()));
    let mut patterns = Patterns::default();
    for (key, sign) in [("files", ""), ("exclude", "!")] {
        let items = config.get(key).and_then(Json::as_array);
        for item in items.into_iter().flatten() {
            if let Some(pattern) = item.as_str().or_else(|| item.get("pattern")?.as_str()) {
                let path = absolute(&folder, pattern);
                patterns.add(&format!("{sign}{}", rel_path(root, Path::new(&path))));
            }
        }
    }
    patterns
}

fn setting_words(value: &Json, out: &mut Vec<String>) {
    match value {
        Json::String(text) => out.extend(tokens(text)),
        Json::Array(items) => items.iter().for_each(|item| setting_words(item, out)),
        Json::Object(map) => map
            .iter()
            .filter(|(key, _)| !parse::leaves_out(key))
            .for_each(|(_, item)| setting_words(item, out)),
        _ => {}
    }
}

fn config_words(path: &Path, text: &str) -> Vec<String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name.starts_with("tsconfig") || name.starts_with("jsconfig") {
        return Vec::new();
    }
    if path
        .parent()
        .is_some_and(|dir| dir.ends_with(".github/workflows"))
    {
        let mut runs = Vec::new();
        yaml_runs(
            &serde_yaml_ng::from_str(text).unwrap_or_default(),
            None,
            &mut runs,
        );
        return runs.iter().flat_map(|(_, run)| tokens(run)).collect();
    }
    let value = json5::from_str::<Json>(text)
        .ok()
        .or_else(|| serde_yaml_ng::from_str(text).ok())
        .filter(|value| value.is_object() || value.is_array());
    let Some(value) = value else {
        return tokens(text);
    };
    let mut words = Vec::new();
    setting_words(&value, &mut words);
    words
}

fn json_scripts(ws: &Path, path: &Path, text: &str) -> Vec<PathBuf> {
    config_words(path, text)
        .iter()
        .filter(|token| is_script(Path::new(token)))
        .filter_map(|token| {
            [path.parent().unwrap_or(ws), ws]
                .iter()
                .map(|dir| dir.join(token))
                .find(|file| file.is_file())
        })
        .filter_map(|file| dunce::canonicalize(file).ok())
        .collect()
}

fn script_configs(dir: &Path, manifest: &Json) -> Vec<(String, PathBuf)> {
    let scripts = manifest.get("scripts").and_then(Json::as_object);
    scripts
        .into_iter()
        .flatten()
        .filter_map(|(_, script)| script.as_str())
        .flat_map(|script| scripts::parse(script).configs)
        .map(|(binary, config)| (binary, PathBuf::from(absolute(dir, &config))))
        .filter(|(_, path)| path.is_file())
        .collect()
}

fn config_matches(dir: &Path, patterns: &[String]) -> Vec<PathBuf> {
    find_configs(dir, &[patterns]).pop().unwrap_or_default()
}

fn find_configs(dir: &Path, lists: &[&[String]]) -> Vec<Vec<PathBuf>> {
    let mut out = vec![Vec::new(); lists.len()];
    let mut sets = Vec::new();
    let mut folders: Vec<(String, Option<usize>)> = Vec::new();
    for (index, (list, found)) in lists.iter().zip(&mut out).enumerate() {
        let mut set = Vec::new();
        for pattern in *list {
            if pattern == "package.json" {
                continue;
            }
            let body = pattern.strip_prefix("./").unwrap_or(pattern);
            let base = base_dir(pattern);
            if base == body && !pattern.starts_with('!') {
                let path = dir.join(base);
                if path.is_file() {
                    found.push(path);
                }
                continue;
            }
            let depth = (!body.contains("**")).then(|| body.matches('/').count());
            folders.push((base.to_owned(), depth));
            set.push(pattern.clone());
        }
        if !set.is_empty() {
            sets.push((index, Patterns::new(&set)));
        }
    }
    if sets.is_empty() {
        return out;
    }
    let top = dir.to_path_buf();
    let enters = move |entry: &ignore::DirEntry| {
        if entry.file_name() == "node_modules" || entry.file_name() == ".git" {
            return false;
        }
        if entry.file_type().is_some_and(|kind| !kind.is_dir()) || entry.depth() == 0 {
            return true;
        }
        let rel = rel_path(&top, entry.path());
        folders.iter().any(|(base, depth)| {
            let above = |outer: &str, inner: &str| {
                inner.strip_prefix(outer).is_some_and(|rest| {
                    outer.is_empty() || rest.is_empty() || rest.starts_with('/')
                })
            };
            above(&rel, base)
                || (above(base, &rel) && depth.is_none_or(|depth| entry.depth() <= depth))
        })
    };
    let walker = ignore::WalkBuilder::new(dir)
        .hidden(false)
        .filter_entry(enters)
        .build();
    for entry in walker.flatten() {
        if entry.file_type().is_none_or(|kind| kind.is_dir()) {
            continue;
        }
        let rel = rel_path(dir, entry.path());
        for (index, set) in &sets {
            if set.matches(&rel)
                && let Some(found) = out.get_mut(*index)
            {
                found.push(entry.path().to_path_buf());
            }
        }
    }
    out
}

const HTML_PLUGINS: &[&str] = &["bun", "electron-vite", "parcel", "vite", "webpack", "wxt"];

type Pages = (Vec<PathBuf>, Vec<Patterns>);

fn vite_roots(ws: &Ws) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in ws.plugins.iter().flat_map(|plugin| &plugin.files) {
        if is_script(path)
            && let Ok(text) = crate::engine::read_text(path)
            && let Some(config) = parse::config_object(path, &text)
            && let Some(root) = config.get("root").and_then(Json::as_str)
        {
            for base in [path.parent().unwrap_or(&ws.dir), &ws.dir] {
                let root = PathBuf::from(absolute(base, root));
                if root.is_dir()
                    && root != ws.dir
                    && root.starts_with(&ws.dir)
                    && !out.contains(&root)
                {
                    out.push(root);
                }
            }
        }
    }
    out
}

fn html_entries(root_dir: &Path, ws: &Ws) -> Pages {
    if !ws
        .plugins
        .iter()
        .any(|plugin| HTML_PLUGINS.contains(&plugin.name.as_str()))
    {
        return (Vec::new(), Vec::new());
    }
    let mut roots = vec![ws.dir.clone()];
    roots.extend(vite_roots(ws));
    let mut pages = vec!["index.html".to_owned()];
    let scripts = ws.manifest.get("scripts").and_then(Json::as_object);
    for script in scripts
        .into_iter()
        .flatten()
        .filter_map(|(_, s)| s.as_str())
    {
        pages.extend(tokens(script).into_iter().filter(|t| is_html(t)));
        let globs = script
            .split_whitespace()
            .map(|word| {
                word.trim_matches(['"', '\''])
                    .trim_start_matches("./")
                    .to_owned()
            })
            .filter(|word| word.contains('*') && is_html(word));
        pages.extend(
            config_matches(&ws.dir, &globs.collect::<Vec<_>>())
                .iter()
                .map(|path| rel_path(&ws.dir, path)),
        );
    }
    let named = script_configs(&ws.dir, &ws.manifest);
    let configs: BTreeSet<&PathBuf> = ws
        .plugins
        .iter()
        .flat_map(|plugin| &plugin.files)
        .chain(named.iter().map(|(_, path)| path))
        .collect();
    for path in configs {
        let Ok(text) = crate::engine::read_text(path) else {
            continue;
        };
        let near = path.parent().unwrap_or(&ws.dir);
        for page in tokens(&text).into_iter().filter(|t| is_html(t)) {
            let beside = rel_path(&ws.dir, Path::new(&absolute(near, &page)));
            pages.extend([page, beside]);
        }
    }
    pages.sort();
    pages.dedup();
    let mut out = Vec::new();
    let mut globs = Vec::new();
    for root in &roots {
        for page in &pages {
            let path = root.join(page.trim_start_matches('/'));
            let Ok(text) = crate::engine::read_text(&path) else {
                continue;
            };
            let dir = path.parent().unwrap_or(root);
            let page = html::page(&text);
            globs.extend(page.globs.iter().map(|glob| {
                let patterns: Vec<String> = glob
                    .iter()
                    .map(|pattern| {
                        let (sign, body) = pattern
                            .strip_prefix('!')
                            .map_or(("", pattern.as_str()), |rest| ("!", rest));
                        let path = body
                            .strip_prefix('/')
                            .map_or_else(|| absolute(dir, body), |rest| absolute(root, rest));
                        format!("{sign}{}", rel_path(root_dir, Path::new(&path)))
                    })
                    .collect();
                Patterns::new(&patterns)
            }));
            for script in page.scripts {
                let script = script.split(['?', '#']).next().unwrap_or(&script);
                let bases = script.strip_prefix('/').map_or_else(
                    || vec![dir.join(script)],
                    |rest| vec![root.join(rest), root.join("public").join(rest)],
                );
                out.extend(
                    bases
                        .into_iter()
                        .filter(|p| p.is_file() && is_script(p))
                        .filter_map(|p| dunce::canonicalize(p).ok()),
                );
            }
        }
    }
    (out, globs)
}

fn is_html(token: &str) -> bool {
    Path::new(token)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '@' | '/' | '.' | '-' | '_')))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

const NODE_TESTS: [&str; 4] = [
    "**/*{.,-,_}test.{cjs,mjs,js,cts,mts,ts}",
    "**/test-*.{cjs,mjs,js,cts,mts,ts}",
    "**/test.{cjs,mjs,js,cts,mts,ts}",
    "**/test/**/*.{cjs,mjs,js,cts,mts,ts}",
];

fn runs_tests(manifest: &Json, runners: &[&str], tests: &str) -> bool {
    manifest
        .get("scripts")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(_, script)| script.as_str())
        .flat_map(|script| script.split(['&', '|', ';']))
        .any(|command| {
            let mut words = command.split_whitespace();
            words.any(|word| runners.contains(&word)) && words.any(|word| word == tests)
        })
}

fn workflow_scripts(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(root.join(".github/workflows")) else {
        return out;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|e| e == "yml" || e == "yaml") {
            continue;
        }
        let Ok(text) = crate::engine::read_text(&path) else {
            continue;
        };
        let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text) else {
            continue;
        };
        let mut runs = Runs::new();
        yaml_runs(&value, None, &mut runs);
        out.extend(commands(runs));
    }
    out
}

type Runs = Vec<(Option<String>, String)>;

fn yaml_runs(value: &serde_yaml_ng::Value, folder: Option<&str>, out: &mut Runs) {
    const FOLDER: &str = "working-directory";
    match value {
        serde_yaml_ng::Value::Mapping(map) => {
            let folder = map
                .get(FOLDER)
                .or_else(|| map.get("defaults")?.get("run")?.get(FOLDER))
                .and_then(serde_yaml_ng::Value::as_str)
                .or(folder);
            for (k, v) in map {
                if k.as_str() == Some("run")
                    && let Some(s) = v.as_str()
                {
                    out.push((folder.map(str::to_owned), s.to_owned()));
                } else {
                    yaml_runs(v, folder, out);
                }
            }
        }
        serde_yaml_ng::Value::Sequence(items) => {
            for item in items {
                yaml_runs(item, folder, out);
            }
        }
        _ => {}
    }
}

fn commands(runs: Runs) -> impl Iterator<Item = String> {
    runs.into_iter().map(|(folder, run)| {
        folder
            .map(|folder| {
                ["${{ github.workspace }}/", "${{github.workspace}}/"]
                    .into_iter()
                    .fold(folder, |folder, top| folder.replace(top, ""))
            })
            .and_then(|folder| {
                let quote = ['\'', '"']
                    .into_iter()
                    .find(|quote| !folder.contains(*quote))?;
                Some(format!("cd {quote}{folder}{quote}\n{run}"))
            })
            .unwrap_or(run)
    })
}

const COMPILERS: &[&str] = &[
    "@mdx-js/esbuild",
    "@mdx-js/loader",
    "@mdx-js/mdx",
    "@mdx-js/node-loader",
    "@mdx-js/preact",
    "@mdx-js/react",
    "@mdx-js/rollup",
    "@mdx-js/vue",
    "less",
    "node-sass",
    "remark-mdx",
    "sass",
    "sass-embedded",
    "stylus",
];

fn hook_scripts(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(read) = std::fs::read_dir(root.join(".husky")) {
        for entry in read.flatten() {
            if entry.file_type().is_ok_and(|t| !t.is_dir())
                && let Ok(text) = std::fs::read_to_string(entry.path())
            {
                out.push(text);
            }
        }
    }
    for name in [
        "lefthook.yml",
        "lefthook.yaml",
        ".lefthook.yml",
        "lefthook-local.yml",
    ] {
        if let Ok(text) = crate::engine::read_text(root.join(name))
            && let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(&text)
        {
            let mut runs = Runs::new();
            yaml_runs(&value, None, &mut runs);
            out.extend(commands(runs));
        }
    }
    out
}

type Parsed = (
    PathBuf,
    Module,
    Vec<(Target, Option<PathBuf>)>,
    Vec<(Target, Option<PathBuf>)>,
);

const ALIAS_FILES: usize = 32;

const BUNDLERS: &[&str] = &["rollup", "rspack", "vite", "webpack"];

fn shared_configs(ws: &Ws) -> Vec<(&str, PathBuf)> {
    let named = script_configs(&ws.dir, &ws.manifest);
    let mut out = Vec::new();
    for plugin in &ws.plugins {
        if !BUNDLERS.contains(&plugin.name.as_str()) {
            continue;
        }
        let own: Vec<PathBuf> = named
            .iter()
            .filter(|(binary, _)| *binary == plugin.name)
            .map(|(_, path)| path)
            .chain(&plugin.files)
            .filter(|path| is_script(path))
            .cloned()
            .collect();
        let count = own.len();
        let shared = with_imports(own, &ws.dir).into_iter().skip(count);
        let shared = shared.filter(|path| {
            let rel = rel_path(&ws.dir, path).to_ascii_lowercase();
            rel.contains("config") || BUNDLERS.iter().any(|name| rel.contains(name))
        });
        out.extend(shared.map(|path| (plugin.name.as_str(), path)));
    }
    out
}

fn alias_sources(ws: &Ws) -> Vec<PathBuf> {
    let near = ws.plugins.iter().flat_map(|plugin| {
        let near: Vec<&String> = plugin.config.iter().filter(|p| !p.contains("**")).collect();
        let near = Patterns::new(&near);
        let files = plugin.files.iter().cloned();
        files.filter(move |path| near.matches(&rel_path(&ws.dir, path)))
    });
    let named = script_configs(&ws.dir, &ws.manifest);
    let mut files: Vec<PathBuf> = Vec::new();
    for path in near.chain(named.into_iter().map(|(_, path)| path)) {
        if is_script(&path) && !files.contains(&path) {
            files.push(path);
        }
    }
    with_imports(files, &ws.dir)
}

fn with_imports(mut files: Vec<PathBuf>, folder: &Path) -> Vec<PathBuf> {
    let mut at = 0;
    while let Some(path) = files.get(at).cloned() {
        at += 1;
        let source = crate::engine::read_text(&path).unwrap_or_default();
        let dir = path.parent().unwrap_or(folder);
        for import in parse::parse(&path, &source, false).imports {
            if files.len() >= ALIAS_FILES || !import.specifier.starts_with('.') {
                continue;
            }
            for path in source_candidates(dir, &import.specifier) {
                if is_script(&path) && !files.contains(&path) {
                    files.push(path);
                }
            }
        }
    }
    files
}

fn config_aliases(ws: &Ws) -> Vec<alias::Mapping> {
    let mut out = Vec::new();
    if ws
        .plugins
        .iter()
        .any(|plugin| HTML_PLUGINS.contains(&plugin.name.as_str()))
    {
        out.extend(
            vite_roots(ws)
                .iter()
                .map(|root| alias::Mapping::new(root, "/*", &["*".to_owned()])),
        );
    }
    for path in &alias_sources(ws) {
        let dir = path.parent().unwrap_or(&ws.dir);
        let source = crate::engine::read_text(path).unwrap_or_default();
        for (key, target) in parse::config_aliases(path, &source) {
            let key = key.trim_end_matches("/*").trim_end_matches('/');
            let target = target
                .trim_start_matches('/')
                .trim_end_matches("/*")
                .trim_end_matches('/');
            let targets = |suffix: &str| {
                [dir, ws.dir.as_path()].map(|base| absolute(base, &format!("{target}{suffix}")))
            };
            if let Some(exact) = key.strip_suffix('$') {
                out.push(alias::Mapping::new(&ws.dir, exact, &targets("")));
            } else if !key.is_empty() {
                out.push(alias::Mapping::new(&ws.dir, key, &targets("")));
                out.push(alias::Mapping::new(
                    &ws.dir,
                    &format!("{key}/*"),
                    &targets("/*"),
                ));
            }
        }
    }
    out
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "tsconfig names are lowercase by convention"
)]
fn tsconfig_refs(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("tsconfig") || name.starts_with("jsconfig"))
            || !name.ends_with(".json")
        {
            continue;
        }
        let Ok(text) = crate::engine::read_text(entry.path()) else {
            continue;
        };
        let Ok(value) = json5::from_str::<Json>(&text) else {
            continue;
        };
        match value.get("extends") {
            Some(Json::String(s)) => out.push(s.clone()),
            Some(Json::Array(items)) => {
                out.extend(items.iter().filter_map(|v| v.as_str().map(str::to_owned)));
            }
            _ => {}
        }
        let options = value.get("compilerOptions");
        if options.and_then(|o| o.get("importHelpers")) == Some(&Json::Bool(true)) {
            out.push("tslib".to_owned());
        }
        if let Some(Json::Array(types)) = options.and_then(|o| o.get("types")) {
            for t in types.iter().filter_map(Json::as_str) {
                out.push(t.to_owned());
                out.push(types_package(t.split('/').next().unwrap_or(t)));
            }
        }
        if let Some(Json::String(source)) = options.and_then(|o| o.get("jsxImportSource")) {
            out.push(source.clone());
        }
        if let Some(Json::Array(plugins)) = options.and_then(|o| o.get("plugins")) {
            out.extend(
                plugins
                    .iter()
                    .filter_map(|p| p.get("name").and_then(Json::as_str).map(str::to_owned)),
            );
        }
    }
    out
}

fn candidates(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let value = value.trim();
    let value = value
        .rsplit_once("node_modules/")
        .map_or(value, |(_, rest)| rest);
    if value.is_empty() || value.len() > 214 || value.contains(' ') {
        return out;
    }
    if let Some(name) = package_name(value.trim_start_matches("module:")) {
        out.push(name);
    }
    let name = value.strip_prefix("plugin:").unwrap_or(value);
    let name = name.split(['/', ':']).next().unwrap_or(name);
    if value.starts_with("eslint:") {
        out.push("eslint".to_owned());
    }
    if value.starts_with('@') {
        if let Some((scope, rest)) = value.split_once('/') {
            let rest = rest.split('/').next().unwrap_or(rest);
            for prefix in [
                "eslint-config-",
                "eslint-plugin-",
                "prettier-plugin-",
                "stylelint-config-",
                "babel-plugin-",
                "babel-preset-",
            ] {
                out.push(format!("{scope}/{prefix}{rest}"));
            }
        }
        if let Some(scope) = value.split('/').next() {
            out.push(format!("{scope}/eslint-config"));
            out.push(format!("{scope}/eslint-plugin"));
        }
    } else if !name.is_empty() {
        for prefix in [
            "eslint-config-",
            "eslint-plugin-",
            "prettier-plugin-",
            "stylelint-config-",
            "babel-plugin-",
            "babel-preset-",
            "@babel/plugin-",
            "@babel/preset-",
            "postcss-",
            "@commitlint/config-",
            "remark-",
            "rehype-",
        ] {
            out.push(format!("{prefix}{name}"));
        }
    }
    out
}

fn flat_routes(folder: &Path, deep: bool) -> Vec<PathBuf> {
    let (mut files, _) = project_files(folder, &HashSet::new());
    files.retain(|path| {
        let inside = path.strip_prefix(folder).unwrap_or(path);
        let named = path
            .file_stem()
            .is_some_and(|stem| stem == "route" || stem == "index");
        match inside.components().count() {
            1 => true,
            2 => deep || named,
            _ => deep,
        }
    });
    files
}

fn routed_files(dir: &Path) -> Vec<PathBuf> {
    let root_directory = regex::Regex::new(r#"rootDirectory["']?\s*:\s*["'`]([^"'`]+)["'`]"#).ok();
    let app = regex::Regex::new(r#"appDirectory["']?\s*:\s*["']([^"']+)["']"#)
        .ok()
        .and_then(|pattern| {
            config_matches(
                dir,
                &["react-router.config.{js,jsx,ts,tsx,mjs,mts}".to_owned()],
            )
            .iter()
            .filter_map(|path| crate::engine::read_text(path).ok())
            .find_map(|text| Some(pattern.captures(&text)?.get(1)?.as_str().to_owned()))
        })
        .unwrap_or_else(|| "app".to_owned());
    let app = PathBuf::from(absolute(dir, &app));
    let scripts = |name: &str| {
        ["js", "jsx", "ts", "tsx", "mjs", "mts"]
            .map(|ext| app.join(format!("{name}.{ext}")))
            .into_iter()
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    let mut files = scripts("routes");
    if files.is_empty() {
        return Vec::new();
    }
    let mut folders = vec![app.clone()];
    let mut names: Vec<String> = Vec::new();
    let mut out = files.clone();
    out.extend(
        ["root", "entry.client", "entry.server"]
            .iter()
            .flat_map(|name| scripts(name)),
    );
    let mut at = 0;
    while let Some(routes) = files.get(at).cloned() {
        at += 1;
        let source = crate::engine::read_text(&routes).unwrap_or_default();
        if source.contains("flatRoutes") {
            let listed = root_directory
                .iter()
                .flat_map(|pattern| pattern.captures_iter(&source))
                .filter_map(|found| Some(absolute(&app, found.get(1)?.as_str())));
            for folder in listed.chain([absolute(&app, "routes")]) {
                let folder = Path::new(&folder);
                if folder.is_dir() && folder.starts_with(&app) {
                    out.extend(flat_routes(folder, folder != app));
                }
            }
        }
        let module = parse::parse(&routes, &source, true);
        let near = routes.parent().unwrap_or(&app);
        for import in &module.imports {
            if files.len() < ALIAS_FILES && import.specifier.starts_with('.') {
                for path in source_candidates(near, &import.specifier) {
                    if is_script(&path) && !files.contains(&path) {
                        files.push(path);
                    }
                }
            }
        }
        for name in module.strings {
            let name = name.trim_start_matches("./").trim_matches('/').to_owned();
            if name.is_empty() {
                continue;
            }
            for base in [dir, app.as_path()] {
                let folder = PathBuf::from(absolute(base, &name));
                if folder.starts_with(&app) && folder.is_dir() && !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
            names.push(name);
        }
    }
    for folder in &folders {
        out.extend(
            names
                .iter()
                .map(|name| PathBuf::from(absolute(folder, name)))
                .filter(|path| path.is_file()),
        );
    }
    out.retain(|path| is_script(path));
    out
}

struct Deputy<'w> {
    workspaces: &'w mut [Ws],
    names: BTreeSet<String>,
    strict: bool,
}

impl Deputy<'_> {
    fn chain(&self, ws: usize) -> Vec<usize> {
        let mut chain = vec![ws];
        if !self.strict
            && let Some(w) = self.workspaces.get(ws)
        {
            chain.extend(w.ancestors.iter().copied());
        }
        chain
    }

    fn listed(&self, ws: usize, package: &str) -> bool {
        self.workspaces
            .get(ws)
            .is_some_and(|w| w.all.contains(package))
    }

    fn reference(&mut self, ws: usize, package: &str) {
        if let Some(w) = self.workspaces.get_mut(ws) {
            _ = w.referenced.insert(package.to_owned());
        }
    }

    fn soft(&mut self, ws: usize, package: &str) {
        let chain = self.chain(ws);
        if let Some(found) = chain.iter().find(|w| self.listed(**w, package)) {
            self.reference(*found, package);
        }
    }

    fn external(
        &mut self,
        ws: usize,
        package: &str,
        specifier: &str,
        type_only: bool,
        resolved: bool,
    ) -> bool {
        if is_builtin(specifier) || RUNTIMES.contains(&package) {
            return true;
        }
        let Some(w) = self.workspaces.get(ws) else {
            return true;
        };
        if w.name == package {
            return true;
        }
        let chain = self.chain(ws);
        let closest = chain.iter().copied().find(|c| self.listed(*c, package));
        let types = (!package.starts_with("@types/")).then(|| types_package(package));
        let closest_types = types
            .as_ref()
            .and_then(|t| chain.iter().copied().find(|c| self.listed(*c, t)));
        if let (Some(ct), Some(t)) = (closest_types, &types)
            && !self
                .workspaces
                .get(ct)
                .is_some_and(|w| w.has_types.contains(package))
        {
            self.reference(ct, t);
        }
        if let Some(c) = closest {
            self.reference(c, package);
            return true;
        }
        if closest_types.is_some() && type_only {
            return true;
        }
        let w = self.workspaces.get(ws);
        if w.is_some_and(|w| w.engines.contains(package)) {
            return true;
        }
        if !self.strict && self.names.contains(package) && w.is_some_and(|w| w.private) {
            self.reference(ws, package);
            return true;
        }
        if !self.strict && resolved {
            for c in &chain {
                let hosted = self.workspaces.get(*c).is_some_and(|w| {
                    w.hosts
                        .get(package)
                        .is_some_and(|hosts| hosts.iter().any(|h| w.all.contains(h)))
                });
                if hosted {
                    self.reference(*c, package);
                    return true;
                }
            }
        }
        self.reference(ws, package);
        false
    }

    fn hold(&mut self, ws: usize, binary: &str) {
        if plugins::GLOBAL_BINARIES.contains(binary) {
            return;
        }
        for c in self.chain(ws) {
            if let Some(w) = self.workspaces.get_mut(c) {
                w.held = true;
            }
        }
    }

    fn binary(&mut self, ws: usize, binary: &str) -> bool {
        let chain = self.chain(ws);
        for c in &chain {
            let packages = self
                .workspaces
                .get(*c)
                .and_then(|w| w.binaries.get(binary))
                .cloned();
            if let Some(packages) = packages {
                for package in packages {
                    self.reference(*c, &package);
                }
                return true;
            }
        }
        false
    }
}

fn is_referenced(ws: &Ws, dependency: &str, visited: &mut BTreeSet<String>) -> bool {
    if ws.referenced.contains(dependency) {
        return true;
    }
    if !visited.insert(dependency.to_owned()) {
        return false;
    }
    if let Some(typed) = from_types_package(dependency) {
        if DEFINITELY_TYPED_IGNORED.contains(&typed.as_str()) {
            return true;
        }
        if ws.has_types.contains(&typed) {
            return false;
        }
        let hosts: Vec<String> = ws
            .hosts
            .get(dependency)
            .into_iter()
            .chain(ws.hosts.get(&typed))
            .flatten()
            .cloned()
            .collect();
        if !hosts.is_empty() {
            return hosts.iter().any(|h| is_referenced(ws, h, visited));
        }
        return ws.referenced.contains(dependency) && ws.referenced.contains(&typed);
    }
    let hosts: Vec<String> = ws
        .hosts
        .get(dependency)
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    hosts.iter().any(|h| is_referenced(ws, h, visited))
}

fn is_ambient(module: &Module, source: &str) -> bool {
    let referenced = |specifier: &str| {
        source.lines().any(|line| {
            line.trim_start().starts_with("///")
                && line.contains(specifier.trim_start_matches("./"))
        })
    };
    (module.imports.iter().all(|i| referenced(&i.specifier))
        && module.exports.is_empty()
        && module.reexports.is_empty())
        || source.contains("declare global")
        || source.contains("declare module")
}

#[expect(clippy::too_many_lines, reason = "the analysis is one pipeline")]
pub(crate) fn analyze(root: &Path, options: &Options) -> Result<Analysis> {
    let config = config::load(root, options.config.as_deref())?;
    let mut workspaces = discover_workspaces(root, &config);
    if workspaces.is_empty() {
        return Ok(Analysis::default());
    }
    let root_tests = workspaces
        .first()
        .is_some_and(|w| runs_tests(&w.manifest, &["node"], "--test"));
    let production = options.production;
    let root_deps: BTreeSet<String> = workspaces.first().map_or_default(|w| w.all.clone());
    let mut lock = binaries::load(root);
    for ws in &workspaces {
        let known = binaries::from_json(&ws.name, &ws.manifest);
        drop(lock.insert(ws.name.clone(), known));
    }
    for (index, ws) in workspaces.iter_mut().enumerate() {
        install_metadata(ws, root, production, &lock);
        let mut deps = ws.all.clone();
        if index != 0 {
            deps.extend(root_deps.iter().cloned());
        }
        ws.plugins = plugins::enabled(&deps, &ws.scope.plugins, &ws.dir, root, ws.rel == ".");
        let lists: Vec<&[String]> = ws.plugins.iter().map(|p| p.config.as_slice()).collect();
        let found = find_configs(&ws.dir, &lists);
        for (plugin, files) in ws.plugins.iter_mut().zip(found) {
            plugin.files = files;
            let settings: Vec<Json> = plugin
                .files
                .iter()
                .filter(|path| is_script(path))
                .filter_map(|path| {
                    let text = crate::engine::read_text(path).ok()?;
                    parse::config_object(path, &text)
                })
                .collect();
            plugin.move_sources(&ws.dir, &settings);
            ws.scope
                .ignore_dependencies
                .extend(plugin.ignore_dependencies.iter().cloned());
            ws.scope
                .ignore_unresolved
                .extend(plugin.ignore_unresolved.iter().cloned());
        }
        if ws.plugins.iter().any(|p| p.name == "rails-importmap") {
            ws.scope
                .ignore_dependencies
                .extend(plugins::pinned_names(&ws.dir));
        }
        let mut entry: Vec<String> = ws.scope.entry.clone().map_or_else(
            || {
                vec![
                    format!("{{index,cli,main}}.{DEFAULT_EXTENSIONS}!"),
                    format!("src/{{index,cli,main}}.{DEFAULT_EXTENSIONS}!"),
                ]
            },
            |e| {
                e.into_iter()
                    .map(|p| {
                        if production {
                            p
                        } else {
                            p.trim_end_matches('!').to_owned()
                        }
                    })
                    .collect()
            },
        );
        if production && ws.scope.entry.is_some() && entry.iter().all(|e| !e.ends_with('!')) {
            entry = entry.into_iter().map(|e| format!("{e}!")).collect();
        }
        ws.entry = vec![Patterns::new(&expand(&entry, production))];
        let mut project = ws.scope.project.clone().map_or_else(
            || vec![format!("**/*.{DEFAULT_EXTENSIONS}")],
            |p| expand(&p, false),
        );
        let sources = site_roots(&ws.manifest);
        for plugin in &ws.plugins {
            let mut patterns = Patterns::new(&plugin.production);
            if !production {
                for pattern in &plugin.entry {
                    patterns.add(pattern);
                }
                if plugin.name == "vitepress" {
                    for source in &sources {
                        for pattern in &plugin.entry {
                            patterns.add(&format!("{source}/{pattern}"));
                        }
                    }
                }
            }
            ws.entry.push(patterns);
            project.extend(plugin.project.iter().cloned());
            match plugin.name.as_str() {
                "vue" | "nuxt" => project.push("**/*.vue".to_owned()),
                "svelte" | "sveltekit" => project.push("**/*.svelte".to_owned()),
                "astro" => {
                    project.push("**/*.astro".to_owned());
                    project.push("**/*.mdx".to_owned());
                }
                "mdx" | "next-mdx" | "docusaurus" | "storybook" => {
                    project.push("**/*.mdx".to_owned());
                }
                _ => {}
            }
        }
        let node = ws.plugins.iter().any(|plugin| plugin.name == "node");
        if !production
            && (node && (root_tests || runs_tests(&ws.manifest, &["node"], "--test"))
                || runs_tests(&ws.manifest, &["tsx"], "--test"))
        {
            ws.entry.push(Patterns::new(&NODE_TESTS.map(str::to_owned)));
        }
        ws.project = Patterns::new(&project);
        ws.ignore = Patterns::new(&ws.scope.ignore);
    }
    let root_ignore = if config.workspaces.is_empty() {
        Patterns::default()
    } else {
        Patterns::new(&config.root.ignore)
    };
    let mut workspace_dirs: Vec<(PathBuf, usize)> = workspaces
        .iter()
        .enumerate()
        .map(|(i, w)| (w.dir.clone(), i))
        .collect();
    workspace_dirs.sort_by_key(|(d, _)| std::cmp::Reverse(d.as_os_str().len()));

    let owned_dirs: HashSet<PathBuf> = workspaces.iter().map(|w| w.dir.clone()).collect();
    let (all_files, separate) = project_files(root, &owned_dirs);
    let mut owned: Vec<Vec<(PathBuf, String)>> = vec![Vec::new(); workspaces.len()];
    for file in all_files {
        if let Some((dir, ws)) = workspace_dirs.iter().find(|(d, _)| file.starts_with(d))
            && let Some(list) = owned.get_mut(*ws)
        {
            let rel = rel_path(dir, &file);
            list.push((file, rel));
        }
    }

    let root_php = pages::served_by_php(root);
    let php: Vec<bool> = workspaces
        .iter()
        .map(|ws| root_php || pages::served_by_php(&ws.dir))
        .collect();
    let pages = if php.contains(&true) {
        pages::Pages::read(root)
    } else {
        pages::Pages::default()
    };
    let is_module = |path: &Path| {
        crate::engine::read_text(path).is_ok_and(|source| parse::is_module(path, &source))
    };

    let used_by_files: Vec<BTreeSet<&str>> = workspaces
        .iter()
        .zip(&owned)
        .map(|(ws, files)| binaries::used_by_files(&ws.dir, files))
        .collect();
    let mut entries: BTreeSet<PathBuf> = BTreeSet::new();
    let mut string_files: HashSet<PathBuf> = HashSet::new();
    let mut config_texts: Vec<(usize, String)> = Vec::new();
    let mut config_patterns: Vec<Patterns> = Vec::new();
    let mut ws_scripts: Vec<(usize, String, bool)> = Vec::new();
    let mut project_sets: Vec<BTreeSet<PathBuf>> = vec![BTreeSet::new(); workspaces.len()];
    entries.extend(
        config
            .file
            .iter()
            .filter(|path| is_script(path) && path.starts_with(root))
            .cloned(),
    );
    for (index, ws) in workspaces.iter().enumerate() {
        let files = owned.get(index).map_or_default(Vec::as_slice);
        for (path, rel) in files {
            if ws.entry.iter().any(|p| p.matches(rel))
                || (php.get(index) == Some(&true) && pages.name(rel) && is_module(path))
            {
                _ = entries.insert(path.clone());
            }
            if ws.project.matches(rel)
                && let Some(set) = project_sets.get_mut(index)
            {
                _ = set.insert(path.clone());
            }
        }
        if ws
            .plugins
            .iter()
            .any(|plugin| plugin.name == "react-router")
        {
            entries.extend(routed_files(&ws.dir));
        }
        if ws.plugins.iter().any(|plugin| plugin.name == "vitepress") {
            let (files, packages) = page_references(&ws.dir);
            config_texts.extend(packages.into_iter().map(|package| (index, package)));
            for file in files {
                let parent = file.parent().unwrap_or(&ws.dir);
                let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
                entries.extend(
                    source_candidates(parent, name)
                        .into_iter()
                        .filter(|path| is_script(path)),
                );
            }
        }
        let layout = exports::Layout::read(&ws.dir);
        for entry in manifest_entries(&ws.manifest) {
            let found = if entry.contains('*') {
                let hidden = exports::hidden_targets(&ws.manifest, &entry);
                exports::wildcard_entries(files, &entry, &hidden, &layout)
            } else {
                let moved = layout.source_of(&entry);
                [moved, Some(entry)]
                    .into_iter()
                    .flatten()
                    .map(|entry| source_candidates(&ws.dir, &entry))
                    .find(|found| !found.is_empty())
                    .unwrap_or_default()
            };
            for path in found {
                if is_script(&path) {
                    _ = entries.insert(path);
                }
            }
        }
        if let Some(included) = tsconfig::included(root, &ws.dir) {
            entries.extend(
                files
                    .iter()
                    .filter(|(path, _)| is_declaration(path))
                    .filter(|(path, _)| included.matches(&rel_path(root, path)))
                    .map(|(path, _)| path.clone()),
            );
        }
        if let Some(Json::Object(scripts)) = ws.manifest.get("scripts") {
            for (name, script) in scripts {
                if let Some(script) = script.as_str() {
                    let prod = matches!(
                        name.as_str(),
                        "start" | "build" | "postinstall" | "prepare" | "preinstall" | "install"
                    );
                    if !production || prod {
                        ws_scripts.push((index, script.to_owned(), true));
                    }
                }
            }
        }
        if let Some(Json::Object(hooks)) = ws.manifest.pointer("/husky/hooks") {
            config_texts.push((index, "husky".to_owned()));
            ws_scripts.extend(
                hooks
                    .values()
                    .filter_map(Json::as_str)
                    .map(|script| (index, script.to_owned(), true)),
            );
        }
        for pointer in ["/config/commitizen", "/imports"] {
            if let Some(value) = ws.manifest.pointer(pointer) {
                let mut strings = Vec::new();
                value_strings(value, &mut strings);
                if pointer == "/config/commitizen" {
                    strings.push("commitizen".to_owned());
                }
                config_texts.extend(strings.into_iter().map(|text| {
                    let name = text.trim_start_matches("./");
                    let name = name.strip_prefix("node_modules/").unwrap_or(&text);
                    (index, name.to_owned())
                }));
            }
        }
        for key in ["lint-staged", "nano-staged", "simple-git-hooks"] {
            if let Some(value) = ws.manifest.get(key) {
                let mut strings = Vec::new();
                value_strings(value, &mut strings);
                for script in strings {
                    ws_scripts.push((index, script, true));
                }
            }
        }
        for key in [
            "prettier",
            "eslintConfig",
            "stylelint",
            "babel",
            "jest",
            "commitlint",
            "release",
            "remarkConfig",
            "ava",
            "mocha",
            "c8",
            "nyc",
            "xo",
        ] {
            if let Some(value) = ws.manifest.get(key) {
                let mut strings = Vec::new();
                collect_strings(value, &mut strings);
                config_texts.push((index, strings.join("\n")));
            }
        }
        let named = script_configs(&ws.dir, &ws.manifest);
        for plugin in &ws.plugins {
            config_texts.extend(plugin.dependencies.iter().map(|d| (index, d.clone())));
            let named = named
                .iter()
                .filter(|(binary, path)| *binary == plugin.name && !plugin.files.contains(path))
                .map(|(_, path)| path);
            for path in plugin.files.iter().chain(named) {
                if path.file_name().is_some_and(|n| n != "package.json") {
                    let text = crate::engine::read_text(path).unwrap_or_default();
                    config_texts.extend(
                        implied_dependencies(&plugin.name, &text)
                            .into_iter()
                            .map(|d| (index, d)),
                    );
                    if plugin.name == "mocha" {
                        let settings = mocha_settings(path, &text).unwrap_or_default();
                        config_patterns.push(mocha_tests(root, &ws.dir, &settings));
                    }
                }
                if is_script(path) {
                    let (files, patterns) = config_inputs(root, ws, &plugin.name, path);
                    entries.extend(files);
                    config_patterns.push(patterns);
                    _ = string_files.insert(path.clone());
                    _ = entries.insert(path.clone());
                } else if path.file_name().is_some_and(|n| n != "package.json")
                    && let Ok(text) = crate::engine::read_text(path)
                {
                    entries.extend(json_scripts(&ws.dir, path, &text));
                    config_texts.push((index, text));
                }
            }
            for pattern in &plugin.entry {
                let base = base_dir(pattern);
                if !base.is_empty() && base == pattern.as_str() && !is_script(Path::new(base)) {
                    let path = ws.dir.join(base);
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        config_texts.push((index, text));
                    }
                }
            }
        }
        let (files, patterns) = manifest_inputs(root, ws);
        entries.extend(files);
        config_patterns.extend(patterns);
        for (plugin, path) in shared_configs(ws) {
            _ = string_files.insert(path.clone());
            let (files, patterns) = config_inputs(root, ws, plugin, &path);
            entries.extend(files);
            config_patterns.push(patterns);
        }
        let (scripts, globs) = html_entries(root, ws);
        entries.extend(scripts);
        config_patterns.extend(globs);
        config_texts.extend(css_dependencies(&ws.dir).into_iter().map(|d| (index, d)));
        config_texts.extend(COMPILERS.iter().map(|name| (index, (*name).to_owned())));
        for reference in tsconfig_refs(&ws.dir) {
            config_texts.push((index, reference));
        }
        if index == 0 && !production {
            for script in workflow_scripts(root) {
                ws_scripts.push((index, script, false));
            }
            for script in hook_scripts(root) {
                ws_scripts.push((index, script, false));
            }
        }
    }
    let mut parsed_scripts: Vec<(usize, scripts::Parsed, bool)> = Vec::new();
    for (index, script, report) in ws_scripts {
        let parsed = scripts::parse(&script);
        if let Some(ws) = workspaces.get(index) {
            if script.contains("vitest") && script.contains("--coverage") {
                config_texts.push((index, "@vitest/coverage-v8".to_owned()));
                config_texts.push((index, "@vitest/coverage-istanbul".to_owned()));
            }
            for file in &parsed.files {
                for path in source_candidates(&ws.dir, file)
                    .into_iter()
                    .chain(source_candidates(root, file))
                {
                    if is_script(&path) {
                        _ = entries.insert(path);
                        break;
                    }
                }
            }
            for patterns in &parsed.commands {
                let patterns = patterns.iter().map(|pattern| {
                    let (sign, body) = scripts::signed(pattern);
                    let path = absolute(&ws.dir, body);
                    format!("{sign}{}", rel_path(root, Path::new(&path)))
                });
                config_patterns.push(Patterns::new(&patterns.collect::<Vec<_>>()));
            }
            for (_, file) in &parsed.configs {
                let path = PathBuf::from(absolute(&ws.dir, file));
                if path.file_name().is_some_and(|name| name == "package.json") {
                    continue;
                }
                if is_script(&path) && path.is_file() {
                    _ = string_files.insert(path.clone());
                    _ = entries.insert(path);
                } else if path.is_file()
                    && let Ok(text) = crate::engine::read_text(&path)
                {
                    config_texts.push((index, text));
                }
            }
        }
        parsed_scripts.push((index, parsed, report));
    }
    config_patterns.retain(|patterns| !patterns.is_empty());
    entries.extend(
        owned
            .iter()
            .flatten()
            .map(|(path, _)| path)
            .filter(|path| {
                let rel = rel_path(root, path);
                config_patterns
                    .iter()
                    .any(|patterns| patterns.matches(&rel))
            })
            .cloned(),
    );

    let primary = resolver(true);
    let fallback = resolver(false);
    let mut paths: Vec<alias::Mapping> = workspaces
        .iter()
        .flat_map(|ws| {
            ws.scope
                .paths
                .iter()
                .map(|(key, targets)| alias::Mapping::new(&ws.dir, key, targets))
        })
        .collect();
    alias::sort(&mut paths);
    let mut mappings: Vec<alias::Mapping> = workspaces
        .iter()
        .flat_map(|ws| {
            ws.plugins
                .iter()
                .flat_map(|plugin| &plugin.alias)
                .map(|(key, targets)| alias::Mapping::new(&ws.dir, key, targets))
        })
        .collect();
    mappings.extend(workspaces.iter().flat_map(config_aliases));
    alias::sort(&mut mappings);
    let workspace_names: HashMap<String, usize> = workspaces
        .iter()
        .enumerate()
        .map(|(i, w)| (w.name.clone(), i))
        .collect();
    let mut graph = Graph {
        gitignores: Mutex::default(),
        root: root.to_path_buf(),
        resolvers: [&primary, &fallback],
        paths,
        mappings,
        nodes: Vec::new(),
        index: HashMap::new(),
        workspace_dirs,
        workspace_names,
        workspace_paths: workspaces.iter().map(|w| w.dir.clone()).collect(),
        string_files,
    };
    graph.build(&entries);

    let entry_index: HashSet<usize> = entries
        .iter()
        .filter_map(|p| graph.index.get(p).copied())
        .collect();
    let mut marker = Marker {
        nodes: &graph.nodes,
        used: vec![Used::default(); graph.nodes.len()],
        seen: HashSet::new(),
        seen_all: HashSet::new(),
    };
    for (index, node) in graph.nodes.iter().enumerate() {
        let ws_include = node
            .ws
            .and_then(|w| workspaces.get(w))
            .and_then(|w| w.scope.include_entry_exports)
            .unwrap_or(options.include_entry_exports);
        if entry_index.contains(&index) && !ws_include {
            marker.mark_all(index, false);
        }
        for (import, target) in node.module.imports.iter().zip(&node.import_targets) {
            let Target::File(to) = target else {
                continue;
            };
            if import.all {
                marker.mark_all(*to, import.namespace.is_some());
            }
            for binding in &import.names {
                marker.mark(
                    *to,
                    &binding.name,
                    binding.members.as_ref(),
                    import.namespace.as_deref(),
                );
            }
        }
        for (reexport, target) in node.module.reexports.iter().zip(&node.reexport_targets) {
            if let (Target::File(to), true) = (target, entry_index.contains(&index) && !ws_include)
            {
                match &reexport.kind {
                    ReExportKind::Named { imported, .. } => {
                        marker.mark(*to, &imported.clone(), None, None);
                    }
                    _ => marker.mark_all(*to, false),
                }
            }
        }
    }
    let used = marker.used;

    let mut issues: Vec<Issue> = Vec::new();
    let mut plan = fix::Plan::default();
    let ws_of = |node: &Node| node.ws.and_then(|w| workspaces.get(w));
    let ignored = |node: &Node| {
        root_ignore.matches(&node.rel)
            || is_separate(&node.path, &separate, &owned_dirs)
            || ws_of(node).is_some_and(|w| w.ignore.matches(&rel_path(&w.dir, &node.path)))
    };

    let reachable: HashSet<&PathBuf> = graph.nodes.iter().map(|n| &n.path).collect();
    for (index, set) in project_sets.iter().enumerate() {
        let Some(ws) = workspaces.get(index) else {
            continue;
        };
        for path in set {
            if reachable.contains(path) {
                continue;
            }
            let rel = rel_path(root, path);
            let ws_rel = rel_path(&ws.dir, path);
            if root_ignore.matches(&rel) || ws.ignore.matches(&ws_rel) {
                continue;
            }
            if php.get(index) == Some(&true)
                && (ws_rel.starts_with("public/")
                    || ws_rel.starts_with("vendor/")
                    || !is_module(path))
            {
                continue;
            }
            let name = path.to_string_lossy();
            if name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts") {
                let source = std::fs::read_to_string(path).unwrap_or_default();
                let module = parse::parse(path, &source, false);
                if is_ambient(&module, &source) {
                    continue;
                }
            }
            plan.files.push(path.clone());
            issues.push(Issue {
                kind: Kind::Files,
                file: rel.clone(),
                name: rel,
                namespace: None,
                symbol: None,
                at: None,
                group: Vec::new(),
                warn: false,
            });
        }
    }

    for (index, node) in graph.nodes.iter().enumerate() {
        let Some(ws) = ws_of(node) else {
            continue;
        };
        if ignored(node) {
            continue;
        }
        let used = used.get(index).cloned().unwrap_or_default();
        let at = |pos: u32| {
            let (line, col) = node.module.line_col(pos);
            Some(Position {
                line,
                col,
                pos: pos as usize,
            })
        };
        let in_file = ws.scope.ignore_exports_used_in_file.unwrap_or(false);
        let is_entry = entry_index.contains(&index)
            && !ws
                .scope
                .include_entry_exports
                .unwrap_or(options.include_entry_exports);
        if !is_entry && !used.all {
            for export in &node.module.exports {
                let usage = used.names.get(&export.name);
                if export.public {
                    continue;
                }
                if let Some(usage) = usage {
                    if export.kind == ExportKind::Enum {
                        let members = usage.as_ref();
                        let local = export
                            .local
                            .as_deref()
                            .and_then(|l| node.module.local.get(l));
                        if local.is_some_and(|u| u.whole) {
                            continue;
                        }
                        for member in &export.members {
                            let used_member = members.is_none_or(|m| m.contains(&member.name))
                                || local.is_some_and(|u| u.members.contains(&member.name))
                                || matches_name(&ws.scope.ignore_members, &member.name);
                            if !used_member {
                                issues.push(Issue {
                                    kind: Kind::EnumMembers,
                                    file: node.rel.clone(),
                                    name: member.name.clone(),
                                    namespace: Some(export.name.clone()),
                                    symbol: None,
                                    at: at(member.pos),
                                    group: Vec::new(),
                                    warn: false,
                                });
                            }
                        }
                    }
                    continue;
                }
                if (in_file || export.kind.is_type())
                    && export
                        .local
                        .as_deref()
                        .and_then(|l| node.module.local.get(l))
                        .is_some_and(|u| u.whole || u.typed || !u.members.is_empty())
                {
                    continue;
                }
                if export
                    .local
                    .as_deref()
                    .and_then(|l| node.module.local.get(l))
                    .is_some_and(|u| u.typed)
                {
                    continue;
                }
                let is_type = export.kind.is_type();
                let (kind, namespace) = if used.namespace_all {
                    (
                        if is_type {
                            Kind::NsTypes
                        } else {
                            Kind::NsExports
                        },
                        None,
                    )
                } else if is_type {
                    (Kind::Types, used.namespaces.iter().next().cloned())
                } else {
                    (Kind::Exports, used.namespaces.iter().next().cloned())
                };
                if let Some(range) = export.fix {
                    plan.exports.push(fix::Removal {
                        path: node.path.clone(),
                        kind,
                        range,
                    });
                }
                issues.push(Issue {
                    kind,
                    file: node.rel.clone(),
                    name: export.name.clone(),
                    namespace,
                    symbol: match export.kind {
                        ExportKind::Unknown => None,
                        ExportKind::Variable if export.name != "default" => None,
                        other => Some(other.label()),
                    },
                    at: at(export.pos),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
        if !is_entry && !used.all {
            for reexport in &node.module.reexports {
                let exported = match &reexport.kind {
                    ReExportKind::Named { imported, exported } if imported != exported => exported,
                    ReExportKind::Namespace { exported } => exported,
                    ReExportKind::Named { .. } | ReExportKind::Star => continue,
                };
                if used.names.contains_key(exported) {
                    continue;
                }
                let kind = match (used.namespace_all, reexport.typed) {
                    (true, true) => Kind::NsTypes,
                    (true, false) => Kind::NsExports,
                    (false, true) => Kind::Types,
                    (false, false) => Kind::Exports,
                };
                issues.push(Issue {
                    kind,
                    file: node.rel.clone(),
                    name: exported.clone(),
                    namespace: if used.namespace_all {
                        None
                    } else {
                        used.namespaces.iter().next().cloned()
                    },
                    symbol: None,
                    at: at(reexport.at),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
        let mut by_local: BTreeMap<&str, Vec<&parse::Export>> = BTreeMap::new();
        for export in &node.module.exports {
            if let Some(local) = export.local.as_deref() {
                by_local.entry(local).or_default().push(export);
            }
        }
        for (_, group) in by_local {
            if group.len() > 1 {
                let mut group = group;
                group.sort_by_key(|e| e.pos);
                issues.push(Issue {
                    kind: Kind::Duplicates,
                    file: node.rel.clone(),
                    name: group
                        .iter()
                        .map(|e| e.name.as_str())
                        .collect::<Vec<_>>()
                        .join("|"),
                    namespace: None,
                    symbol: None,
                    at: None,
                    group: group.iter().map(|e| (e.name.clone(), at(e.pos))).collect(),
                    warn: false,
                });
            }
        }
        for (import, target) in node.module.imports.iter().zip(&node.import_targets) {
            if matches!(target, Target::Unresolved)
                && !matches_name(&ws.scope.ignore_unresolved, &import.specifier)
            {
                issues.push(Issue {
                    kind: Kind::Unresolved,
                    file: node.rel.clone(),
                    name: import.specifier.clone(),
                    namespace: None,
                    symbol: None,
                    at: at(import.pos),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
        for (reexport, target) in node.module.reexports.iter().zip(&node.reexport_targets) {
            if matches!(target, Target::Unresolved)
                && !matches_name(&ws.scope.ignore_unresolved, &reexport.specifier)
            {
                issues.push(Issue {
                    kind: Kind::Unresolved,
                    file: node.rel.clone(),
                    name: reexport.specifier.clone(),
                    namespace: None,
                    symbol: None,
                    at: at(reexport.pos),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
    }

    let names: BTreeSet<String> = workspaces.iter().map(|w| w.name.clone()).collect();
    let mut unlisted: Vec<(usize, Issue)> = Vec::new();
    let mut unlisted_binaries: Vec<(usize, String)> = Vec::new();
    {
        let workspaces_scripts: Vec<BTreeSet<String>> = workspaces
            .iter()
            .map(|w| {
                w.manifest
                    .get("scripts")
                    .and_then(Json::as_object)
                    .map_or_default(|o| o.keys().cloned().collect())
            })
            .collect();
        let mut deputy = Deputy {
            workspaces: &mut workspaces,
            names,
            strict: options.strict,
        };
        for (ws, packages) in used_by_files.iter().enumerate() {
            for package in packages {
                deputy.soft(ws, package);
            }
        }
        for node in &graph.nodes {
            let Some(ws) = node.ws else {
                continue;
            };
            let externals = node
                .module
                .imports
                .iter()
                .map(|i| (i.specifier.as_str(), i.pos, i.type_only))
                .zip(&node.import_targets)
                .chain(
                    node.module
                        .reexports
                        .iter()
                        .map(|r| (r.specifier.as_str(), r.pos, false))
                        .zip(&node.reexport_targets),
                );
            for ((specifier, pos, type_only), target) in externals {
                let internal = match target {
                    Target::External { .. } => None,
                    _ => package_name(specifier).filter(|name| deputy.names.contains(name)),
                };
                let missing = match (target, &internal) {
                    (Target::External { package, resolved }, _) => (!deputy
                        .external(ws, package, specifier, type_only, *resolved))
                    .then(|| package.clone()),
                    (_, Some(name)) => (!deputy.external(ws, name, specifier, type_only, true))
                        .then(|| name.clone()),
                    _ => None,
                };
                if let Some(package) = missing {
                    let (line, col) = node.module.line_col(pos);
                    unlisted.push((
                        ws,
                        Issue {
                            kind: Kind::Unlisted,
                            file: node.rel.clone(),
                            name: package,
                            namespace: None,
                            symbol: None,
                            at: Some(Position {
                                line,
                                col,
                                pos: pos as usize,
                            }),
                            group: Vec::new(),
                            warn: false,
                        },
                    ));
                }
            }
            if graph.string_files.contains(&node.path) {
                for value in &node.module.strings {
                    for candidate in candidates(value) {
                        deputy.soft(ws, &candidate);
                    }
                }
            }
        }
        for (ws, text) in &config_texts {
            for token in tokens(text) {
                for candidate in candidates(&token) {
                    deputy.soft(*ws, &candidate);
                }
            }
        }
        for (ws, parsed, report) in &parsed_scripts {
            for package in &parsed.packages {
                deputy.soft(*ws, package);
            }
            let names = workspaces_scripts.get(*ws);
            for binary in &parsed.optional_binaries {
                if !deputy.binary(*ws, binary) {
                    deputy.hold(*ws, binary);
                }
                deputy.soft(*ws, binary);
            }
            for tool in &parsed.tools {
                if names.is_some_and(|names| names.contains(tool)) {
                    continue;
                }
                if !deputy.binary(*ws, tool) {
                    deputy.hold(*ws, tool);
                }
                deputy.soft(*ws, tool);
            }
            for binary in &parsed.binaries {
                if deputy.binary(*ws, binary) {
                    continue;
                }
                deputy.hold(*ws, binary);
                if !report || names.is_some_and(|names| names.contains(binary)) {
                    continue;
                }
                unlisted_binaries.push((*ws, binary.clone()));
            }
        }
    }
    for (ws, issue) in unlisted {
        let Some(w) = workspaces.get(ws) else {
            continue;
        };
        let inside = rel_path(&w.dir, &root.join(&issue.file));
        if matches_name(&w.scope.ignore_dependencies, &issue.name)
            || root_ignore.matches(&issue.file)
            || w.ignore.matches(&inside)
        {
            continue;
        }
        issues.push(issue);
    }
    let mut seen_binaries = BTreeSet::new();
    for (ws, binary) in unlisted_binaries {
        let Some(w) = workspaces.get(ws) else {
            continue;
        };
        if plugins::GLOBAL_BINARIES.contains(&binary)
            || matches_name(&w.scope.ignore_binaries, &binary)
            || !seen_binaries.insert((ws, binary.clone()))
        {
            continue;
        }
        issues.push(Issue {
            kind: Kind::Binaries,
            file: rel_path(root, &w.dir.join("package.json")),
            name: binary,
            namespace: None,
            symbol: None,
            at: None,
            group: Vec::new(),
            warn: false,
        });
    }
    for ws in &workspaces {
        let manifest = rel_path(root, &ws.dir.join("package.json"));
        let mut production_deps: Vec<&String> = ws.deps.iter().collect();
        if options.strict {
            production_deps.extend(ws.peer.iter().filter(|p| !ws.optional_peer.contains(*p)));
        }
        for dep in production_deps {
            if is_referenced(ws, dep, &mut BTreeSet::new())
                || IGNORED_DEPENDENCIES.contains(&dep.as_str())
                || matches_name(&ws.scope.ignore_dependencies, dep)
            {
                continue;
            }
            if ws.keeps(dep) {
                plan.kept.push("dependencies");
            } else {
                plan.dependencies.push((
                    ws.dir.join("package.json"),
                    "dependencies".to_owned(),
                    dep.clone(),
                ));
            }
            issues.push(Issue {
                kind: Kind::Dependencies,
                file: manifest.clone(),
                name: dep.clone(),
                namespace: None,
                symbol: None,
                at: package_location(&ws.manifest_text, "dependencies", dep)
                    .or_else(|| package_location(&ws.manifest_text, "optionalDependencies", dep)),
                group: Vec::new(),
                warn: false,
            });
        }
        if !production {
            for dep in &ws.dev {
                let in_deps = ws.deps.contains(dep);
                if !in_deps && is_referenced(ws, dep, &mut BTreeSet::new()) {
                    continue;
                }
                if (IGNORED_DEPENDENCIES.contains(&dep.as_str()) && !in_deps)
                    || matches_name(&ws.scope.ignore_dependencies, dep)
                {
                    continue;
                }
                if ws.keeps(dep) {
                    plan.kept.push("devDependencies");
                } else {
                    plan.dependencies.push((
                        ws.dir.join("package.json"),
                        "devDependencies".to_owned(),
                        dep.clone(),
                    ));
                }
                issues.push(Issue {
                    kind: Kind::DevDependencies,
                    file: manifest.clone(),
                    name: dep.clone(),
                    namespace: None,
                    symbol: None,
                    at: package_location(&ws.manifest_text, "devDependencies", dep),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
        for dep in &ws.optional_peer {
            if ws.referenced.contains(dep) && !ws.deps.contains(dep) && !ws.dev.contains(dep) {
                issues.push(Issue {
                    kind: Kind::OptionalPeerDependencies,
                    file: manifest.clone(),
                    name: dep.clone(),
                    namespace: None,
                    symbol: None,
                    at: package_location(&ws.manifest_text, "peerDependencies", dep),
                    group: Vec::new(),
                    warn: false,
                });
            }
        }
    }

    let enabled = enabled_kinds(&config, options);
    if enabled.contains(&Kind::Cycles) {
        issues.extend(cycles(&graph));
    }
    let workspace_filter = options.workspace.as_ref().and_then(|w| {
        workspaces
            .iter()
            .find(|ws| ws.name == *w || ws.rel == *w || ws.rel == w.trim_start_matches("./"))
            .map(|ws| rel_path(root, &ws.dir))
    });
    let ignore_issues: Vec<(Patterns, Vec<String>)> = config
        .ignore_issues
        .iter()
        .map(|(p, t)| (Patterns::new(std::slice::from_ref(p)), t.clone()))
        .collect();
    issues.retain(|issue| {
        enabled.contains(&issue.kind)
            && workspace_filter
                .as_ref()
                .is_none_or(|w| w.is_empty() || issue.file.starts_with(&format!("{w}/")))
            && !ignore_issues.iter().any(|(p, types)| {
                p.matches(&issue.file)
                    && (types.is_empty() || types.iter().any(|t| t == issue.kind.key()))
            })
    });
    for issue in &mut issues {
        issue.warn = config
            .rules
            .get(issue.kind.key())
            .is_some_and(|l| l == "warn")
            || (issue.kind == Kind::Cycles && !config.rules.contains_key("cycles"));
    }
    plan.retain(&issues);
    Ok(Analysis {
        issues,
        fixes: plan,
        files: graph.nodes.len(),
        workspaces: workspaces.len(),
    })
}

fn enabled_kinds(config: &KnipConfig, options: &Options) -> BTreeSet<Kind> {
    let mut include: Vec<String> = config.include.clone();
    include.extend(options.include.iter().cloned());
    let mut exclude: Vec<String> = config.exclude.clone();
    exclude.extend(options.exclude.iter().cloned());
    if options.only_dependencies {
        include.extend(
            [
                "dependencies",
                "devDependencies",
                "optionalPeerDependencies",
                "unlisted",
                "binaries",
                "unresolved",
            ]
            .map(str::to_owned),
        );
    }
    if options.only_exports {
        include.extend(
            [
                "exports",
                "nsExports",
                "types",
                "nsTypes",
                "enumMembers",
                "namespaceMembers",
                "duplicates",
            ]
            .map(str::to_owned),
        );
    }
    if options.only_files {
        include.push("files".to_owned());
    }
    let mut set: BTreeSet<Kind> = if include.is_empty() {
        Kind::ALL.into_iter().filter(|k| k.default_on()).collect()
    } else {
        let mut set: BTreeSet<Kind> = include.iter().filter_map(|k| Kind::from_key(k)).collect();
        if include.iter().any(|k| k == "nsExports" || k == "nsTypes") && !options.only_exports {
            set.extend(Kind::ALL.into_iter().filter(|k| k.default_on()));
        }
        set
    };
    for key in &exclude {
        if let Some(kind) = Kind::from_key(key) {
            _ = set.remove(&kind);
        }
    }
    for (key, level) in &config.rules {
        if level == "off"
            && let Some(kind) = Kind::from_key(key)
        {
            _ = set.remove(&kind);
        }
    }
    if options.production {
        _ = set.remove(&Kind::DevDependencies);
    }
    set
}

fn cycles(graph: &Graph<'_>) -> Vec<Issue> {
    let count = graph.nodes.len();
    let edges: Vec<Vec<usize>> = graph
        .nodes
        .iter()
        .map(|n| {
            let mut out: Vec<usize> = n
                .module
                .imports
                .iter()
                .zip(&n.import_targets)
                .filter(|(i, _)| !i.type_only)
                .filter_map(|(_, t)| match t {
                    Target::File(to) => Some(*to),
                    _ => None,
                })
                .chain(n.reexport_targets.iter().filter_map(|t| match t {
                    Target::File(to) => Some(*to),
                    _ => None,
                }))
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        })
        .collect();
    let mut index = vec![usize::MAX; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut components: Vec<Vec<usize>> = Vec::new();
    for start in 0..count {
        if index.get(start) != Some(&usize::MAX) {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some((v, child)) = work.pop() {
            if child == 0 {
                if let Some(slot) = index.get_mut(v) {
                    *slot = next;
                }
                if let Some(slot) = low.get_mut(v) {
                    *slot = next;
                }
                next += 1;
                stack.push(v);
                if let Some(slot) = on_stack.get_mut(v) {
                    *slot = true;
                }
            }
            let neighbours = edges.get(v).map_or_default(Vec::as_slice);
            if let Some(&w) = neighbours.get(child) {
                work.push((v, child + 1));
                if index.get(w) == Some(&usize::MAX) {
                    work.push((w, 0));
                } else if on_stack.get(w) == Some(&true) {
                    let wi = index.get(w).copied().unwrap_or(0);
                    if let Some(slot) = low.get_mut(v) {
                        *slot = (*slot).min(wi);
                    }
                }
                continue;
            }
            if let Some((parent, _)) = work.last() {
                let lv = low.get(v).copied().unwrap_or(0);
                if let Some(slot) = low.get_mut(*parent) {
                    *slot = (*slot).min(lv);
                }
            }
            if low.get(v) == index.get(v) {
                let mut component = Vec::new();
                while let Some(w) = stack.pop() {
                    if let Some(slot) = on_stack.get_mut(w) {
                        *slot = false;
                    }
                    component.push(w);
                    if w == v {
                        break;
                    }
                }
                if component.len() > 1 {
                    components.push(component);
                }
            }
        }
    }
    components
        .into_iter()
        .filter_map(|mut component| {
            component.sort_by_key(|i| graph.nodes.get(*i).map(|n| n.rel.clone()));
            let first = graph.nodes.get(*component.first()?)?;
            Some(Issue {
                kind: Kind::Cycles,
                file: first.rel.clone(),
                name: first.rel.clone(),
                namespace: None,
                symbol: None,
                at: None,
                group: component
                    .iter()
                    .filter_map(|i| graph.nodes.get(*i))
                    .map(|n| (n.rel.clone(), None))
                    .collect(),
                warn: true,
            })
        })
        .collect()
}

fn resolver(types: bool) -> Resolver {
    let mut conditions: Vec<String> = Vec::new();
    if types {
        conditions.push("types".to_owned());
    }
    conditions.extend(
        [
            "development",
            "import",
            "require",
            "node",
            "module",
            "browser",
            "default",
        ]
        .map(str::to_owned),
    );
    Resolver::new(ResolveOptions {
        extensions: [
            ".ts", ".tsx", ".d.ts", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".json", ".vue",
            ".svelte", ".astro", ".mdx", ".gts", ".gjs", ".node",
        ]
        .map(str::to_owned)
        .to_vec(),
        extension_alias: vec![
            (
                ".js".into(),
                vec![
                    ".ts".into(),
                    ".tsx".into(),
                    ".d.ts".into(),
                    ".js".into(),
                    ".jsx".into(),
                ],
            ),
            (".jsx".into(), vec![".tsx".into(), ".jsx".into()]),
            (".mjs".into(), vec![".mts".into(), ".mjs".into()]),
            (".cjs".into(), vec![".cts".into(), ".cjs".into()]),
        ],
        main_fields: if types {
            vec![
                "types".into(),
                "typings".into(),
                "module".into(),
                "main".into(),
            ]
        } else {
            vec!["module".into(), "main".into()]
        },
        condition_names: conditions,
        tsconfig: Some(TsconfigDiscovery::Auto),
        builtin_modules: true,
        ..ResolveOptions::default()
    })
}

pub(crate) fn root_of(start: &Path) -> Result<PathBuf> {
    let mut dir = Some(start);
    let mut found = None;
    while let Some(current) = dir {
        if current.join("package.json").is_file() {
            found = Some(current.to_path_buf());
        }
        if current.join(".git").exists() {
            break;
        }
        dir = current.parent();
    }
    if let Ok(ws) = crate::workspaces::Workspace::load(start)
        && ws.root.join("package.json").is_file()
    {
        return Ok(ws.root);
    }
    let mut dir = Some(start);
    while let Some(current) = dir {
        if current.join("package.json").is_file() {
            return Ok(current.to_path_buf());
        }
        dir = current.parent();
    }
    found.context("no package.json found")
}

pub(crate) fn plugin_count() -> usize {
    plugins::count()
}
