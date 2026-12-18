use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug)]
pub(crate) struct Definition {
    pub(crate) key: &'static str,
    pub(crate) name: &'static str,
    pub(crate) line_comments: &'static [&'static str],
    pub(crate) multi_line_comments: &'static [(&'static str, &'static str)],
    pub(crate) nested_comments: &'static [(&'static str, &'static str)],
    pub(crate) any_multi_line_comments: &'static [(&'static str, &'static str)],
    pub(crate) quotes: &'static [(&'static str, &'static str)],
    pub(crate) verbatim_quotes: &'static [(&'static str, &'static str)],
    pub(crate) doc_quotes: &'static [(&'static str, &'static str)],
    pub(crate) important_syntax: &'static [&'static str],
    pub(crate) nested: bool,
    pub(crate) literate: bool,
    pub(crate) extensions: &'static [&'static str],
    pub(crate) filenames: &'static [&'static str],
    pub(crate) path_suffixes: &'static [&'static str],
    pub(crate) mime: &'static [&'static str],
    pub(crate) shebangs: &'static [&'static str],
    pub(crate) env: &'static [&'static str],
}

pub(crate) static LANGUAGES: &[Definition] = include!(concat!(env!("OUT_DIR"), "/languages.rs"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Lang(u16);

struct Index {
    keys: HashMap<&'static str, Lang>,
    names: HashMap<&'static str, Lang>,
    lower_names: HashMap<String, Lang>,
    extensions: HashMap<&'static str, Lang>,
    filenames: HashMap<&'static str, Lang>,
    mimes: HashMap<&'static str, Lang>,
    shebangs: HashMap<&'static str, Lang>,
    suffixes: Vec<(&'static str, Lang)>,
    envs: Vec<(Lang, &'static [&'static str])>,
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index = Index {
            keys: HashMap::new(),
            names: HashMap::new(),
            lower_names: HashMap::new(),
            extensions: HashMap::new(),
            filenames: HashMap::new(),
            mimes: HashMap::new(),
            shebangs: HashMap::new(),
            suffixes: Vec::new(),
            envs: Vec::new(),
        };
        for lang in Lang::all() {
            let def = lang.def();
            _ = index.keys.entry(def.key).or_insert(lang);
            _ = index.names.entry(def.name).or_insert(lang);
            _ = index.names.entry(def.key).or_insert(lang);
            _ = index
                .lower_names
                .entry(def.name.to_lowercase())
                .or_insert(lang);
            for ext in def.extensions {
                _ = index.extensions.entry(ext).or_insert(lang);
            }
            for name in def.filenames {
                _ = index.filenames.entry(name).or_insert(lang);
            }
            for mime in def.mime {
                _ = index.mimes.entry(mime).or_insert(lang);
            }
            for shebang in def.shebangs {
                _ = index.shebangs.entry(shebang).or_insert(lang);
            }
            for suffix in def.path_suffixes {
                index.suffixes.push((suffix, lang));
            }
            if !def.env.is_empty() {
                index.envs.push((lang, def.env));
            }
        }
        index
    })
}

impl Lang {
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        (0..LANGUAGES.len()).filter_map(|i| u16::try_from(i).ok().map(Self))
    }

    pub(crate) fn def(self) -> &'static Definition {
        LANGUAGES
            .get(usize::from(self.0))
            .unwrap_or(&FALLBACK_DEFINITION)
    }

    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }

    pub(crate) fn name(self) -> &'static str {
        self.def().name
    }

    pub(crate) fn key(key: &str) -> Option<Self> {
        index().keys.get(key).copied()
    }

    pub(crate) fn named(key: &str) -> Self {
        Self::key(key).unwrap_or(Self(0))
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        index().names.get(name).copied()
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        index().lower_names.get(&text.to_lowercase()).copied()
    }

    pub(crate) fn from_extension(ext: &str) -> Option<Self> {
        index().extensions.get(ext).copied()
    }

    pub(crate) fn from_mime(mime: &str) -> Option<Self> {
        index().mimes.get(mime).copied()
    }

    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let index = index();
        if let Some(file_name) = path.file_name() {
            let file_name = file_name.to_string_lossy().to_lowercase();
            if let Some(lang) = index.filenames.get(file_name.as_str()) {
                return Some(*lang);
            }
            if let Some((_, lang)) = index
                .suffixes
                .iter()
                .find(|(suffix, _)| file_name.ends_with(suffix))
            {
                return Some(*lang);
            }
        }
        path.extension().map_or_else(
            || Self::from_shebang(path),
            |ext| Self::from_extension(&ext.to_string_lossy().to_lowercase()),
        )
    }

    pub(crate) fn from_shebang(path: &Path) -> Option<Self> {
        let mut buf = [0_u8; 128];
        let len = std::fs::File::open(path).ok()?.read(&mut buf).ok()?;
        let head = buf.get(..len)?;
        let first = head.split(|b| *b == b'\n').next()?;
        let first = std::str::from_utf8(first).ok()?;
        let mut words = first.split_whitespace();
        let word = words.next()?;
        if let Some(lang) = index().shebangs.get(word) {
            return Some(*lang);
        }
        if word != "#!/usr/bin/env" {
            return None;
        }
        let program = words.next()?;
        index()
            .envs
            .iter()
            .find(|(_, envs)| envs.iter().any(|env| program.starts_with(env)))
            .map(|(lang, _)| *lang)
    }
}

static FALLBACK_DEFINITION: Definition = Definition {
    key: "",
    name: "",
    line_comments: &[],
    multi_line_comments: &[],
    nested_comments: &[],
    any_multi_line_comments: &[],
    quotes: &[],
    verbatim_quotes: &[],
    doc_quotes: &[],
    important_syntax: &[],
    nested: false,
    literate: false,
    extensions: &[],
    filenames: &[],
    path_suffixes: &[],
    mime: &[],
    shebangs: &[],
    env: &[],
};

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Serialize for Lang {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_name(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown language `{text}`")))
    }
}

impl JsonSchema for Lang {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Language".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let names: std::collections::BTreeSet<&str> = LANGUAGES
            .iter()
            .flat_map(|def| [def.name, def.key])
            .collect();
        json_schema!({ "type": "string", "enum": names })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{LANGUAGES, Lang};

    #[test]
    fn table_is_sorted_by_key() {
        assert!(
            LANGUAGES.windows(2).all(|w| w[0].key < w[1].key),
            "keys sorted"
        );
        assert!(LANGUAGES.len() > 300, "every tokei language");
    }

    #[test]
    fn detects_by_name_suffix_and_extension() {
        let lang = |p: &str| Lang::from_path(Path::new(p)).map(Lang::name);
        assert_eq!(lang("src/main.rs"), Some("Rust"), "extension");
        assert_eq!(lang("Dockerfile"), Some("Dockerfile"), "filename");
        assert_eq!(lang("x.TSX"), Some("TSX"), "case");
        assert_eq!(lang("x.unknownext"), None, "unknown");
        assert_eq!(
            Lang::parse("c++").map(Lang::name),
            Some("C++"),
            "lower name"
        );
        assert_eq!(Lang::from_name("Cpp").map(Lang::name), Some("C++"), "key");
    }
}
