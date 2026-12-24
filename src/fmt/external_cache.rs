use std::path::{Path, PathBuf};

use super::stable::Settled;
use crate::cache::{Lookup, Pending, ResultCache};
use crate::config::FmtConfig;
use crate::tools::tool_key::Key;
use crate::tools::{self, Formatter, project_formatter};

pub(super) struct Caches {
    open: Vec<(Formatter, ResultCache)>,
}

pub(super) enum Cached {
    Known(Settled),
    Miss(Option<Pending>),
}

impl Caches {
    pub(super) const fn none() -> Self {
        Self { open: Vec::new() }
    }

    pub(super) fn open(root: &Path, files: Vec<(Formatter, PathBuf)>, config: &FmtConfig) -> Self {
        if crate::cache::disabled() {
            return Self::none();
        }
        let mut groups: Vec<(Formatter, Vec<PathBuf>)> = Vec::new();
        for (formatter, path) in files {
            match groups.iter_mut().find(|(known, _)| *known == formatter) {
                Some((_, paths)) => paths.push(path),
                None => groups.push((formatter, vec![path])),
            }
        }
        let open = groups
            .into_iter()
            .filter_map(|(formatter, paths)| {
                let namespace = namespace(formatter, root, &paths, config)?;
                let results = ResultCache::open(root, &name(formatter), namespace);
                results.enabled().then_some((formatter, results))
            })
            .collect();
        Self { open }
    }

    fn get(&self, formatter: Formatter) -> Option<&ResultCache> {
        self.open
            .iter()
            .find(|(known, _)| *known == formatter)
            .map(|(_, results)| results)
    }

    pub(super) fn lookup(&self, tool: Formatter, path: &Path, rel: &str) -> Cached {
        let Some(results) = self.get(tool) else {
            return Cached::Miss(None);
        };
        cached(results.lookup_covering(path, rel, &Settled::covers))
    }

    pub(super) fn lookup_text(&self, tool: Formatter, rel: &str, text: &str) -> Cached {
        self.get(tool).map_or(Cached::Miss(None), |results| {
            cached(results.lookup_text(rel, text, &Settled::covers))
        })
    }

    pub(super) fn store(&self, tool: Formatter, pending: Option<Pending>, settled: &Settled) {
        if let (Some(results), Some(pending)) = (self.get(tool), pending) {
            results.store(pending, settled);
        }
    }
}

fn cached(found: Lookup<(Settled, u128)>) -> Cached {
    match found {
        Lookup::Hit((settled, content)) => Cached::Known(settled.known_for(content)),
        Lookup::Miss(pending) => Cached::Miss(pending.map(|mut pending| {
            pending.release_bytes();
            pending
        })),
    }
}

fn name(formatter: Formatter) -> String {
    format!("fmt-{formatter:?}").to_ascii_lowercase()
}

const RUBOCOP_FILES: &[&str] = &[
    ".rubocop",
    ".rubocop.yml",
    ".rubocop_todo.yml",
    ".config/.rubocop.yml",
    ".config/rubocop/config.yml",
    ".ruby-version",
    ".tool-versions",
    "mise.toml",
    ".mise.toml",
    "Gemfile",
    "Gemfile.lock",
    "gems.rb",
    "gems.locked",
];

fn namespace(
    formatter: Formatter,
    root: &Path,
    files: &[PathBuf],
    config: &FmtConfig,
) -> Option<u128> {
    let mut key = Key::new(format!("{formatter:?}\n{config:?}"));
    match formatter {
        Formatter::Shfmt => {
            key.tool(&tools::shell::SHFMT)?;
            key.ancestors(files, &[".editorconfig"])?;
        }
        Formatter::Gofmt => return None,
        Formatter::Terraform => key.tool(&tools::terraform::TERRAFORM)?,
        Formatter::ClangFormat => {
            key.tool(&tools::cfamily::CLANG_FORMAT)?;
            key.ancestors(
                files,
                &[".clang-format", "_clang-format", ".clang-format-ignore"],
            )?;
        }
        Formatter::Buf => {
            key.tool(&tools::proto::BUF)?;
            key.ancestors(files, &["buf.yaml", "buf.work.yaml"])?;
        }
        Formatter::Mago => {
            key.tool(&tools::php::MAGO)?;
            key.ancestors(files, &tools::php::CONFIG_NAMES)?;
            key.ancestors(files, &["composer.json"])?;
            key.file(root.join("mago.toml"));
            key.file(root.join("composer.json"));
            key.env(&["MAGO_"]);
        }
        Formatter::Ktlint => {
            key.tool(&tools::kotlin::KTLINT)?;
            key.binary(tools::kotlin::java()?)?;
            key.ancestors(files, &[".editorconfig"])?;
            key.part(Some(project_formatter::identity(files, |path| {
                project_formatter::formats_kotlin(path).to_string()
            })))?;
            key.env(&[
                "KTLINT_",
                "JAVA_TOOL_OPTIONS",
                "JDK_JAVA_OPTIONS",
                "_JAVA_OPTIONS",
            ]);
        }
        Formatter::GoogleJavaFormat => {
            tools::java::format_identity(&mut key, files, &config.java)?;
        }
        Formatter::Dart => {
            tools::dart::format_identity(&mut key)?;
            key.ancestors(
                files,
                &[
                    "analysis_options.yaml",
                    "pubspec.yaml",
                    "pubspec.lock",
                    ".dart_tool/package_config.json",
                ],
            )?;
            key.follow_yaml(&["include"])?;
            key.env(&["DART_", "FLUTTER_", "PUB_"]);
        }
        Formatter::Rustfmt => {
            tools::rust::format_identity(&mut key, files)?;
            key.ancestors(
                files,
                &[
                    "rustfmt.toml",
                    ".rustfmt.toml",
                    "Cargo.toml",
                    "rust-toolchain",
                    "rust-toolchain.toml",
                ],
            )?;
            key.home(&[
                "rustfmt.toml",
                ".rustfmt.toml",
                ".config/rustfmt/rustfmt.toml",
                ".config/rustfmt/.rustfmt.toml",
                "Library/Application Support/rustfmt/rustfmt.toml",
                "Library/Application Support/rustfmt/.rustfmt.toml",
            ]);
            if let Some(appdata) = std::env::var_os("APPDATA") {
                key.file(PathBuf::from(&appdata).join("rustfmt").join("rustfmt.toml"));
                key.file(
                    PathBuf::from(&appdata)
                        .join("rustfmt")
                        .join(".rustfmt.toml"),
                );
            }
            key.env(&["RUSTUP_", "RUSTFMT"]);
        }
        Formatter::SwiftFormat => {
            tools::swift::format_identity(&mut key, root)?;
            key.ancestors(files, &[".swift-format", ".swiftformat", ".swift-version"])?;
            key.env(&["TOOLCHAINS", "DEVELOPER_DIR", "SWIFTLY_", "SDKROOT"]);
        }
        Formatter::Rubocop => {
            tools::ruby::format_identity(&mut key, root)?;
            key.ancestors(files, RUBOCOP_FILES)?;
            key.files(tools::ruby::gemspecs_above(files));
            key.home(&[".rubocop.yml", ".config/rubocop/config.yml"]);
            key.follow_yaml(&["inherit_from", "require", "plugins"])?;
            key.env(&["RUBOCOP_", "BUNDLE_", "GEM_", "RUBY", "RBENV_", "ASDF_"]);
        }
        #[cfg(feature = "sql")]
        Formatter::Sqruff => return None,
    }
    key.finish(&name(formatter), |_, _| false)
}
