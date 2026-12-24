use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use super::write::{indent_of, insert_path, json_string};

pub(crate) const ROOT_FILE: &str = "_root";
pub(crate) const ORDER_FILE: &str = ".rasp-split.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum By {
    Prefix,
    Route,
}

pub(crate) fn flatten(
    value: &Value,
    prefix: &str,
    separator: &str,
    out: &mut Vec<(String, Value)>,
) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, item) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}{separator}{key}")
                };
                flatten(item, &path, separator, out);
            }
        }
        other => out.push((prefix.to_owned(), other.clone())),
    }
}

pub(crate) fn read_json(path: &Path) -> Result<(Value, String)> {
    let text = crate::engine::read_text(path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", path.display()))?;
    if !value.is_object() {
        bail!("{} must hold a JSON object", path.display());
    }
    Ok((value, indent_of(&text)))
}

pub(crate) fn prefix_group(key: &str, separator: &str, depth: usize) -> Option<String> {
    let parts: Vec<&str> = key.split(separator).collect();
    if parts.len() <= depth {
        return None;
    }
    Some(parts.get(..depth)?.join("/"))
}

pub(crate) fn route_of(rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split('/').collect();
    let start = parts
        .iter()
        .position(|p| matches!(*p, "app" | "pages" | "routes"))?;
    let (_, dirs) = parts.get(start + 1..)?.split_last()?;
    let route: Vec<&str> = dirs
        .iter()
        .copied()
        .filter(|d| {
            (!d.starts_with('(') || !d.ends_with(')')) && !d.starts_with('_') && !d.starts_with('@')
        })
        .map(|d| {
            d.trim_start_matches('[')
                .trim_end_matches(']')
                .trim_start_matches("...")
        })
        .collect();
    Some(if route.is_empty() {
        "index".to_owned()
    } else {
        route.join("/")
    })
}

#[derive(Debug)]
pub(crate) struct SplitPlan {
    pub(crate) outputs: BTreeMap<PathBuf, Value>,
    pub(crate) counts: BTreeMap<String, usize>,
    pub(crate) order: Vec<String>,
    pub(crate) dir: PathBuf,
}

pub(crate) fn plan(
    value: &Value,
    separator: &str,
    groups: &dyn Fn(&str) -> Option<String>,
    keep_prefix: bool,
    out_dir: &Path,
) -> SplitPlan {
    let mut flat = Vec::new();
    flatten(value, "", separator, &mut flat);
    let mut buckets: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let order: Vec<String> = flat.iter().map(|(key, _)| key.clone()).collect();
    for (key, item) in flat {
        let group = groups(&key);
        let name = group.clone().unwrap_or_else(|| ROOT_FILE.to_owned());
        let stored = match (&group, keep_prefix) {
            (Some(g), false) => {
                let prefix = format!("{}{separator}", g.replace('/', separator));
                key.strip_prefix(&prefix).unwrap_or(&key).to_owned()
            }
            _ => key,
        };
        insert_path(
            buckets.entry(name.clone()).or_default(),
            &stored,
            separator,
            item,
            false,
        );
        *counts.entry(name).or_default() += 1;
    }
    let outputs = buckets
        .into_iter()
        .map(|(name, map)| (out_dir.join(format!("{name}.json")), Value::Object(map)))
        .collect();
    SplitPlan {
        outputs,
        counts,
        order,
        dir: out_dir.to_path_buf(),
    }
}

pub(crate) fn merge(dir: &Path, separator: &str, prefixed: bool) -> Result<(Value, String)> {
    let mut files: Vec<PathBuf> = ignore::WalkBuilder::new(dir)
        .hidden(false)
        .build()
        .flatten()
        .map(ignore::DirEntry::into_path)
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e == "json")
                && p.file_name().is_none_or(|n| n != ORDER_FILE)
        })
        .collect();
    files.sort();
    let order: Vec<String> = std::fs::read_to_string(dir.join(ORDER_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| v.get("order").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let rank: std::collections::HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(at, key)| (key.as_str(), at))
        .collect();
    let mut merged: Vec<(String, Value)> = Vec::new();
    if files.is_empty() {
        bail!("no JSON files under {}", dir.display());
    }
    let mut root = Map::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut indent = None;
    for path in files {
        let rel = super::discover::normalize(path.strip_prefix(dir).unwrap_or(&path));
        let namespace = rel.trim_end_matches(".json").to_owned();
        let (value, file_indent) = read_json(&path)?;
        let _: &String = indent.get_or_insert(file_indent);
        let mut flat = Vec::new();
        flatten(&value, "", separator, &mut flat);
        for (key, item) in flat {
            let full = if prefixed
                && namespace != ROOT_FILE
                && !namespace.ends_with(&format!("/{ROOT_FILE}"))
            {
                format!("{}{separator}{key}", namespace.replace('/', separator))
            } else {
                key
            };
            if !seen.insert(full.clone()) {
                bail!(
                    "`{full}` is defined in more than one file under {}",
                    dir.display()
                );
            }
            merged.push((full, item));
        }
    }
    merged.sort_by_key(|(key, _)| rank.get(key.as_str()).copied().unwrap_or(usize::MAX));
    for (key, item) in merged {
        insert_path(&mut root, &key, separator, item, false);
    }
    Ok((
        Value::Object(root),
        indent.unwrap_or_else(|| "  ".to_owned()),
    ))
}

pub(crate) fn write_plan(plan: &SplitPlan, indent: &str) -> Result<()> {
    for (path, value) in &plan.outputs {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::write::replace(path, json_string(value, indent)?)
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    std::fs::create_dir_all(&plan.dir)?;
    let order = serde_json::json!({ "order": plan.order });
    crate::write::replace(&plan.dir.join(ORDER_FILE), json_string(&order, indent)?)
        .with_context(|| format!("cannot write {}", plan.dir.join(ORDER_FILE).display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::{plan, prefix_group, route_of};

    #[test]
    fn prefix_split_and_routes() {
        let value = json!({ "home": { "title": "T", "hero": { "cta": "Go" } }, "auth": { "login": "L" }, "ok": "OK" });
        let p = plan(
            &value,
            ".",
            &|k| prefix_group(k, ".", 1),
            false,
            Path::new("out"),
        );
        assert_eq!(
            p.outputs[Path::new("out/home.json")],
            json!({ "title": "T", "hero": { "cta": "Go" } }),
            "{p:?}"
        );
        assert_eq!(
            p.outputs[Path::new("out/_root.json")],
            json!({ "ok": "OK" }),
            "{p:?}"
        );
        assert_eq!(
            route_of("src/app/(marketing)/pricing/[plan]/page.tsx"),
            Some("pricing/plan".into()),
            "route"
        );
        assert_eq!(route_of("app/page.tsx"), Some("index".into()), "index");
        assert_eq!(route_of("src/components/Nav.tsx"), None, "component");
    }
}
