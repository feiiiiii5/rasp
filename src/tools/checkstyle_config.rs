use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use regex::{Captures, Regex};

const BUILT_IN: [&str; 2] = ["google_checks.xml", "sun_checks.xml"];

const GRADLE_DIRS: [&str; 3] = ["gradle", "buildSrc", "build-logic"];

const MAX_EXPANSIONS: usize = 8;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    pub(crate) config: String,
    pub(crate) suppressions: Option<PathBuf>,
    pub(crate) header: Option<PathBuf>,
}

pub(crate) struct Prepared {
    pub(crate) config: String,
    pub(crate) source: PathBuf,
    pub(crate) properties: Vec<String>,
    _dir: Option<tempfile::TempDir>,
}

impl Prepared {
    pub(crate) fn plain(config: String) -> Self {
        Self {
            source: PathBuf::from(&config),
            config,
            properties: Vec::new(),
            _dir: None,
        }
    }
}

pub(crate) fn declared(root: &Path) -> Option<Declared> {
    maven(root).or_else(|| gradle(root))
}

impl Declared {
    pub(crate) fn prepare(self) -> Result<Prepared> {
        let mut properties = Vec::new();
        if let Some(header) = &self.header {
            properties.push(property("checkstyle.header.file", header));
        }
        let Some(suppressions) = &self.suppressions else {
            return Ok(Prepared {
                source: PathBuf::from(&self.config),
                config: self.config,
                properties,
                _dir: None,
            });
        };
        properties.push(property("checkstyle.suppressions.file", suppressions));
        let filtered = std::fs::read_to_string(&self.config)
            .ok()
            .and_then(|text| with_suppressions(&text, suppressions));
        let Some(text) = filtered else {
            return Ok(Prepared {
                source: PathBuf::from(&self.config),
                config: self.config,
                properties,
                _dir: None,
            });
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("checkstyle.xml");
        std::fs::write(&path, text)?;
        Ok(Prepared {
            config: path.to_string_lossy().into_owned(),
            source: PathBuf::from(&self.config),
            properties,
            _dir: Some(dir),
        })
    }
}

fn property(name: &str, value: &Path) -> String {
    format!("-D{name}={}", value.display())
}

fn with_suppressions(config: &str, suppressions: &Path) -> Option<String> {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant exercised by the tests"
    )]
    static CHECKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"<module\s+name\s*=\s*["'](?:[\w.]+\.)?Checker["']\s*>"#)
            .expect("valid checker pattern")
    });
    if config.contains("${checkstyle.suppressions.file}") {
        return None;
    }
    let at = CHECKER.find(config)?.end();
    let (head, tail) = config.split_at_checked(at)?;
    let path = suppressions.to_string_lossy();
    let path = quick_xml::escape::escape(path.as_ref());
    Some(format!(
        "{head}<module name=\"SuppressionFilter\"><property name=\"file\" value=\"{path}\"/></module>{tail}"
    ))
}

#[derive(Debug, Default, Clone)]
struct Locations {
    config: Option<String>,
    suppressions: Option<String>,
    header: Option<String>,
}

impl Locations {
    fn over(self, base: &Self) -> Self {
        Self {
            config: self.config.or_else(|| base.config.clone()),
            suppressions: self.suppressions.or_else(|| base.suppressions.clone()),
            header: self.header.or_else(|| base.header.clone()),
        }
    }
}

#[derive(Debug, Default)]
struct Pom {
    properties: HashMap<String, String>,
    plugins: Vec<Vec<Locations>>,
}

fn maven(root: &Path) -> Option<Declared> {
    let text = std::fs::read_to_string(root.join("pom.xml")).ok()?;
    let pom = read_pom(&text)?;
    let named = |name: &str| pom.properties.get(name).cloned();
    let defaults = Locations {
        config: named("checkstyle.config.location"),
        suppressions: named("checkstyle.suppressions.location"),
        header: named("checkstyle.header.file"),
    };
    pom.plugins.iter().find_map(|configurations| {
        let base = configurations
            .first()
            .cloned()
            .unwrap_or_default()
            .over(&defaults);
        std::iter::once(base.clone())
            .chain(
                configurations
                    .iter()
                    .skip(1)
                    .map(|own| own.clone().over(&base)),
            )
            .find_map(|locations| {
                let expand = |value: String| expand(&value, root, &pom.properties);
                let file = |value: Option<String>| existing(root, &expand(value?));
                Some(Declared {
                    config: checks(root, &expand(locations.config?))?,
                    suppressions: file(locations.suppressions),
                    header: file(locations.header),
                })
            })
    })
}

fn read_pom(text: &str) -> Option<Pom> {
    let mut reader = Reader::from_str(text);
    let mut pom = Pom::default();
    let mut open: Vec<String> = Vec::new();
    let mut plugin: Option<(bool, Vec<Locations>)> = None;
    loop {
        match reader.read_event().ok()? {
            Event::Eof => return Some(pom),
            Event::Start(start) => {
                let name = start.local_name().as_ref().to_owned();
                if name == "plugin" {
                    plugin = Some((false, vec![Locations::default()]));
                } else if name == "configuration"
                    && open.last().is_some_and(|parent| parent == "execution")
                    && let Some((_, configurations)) = &mut plugin
                {
                    configurations.push(Locations::default());
                }
                open.push(name);
            }
            Event::End(end) => {
                drop(open.pop());
                if end.local_name().as_ref() == "plugin"
                    && let Some((true, configurations)) = plugin.take()
                {
                    pom.plugins.push(configurations);
                }
            }
            Event::Text(value) => {
                record(&mut pom, &mut plugin, &open, value.trim());
            }
            _ => {}
        }
    }
}

fn record(
    pom: &mut Pom,
    plugin: &mut Option<(bool, Vec<Locations>)>,
    open: &[String],
    value: &str,
) {
    if value.is_empty() {
        return;
    }
    let path: Vec<&str> = open.iter().map(String::as_str).collect();
    if let ["project", "properties", name] = path.as_slice() {
        drop(pom.properties.insert((*name).to_owned(), value.to_owned()));
        return;
    }
    let Some((checkstyle, configurations)) = plugin else {
        return;
    };
    match path.as_slice() {
        [.., "plugin", "artifactId"] => *checkstyle = value == "maven-checkstyle-plugin",
        [.., parent, "configuration", name] => {
            let locations = if *parent == "execution" {
                configurations.last_mut()
            } else {
                configurations.first_mut()
            };
            let Some(locations) = locations else {
                return;
            };
            let slot = match *name {
                "configLocation" => &mut locations.config,
                "suppressionsLocation" => &mut locations.suppressions,
                "headerLocation" => &mut locations.header,
                _ => return,
            };
            *slot = Some(value.to_owned());
        }
        _ => {}
    }
}

fn expand(value: &str, root: &Path, properties: &HashMap<String, String>) -> String {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant exercised by the tests"
    )]
    static PLACEHOLDER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$\{([^}]+)\}").expect("valid placeholder pattern"));
    let mut value = value.to_owned();
    for _ in 0..MAX_EXPANSIONS {
        let next = PLACEHOLDER
            .replace_all(&value, |caps: &Captures<'_>| {
                let name = caps.get(1).map_or("", |name| name.as_str());
                match name {
                    "basedir"
                    | "project.basedir"
                    | "maven.multiModuleProjectDirectory"
                    | "session.executionRootDirectory" => root.to_string_lossy().into_owned(),
                    _ => properties
                        .get(name)
                        .cloned()
                        .unwrap_or_else(|| caps.get(0).map_or("", |all| all.as_str()).to_owned()),
                }
            })
            .into_owned();
        if next == value {
            break;
        }
        value = next;
    }
    value
}

fn existing(root: &Path, value: &str) -> Option<PathBuf> {
    let value = value.strip_prefix("file:").unwrap_or(value);
    [
        root.join(value.trim_start_matches('/')),
        from_root(root, value),
    ]
    .into_iter()
    .find(|path| path.is_absolute() && path.is_file())
}

fn from_root(root: &Path, value: &str) -> PathBuf {
    value
        .strip_prefix(root.to_string_lossy().as_ref())
        .filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
        .map_or_else(
            || root.join(value),
            |rest| {
                let mut path = root.to_path_buf();
                path.extend(
                    rest.split(std::path::is_separator)
                        .filter(|part| !part.is_empty()),
                );
                path
            },
        )
}

fn checks(root: &Path, value: &str) -> Option<String> {
    existing(root, value).map_or_else(
        || BUILT_IN.contains(&value).then(|| format!("/{value}")),
        |path| Some(path.to_string_lossy().into_owned()),
    )
}

fn gradle(root: &Path) -> Option<Declared> {
    gradle_files(root).iter().find_map(|path| {
        let text = std::fs::read_to_string(path).ok()?;
        text.contains("checkstyle")
            .then(|| named_in_gradle(root, &text))
            .flatten()
    })
}

fn gradle_files(root: &Path) -> Vec<PathBuf> {
    let is_script = |path: &Path| {
        let name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy());
        name.ends_with(".gradle") || name.ends_with(".gradle.kts")
    };
    let mut top: Vec<PathBuf> = std::fs::read_dir(root).map_or_default(|entries| {
        entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| is_script(path))
            .collect()
    });
    top.sort_unstable();
    let starts: Vec<PathBuf> = GRADLE_DIRS
        .iter()
        .map(|dir| root.join(dir))
        .filter(|dir| dir.is_dir())
        .collect();
    let mut nested: Vec<PathBuf> = crate::engine::walk(&starts, false)
        .into_iter()
        .filter(|entry| !entry.is_dir && is_script(&entry.path))
        .map(|entry| entry.path)
        .collect();
    nested.sort_unstable();
    top.extend(nested);
    top
}

fn named_in_gradle(root: &Path, text: &str) -> Option<Declared> {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant exercised by the tests"
    )]
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\b(configFile|configDirectory|fromFile)\b[^\n"']*["']([^"'\n]+)["']"#)
            .expect("valid gradle pattern")
    });
    #[expect(
        clippy::expect_used,
        reason = "the pattern is a constant exercised by the tests"
    )]
    static ROOT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\$\{?(?:(?:project|rootProject)\.)?(?:rootDir|projectDir)\b\}?")
            .expect("valid gradle root pattern")
    });
    NAMED.captures_iter(text).find_map(|caps| {
        let value = caps.get(2)?.as_str();
        let here = root.to_string_lossy();
        let value = ROOT.replace_all(value, regex::NoExpand(&here));
        let mut path = from_root(root, &value);
        if caps.get(1)?.as_str() == "configDirectory" {
            path.push("checkstyle.xml");
        }
        let is_config = std::fs::read_to_string(&path)
            .is_ok_and(|text| text.contains("<module") && text.contains("Checker"));
        is_config.then(|| Declared {
            config: path.to_string_lossy().into_owned(),
            ..Declared::default()
        })
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::from_root;

    #[test]
    fn a_path_written_after_the_root_is_joined_part_by_part() {
        let root = Path::new(if cfg!(windows) {
            r"\\?\C:\repo"
        } else {
            "/repo"
        });
        let want = root.join("etc").join("style").join("rules.xml");
        let text = root.display();
        for value in [
            format!("{text}/etc/style/rules.xml"),
            format!("{text}//etc/style/rules.xml"),
            "etc/style/rules.xml".to_owned(),
        ] {
            assert_eq!(
                from_root(root, &value).as_os_str(),
                want.as_os_str(),
                "{value}"
            );
        }
        assert_eq!(from_root(root, &text.to_string()), root);
        let beside = format!("{text}-other/rules.xml");
        assert_eq!(from_root(root, &beside), Path::new(&beside));
    }
}
