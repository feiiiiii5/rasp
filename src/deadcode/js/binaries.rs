use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::Value as Json;

const BINARIES: &[(&str, &[&str])] = &[
    ("@11ty/eleventy", &["eleventy"]),
    ("@angular/cli", &["ng"]),
    ("@antfu/ni", &["ni", "nr", "nlx", "na", "nun", "nci"]),
    ("@arethetypeswrong/cli", &["attw"]),
    ("@builder.io/qwik", &["qwik"]),
    ("@capacitor/cli", &["cap", "capacitor"]),
    ("@changesets/cli", &["changeset"]),
    ("@cucumber/cucumber", &["cucumber-js"]),
    ("@docusaurus/core", &["docusaurus"]),
    ("@electron-forge/cli", &["electron-forge"]),
    (
        "@graphql-codegen/cli",
        &["graphql-codegen", "graphql-code-generator"],
    ),
    ("@ladle/react", &["ladle"]),
    ("@lhci/cli", &["lhci"]),
    ("@nestjs/cli", &["nest"]),
    ("@nuxt/cli", &["nuxi", "nuxt"]),
    ("@playwright/test", &["playwright"]),
    ("@react-router/dev", &["react-router"]),
    ("@redocly/cli", &["redocly", "openapi"]),
    ("@remix-run/dev", &["remix"]),
    ("@remix-run/serve", &["remix-serve"]),
    ("@react-router/serve", &["react-router-serve"]),
    ("@rsbuild/core", &["rsbuild"]),
    ("@rslib/core", &["rslib"]),
    ("@sentry/cli", &["sentry-cli"]),
    ("@stencil/core", &["stencil"]),
    ("@storybook/cli", &["sb", "storybook"]),
    ("@stryker-mutator/core", &["stryker"]),
    ("@sveltejs/kit", &["svelte-kit"]),
    ("@sveltejs/package", &["svelte-package"]),
    ("@tanstack/router-cli", &["tsr"]),
    ("@typescript/native-preview", &["tsgo"]),
    ("@vscode/vsce", &["vsce"]),
    ("@vue/cli-service", &["vue-cli-service"]),
    ("@web/dev-server", &["wds", "web-dev-server"]),
    ("@web/test-runner", &["wtr", "web-test-runner"]),
    ("concurrently", &["conc"]),
    ("cross-env", &["cross-env-shell"]),
    ("ember-cli", &["ember"]),
    ("npm-run-all", &["run-p", "run-s"]),
    ("npm-run-all2", &["npm-run-all", "run-p", "run-s"]),
    ("nuxt", &["nuxi"]),
    ("typescript", &["tsc", "tsserver"]),
];

const PEERS: &[(&str, &[&str])] = &[
    ("@angular/core", &["rxjs", "zone.js"]),
    ("@astrojs/react", &["react", "react-dom"]),
    ("@astrojs/svelte", &["svelte"]),
    ("@astrojs/vue", &["vue"]),
    ("@docusaurus/core", &["react", "react-dom"]),
    ("@remix-run/react", &["react", "react-dom"]),
    ("expo", &["react", "react-native"]),
    ("gatsby", &["react", "react-dom"]),
    ("next", &["react", "react-dom"]),
    ("nuxt", &["vue", "vue-router"]),
    ("@sveltejs/kit", &["svelte", "vite"]),
    ("react-dom", &["react"]),
    ("react-native", &["react"]),
    ("react-router-dom", &["react", "react-dom"]),
    ("vitepress", &["vue"]),
];

const CONFIGS: &[(&str, &str)] = &[
    ("@angular/cli", "angular."),
    ("@angular/core", "angular."),
    ("@docusaurus/core", "docusaurus.config."),
    ("@react-router/dev", "react-router.config."),
    ("@remix-run/dev", "remix.config."),
    ("@sveltejs/kit", "svelte.config."),
    ("astro", "astro.config."),
    ("ember-cli", "ember-cli-build."),
    ("ember-source", "ember-cli-build."),
    ("expo", "app.config."),
    ("expo", "app.json"),
    ("gatsby", "gatsby-config."),
    ("next", "next.config."),
    ("nuxt", "nuxt.config."),
    ("react-native", "metro.config."),
    ("react-native", "react-native.config."),
    ("vite", "vite.config."),
];

const FILE_KINDS: &[(&str, &[&str])] = &[
    ("astro", &["astro"]),
    ("react", &["jsx", "tsx"]),
    ("svelte", &["svelte"]),
    ("vue", &["vue"]),
];

#[derive(Debug, Clone, Default)]
pub(crate) struct Package {
    pub(crate) binaries: BTreeSet<String>,
    pub(crate) peers: BTreeSet<String>,
    pub(crate) unnamed: bool,
}

pub(crate) type Lock = HashMap<String, Package>;

pub(crate) fn load(root: &Path) -> Lock {
    let read = |name: &str| {
        let text = crate::engine::read_text(root.join(name)).ok()?;
        Some(if text.contains('\r') {
            text.replace("\r\n", "\n")
        } else {
            text
        })
    };
    if let Some(text) = read("package-lock.json").or_else(|| read("npm-shrinkwrap.json")) {
        return npm(&text);
    }
    if let Some(text) = read("pnpm-lock.yaml") {
        let start = text.find("\npackages:\n").map_or(text.len(), |at| at + 11);
        let packages = text.get(start..).unwrap_or("");
        let end = packages.find("\nsnapshots:\n").unwrap_or(packages.len());
        return outline(packages.get(..end).unwrap_or(""), 2);
    }
    if let Some(text) = read("bun.lock") {
        return bun(&text);
    }
    read("yarn.lock")
        .filter(|text| text.contains("\n__metadata:"))
        .map_or_default(|text| outline(&text, 0))
}

pub(crate) fn describe(lock: &Lock, name: &str, listed_names: &BTreeSet<String>) -> Package {
    if name.starts_with("@types/") {
        return Package::default();
    }
    let peers = listed(PEERS, name);
    if let Some(found) = lock.get(name)
        && !found.unnamed
    {
        let mut package = found.clone();
        package.peers.extend(peers);
        return package;
    }
    let mut package = lock.get(name).cloned().unwrap_or_default();
    package.peers.extend(peers);
    package.unnamed = true;
    package.binaries = listed(BINARIES, name);
    let last = last_segment(name);
    if last == name || !listed_names.contains(&last) {
        _ = package.binaries.insert(last.clone());
    }
    if let Some(short) = last.strip_suffix("-cli") {
        _ = package.binaries.insert(short.to_owned());
    }
    if last == "cli"
        && let Some((scope, _)) = name.split_once('/')
    {
        _ = package
            .binaries
            .insert(scope.trim_start_matches('@').to_owned());
    }
    package
}

pub(crate) fn used_by_files(
    dir: &Path,
    files: &[(std::path::PathBuf, String)],
) -> BTreeSet<&'static str> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        out.extend(
            CONFIGS
                .iter()
                .filter(|(_, config)| name.starts_with(config))
                .map(|(package, _)| *package),
        );
    }
    for (package, kinds) in FILE_KINDS {
        let kind = |rel: &str| {
            Path::new(rel)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| kinds.contains(&e))
        };
        if files.iter().any(|(_, rel)| kind(rel)) {
            _ = out.insert(*package);
        }
    }
    out
}

fn listed(table: &[(&str, &[&str])], name: &str) -> BTreeSet<String> {
    table
        .iter()
        .filter(|(package, _)| *package == name)
        .flat_map(|(_, values)| values.iter().map(|value| (*value).to_owned()))
        .collect()
}

pub(crate) fn last_segment(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).to_owned()
}

pub(crate) fn binary_names(package: &str, bin: Option<&Json>) -> BTreeSet<String> {
    match bin {
        Some(Json::String(_)) => BTreeSet::from([last_segment(package)]),
        Some(Json::Object(map)) => map.keys().map(|key| last_segment(key)).collect(),
        _ => BTreeSet::new(),
    }
}

fn add(lock: &mut Lock, name: &str, package: Package) {
    let known = lock.entry(name.to_owned()).or_default();
    known.binaries.extend(package.binaries);
    known.peers.extend(package.peers);
    known.unnamed |= package.unnamed;
}

pub(crate) fn from_json(name: &str, value: &Json) -> Package {
    Package {
        binaries: binary_names(name, value.get("bin")),
        peers: super::names(value.get("peerDependencies"))
            .into_iter()
            .collect(),
        unnamed: value.get("link").is_some(),
    }
}

fn npm(text: &str) -> Lock {
    let mut lock = Lock::new();
    let value: Json = serde_json::from_str(text).unwrap_or_default();
    for (path, value) in value
        .get("packages")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
    {
        if let Some((_, name)) = path.rsplit_once("node_modules/") {
            add(&mut lock, name, from_json(name, value));
        }
    }
    lock
}

fn bun(text: &str) -> Lock {
    let mut lock = Lock::new();
    let value: Json = json5::from_str(text).unwrap_or_default();
    for entry in value
        .get("packages")
        .and_then(Json::as_object)
        .into_iter()
        .flat_map(|packages| packages.values())
        .filter_map(Json::as_array)
    {
        let Some(name) = entry.first().and_then(Json::as_str).and_then(package_of) else {
            continue;
        };
        if let Some(details) = entry.iter().find(|value| value.is_object()) {
            add(&mut lock, &name, from_json(&name, details));
        }
    }
    lock
}

fn package_of(key: &str) -> Option<String> {
    let key = key.trim().trim_matches(['"', '\'']).trim_start_matches('/');
    let parts = if key.starts_with('@') { 2 } else { 1 };
    let name = key.split('/').take(parts).collect::<Vec<_>>().join("/");
    let version = name.char_indices().skip(1).find(|(_, c)| *c == '@');
    let name = version.map_or(name.as_str(), |(at, _)| name.get(..at).unwrap_or(&name));
    (!name.is_empty()).then(|| name.to_owned())
}

fn outline(text: &str, depth: usize) -> Lock {
    let mut lock = Lock::new();
    let mut owners: Vec<String> = Vec::new();
    let mut field = "";
    for line in text.lines() {
        let body = line.trim_start();
        let indent = line.len() - body.len();
        let Some((key, _)) = body.trim_end().rsplit_once(':') else {
            continue;
        };
        if indent == depth {
            owners = key.split(',').filter_map(package_of).collect();
            for owner in &owners {
                add(&mut lock, owner, Package::default());
            }
            continue;
        }
        let key = body
            .split(':')
            .next()
            .unwrap_or("")
            .trim_matches(['"', '\'']);
        let mut package = Package::default();
        if indent == depth + 2 {
            field = key;
            package.unnamed = key == "hasBin";
        } else if indent == depth + 4 && field == "bin" {
            _ = package.binaries.insert(last_segment(key));
        } else if indent == depth + 4 && field == "peerDependencies" {
            _ = package.peers.insert(key.to_owned());
        } else {
            continue;
        }
        for owner in &owners {
            add(&mut lock, owner, package.clone());
        }
    }
    lock
}
