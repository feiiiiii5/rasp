use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use serde_json::Value;

const SOURCE: &str = "data/languages.json";
const DROP_UNWIND_TABLES: &str = "SECTIONS
{
  /DISCARD/ : {
    *(EXCLUDE_FILE(*crtbegin*.o *crtend*.o) .eh_frame .gcc_except_table .gcc_except_table.*)
  }
}
INSERT BEFORE .text;
";

fn strings(def: &Value, key: &str) -> Vec<String> {
    def.get(key)
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn pairs(def: &Value, key: &str) -> Vec<(String, String)> {
    def.get(key)
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(Value::as_array)
                .filter_map(|pair| match pair.as_slice() {
                    [Value::String(open), Value::String(close)] => {
                        Some((open.clone(), close.clone()))
                    }
                    _ => None,
                })
                .collect()
        })
}

fn longest_first(mut items: Vec<(String, String)>) -> Vec<(String, String)> {
    items.sort_by(|a, b| {
        let a_len = a.0.len().max(a.1.len());
        let b_len = b.0.len().max(b.1.len());
        b_len.cmp(&a_len)
    });
    items
}

fn flag(def: &Value, key: &str) -> bool {
    def.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn list(items: &[String]) -> String {
    let mut out = String::from("&[");
    for item in items {
        for part in ["\"", item.as_str(), "\","] {
            out.push_str(part);
        }
    }
    out.push(']');
    out
}

fn pair_list(items: &[(String, String)]) -> String {
    let mut out = String::from("&[");
    for (open, close) in items {
        for part in ["(\"", open.as_str(), "\",\"", close.as_str(), "\"),"] {
            out.push_str(part);
        }
    }
    out.push(']');
    out
}

fn entry(key: &str, def: &Value) -> String {
    let name = def.get("name").and_then(Value::as_str).unwrap_or(key);
    let multi = pairs(def, "multi_line_comments");
    let nested = pairs(def, "nested_comments");
    let quotes = longest_first(pairs(def, "quotes"));
    let verbatim = longest_first(pairs(def, "verbatim_quotes"));
    let doc = pairs(def, "doc_quotes");
    let any_multi: Vec<(String, String)> = multi.iter().chain(&nested).cloned().collect();
    let important: Vec<String> = quotes
        .iter()
        .chain(&doc)
        .chain(&multi)
        .chain(&nested)
        .map(|(open, _)| open.clone())
        .chain(strings(def, "important_syntax"))
        .collect();
    format!(
        "Definition{{key:\"{key}\",name:\"{name}\",line_comments:{},multi_line_comments:{},nested_comments:{},any_multi_line_comments:{},quotes:{},verbatim_quotes:{},doc_quotes:{},important_syntax:{},nested:{},literate:{},extensions:{},filenames:{},path_suffixes:{},mime:{},shebangs:{},env:{}}},\n",
        list(&strings(def, "line_comment")),
        pair_list(&multi),
        pair_list(&nested),
        pair_list(&any_multi),
        pair_list(&quotes),
        pair_list(&verbatim),
        pair_list(&doc),
        list(&important),
        flag(def, "nested"),
        flag(def, "literate"),
        list(&strings(def, "extensions")),
        list(&strings(def, "filenames")),
        list(&strings(def, "path_suffixes")),
        list(&strings(def, "mime")),
        list(&strings(def, "shebangs")),
        list(&strings(def, "env")),
    )
}

fn drop_unwind_tables(out: &Path) -> Result<(), Box<dyn Error>> {
    let is = |key: &str, value: &str| std::env::var(key).is_ok_and(|found| found == value);
    if is("CARGO_CFG_TARGET_ENV", "musl") && is("PROFILE", "release") {
        let script = out.join("drop-unwind-tables.ld");
        std::fs::write(&script, DROP_UNWIND_TABLES)?;
        println!("cargo:rustc-link-arg-bins=-Wl,-T,{}", script.display());
        println!("cargo:rustc-link-arg-bins=-Wl,--no-eh-frame-hdr");
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={SOURCE}");
    let text = std::fs::read_to_string(SOURCE)?;
    let json: Value = serde_json::from_str(&text)?;
    let languages: BTreeMap<String, Value> = json
        .get("languages")
        .and_then(Value::as_object)
        .ok_or("languages.json has no languages table")?
        .iter()
        .map(|(key, def)| (key.clone(), def.clone()))
        .collect();
    let mut out = String::from("&[\n");
    for (key, def) in &languages {
        out.push_str(&entry(key, def));
    }
    out.push(']');
    let target = PathBuf::from(std::env::var("OUT_DIR")?);
    std::fs::write(target.join("languages.rs"), out)?;
    drop_unwind_tables(&target)
}
