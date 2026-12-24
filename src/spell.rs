pub(crate) const RULE: &str = "typos";
const MAX_BYTES: u64 = 64 << 20;

#[cfg(feature = "spell")]
pub(crate) use checker::run;

#[cfg(not(feature = "spell"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "matches the signature of the spell-enabled run"
)]
pub(crate) fn run(
    _request: &crate::engine::Request<'_>,
    _progress: &(dyn Fn(usize) + Sync),
) -> anyhow::Result<crate::engine::Outcome> {
    Ok(crate::engine::Outcome::default())
}

#[cfg(feature = "spell")]
mod dictionary;

#[cfg(feature = "spell")]
mod checker {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use anyhow::Result;
    use rayon::prelude::*;

    use crate::cache::Computed;
    use crate::diagnostic::{Diagnostic, Finding, Severity};
    use crate::engine::{self, IgnoreRules, Outcome, Plan, Request};

    use super::RULE;
    use super::dictionary::Spelling;

    use typos_cli::config::Locale;

    type Policy<'a> = typos_cli::policy::Policy<'a, 'a, 'a>;

    struct Start {
        dir: PathBuf,
        file: Option<PathBuf>,
        excludes: ignore::gitignore::Gitignore,
        ignores: IgnoreRules,
        config: u128,
    }

    #[derive(Default)]
    struct Locales {
        default: Locale,
        by_type: HashMap<String, Locale>,
    }

    impl Locales {
        fn new(config: &typos_cli::config::Config) -> Self {
            Self {
                default: config.default.dict.locale(),
                by_type: config
                    .type_
                    .patterns()
                    .map(|(name, options)| (name.to_string(), options.engine.dict.locale()))
                    .collect(),
            }
        }

        fn of(&self, file_type: Option<&str>) -> Locale {
            file_type
                .and_then(|name| self.by_type.get(name))
                .copied()
                .unwrap_or(self.default)
        }
    }

    struct Resolved<'a> {
        policy: Policy<'a>,
        locale: Locale,
        explicit: bool,
        config: u128,
    }

    impl Resolved<'_> {
        fn spelling(&self) -> Spelling<'_> {
            Spelling::new(self.policy.dict, self.locale)
        }

        fn cache_key(&self, rel: &str) -> String {
            format!(
                "{rel}\0{:032x}{}{}{}",
                self.config,
                u8::from(self.explicit),
                u8::from(self.policy.check_files),
                u8::from(self.policy.check_filenames)
            )
        }
    }

    fn config_key(dir: &Path) -> Result<u128> {
        for ancestor in dir.ancestors() {
            for name in typos_cli::config::SUPPORTED_FILE_NAMES {
                let file = ancestor.join(name);
                if file.exists() && typos_cli::config::Config::from_file(&file)?.is_some() {
                    let mut seen = file.as_os_str().as_encoded_bytes().to_vec();
                    seen.extend_from_slice(&std::fs::read(&file)?);
                    return Ok(twox_hash::XxHash3_128::oneshot(&seen));
                }
            }
        }
        Ok(0)
    }

    impl Start {
        fn skips(&self, path: &Path) -> bool {
            let Ok(rel) = path.strip_prefix(&self.dir) else {
                return false;
            };
            let parts: Vec<_> = rel.components().collect();
            let mut current = self.dir.clone();
            parts.iter().enumerate().any(|(index, part)| {
                current.push(part);
                self.excludes
                    .matched(&current, index + 1 < parts.len())
                    .is_ignore()
            })
        }
    }

    struct Speller<'s> {
        engine: typos_cli::policy::ConfigEngine<'s>,
        locales: HashMap<PathBuf, Locales>,
        starts: Vec<Start>,
    }

    impl<'s> Speller<'s> {
        fn new(
            storage: &'s typos_cli::policy::ConfigStorage,
            root: &Path,
            paths: &[PathBuf],
        ) -> Result<Self> {
            let mut engine = typos_cli::policy::ConfigEngine::new(storage);
            let explicit = if paths.is_empty() {
                vec![root.to_path_buf()]
            } else {
                paths.to_vec()
            };
            let mut locales = HashMap::new();
            let mut starts = Vec::with_capacity(explicit.len());
            for path in explicit {
                let (dir, file) = if path.is_file() {
                    let dir = path
                        .parent()
                        .map_or_else(|| path.clone(), Path::to_path_buf);
                    (dir, Some(path))
                } else {
                    (path, None)
                };
                engine.init_dir(&dir)?;
                locales.extend([(dir.clone(), Locales::new(&engine.load_config(&dir)?))]);
                let walk = engine.walk(&dir);
                let anchor = if dir.starts_with(root) { root } else { &dir };
                let mut excludes = ignore::gitignore::GitignoreBuilder::new(anchor);
                for pattern in &walk.extend_exclude {
                    _ = excludes.add_line(None, pattern)?;
                }
                starts.push(Start {
                    excludes: excludes.build()?,
                    ignores: IgnoreRules {
                        hidden: walk.ignore_hidden(),
                        dot_ignore: walk.ignore_dot(),
                        git: walk.ignore_vcs(),
                        parents: walk.ignore_parent(),
                    },
                    config: config_key(&dir)?,
                    dir,
                    file,
                });
            }
            Ok(Self {
                engine,
                locales,
                starts,
            })
        }

        fn configured(&self, path: &Path) -> (Policy<'_>, Locale) {
            let policy = self.engine.policy(path);
            let locale = path
                .ancestors()
                .find_map(|dir| self.locales.get(dir))
                .map_or_default(|locales| locales.of(policy.file_type));
            (policy, locale)
        }

        fn files(&self, request: &Request<'_>) -> Result<Vec<PathBuf>> {
            let Some(within) = request.within() else {
                return engine::kept_files(request.root, Vec::new(), request.config);
            };
            let entries = self
                .starts
                .iter()
                .flat_map(|start| {
                    let from = start.file.as_ref().unwrap_or(&start.dir);
                    engine::walk_by(
                        std::slice::from_ref(from),
                        &within,
                        start.ignores,
                        true,
                        request.config.files.vendored,
                    )
                })
                .collect();
            let mut files = engine::kept_files(request.root, entries, request.config)?;
            if let Some(only) = &request.only {
                files.retain(|path| only.contains(path));
            }
            Ok(files)
        }

        fn policy(&self, path: &Path) -> Option<Resolved<'_>> {
            let name = path.file_name()?;
            if typos_cli::config::SUPPORTED_FILE_NAMES
                .iter()
                .any(|config| name == *config)
            {
                return None;
            }
            if let Some(start) = self
                .starts
                .iter()
                .find(|start| start.file.as_deref() == Some(path))
            {
                let (policy, locale) = self.configured(path);
                return Some(Resolved {
                    policy,
                    locale,
                    explicit: true,
                    config: start.config,
                });
            }
            let Some(start) = self
                .starts
                .iter()
                .filter(|start| start.file.is_none() && path.starts_with(&start.dir))
                .max_by_key(|start| start.dir.components().count())
            else {
                return Some(Resolved {
                    policy: Policy::new(),
                    locale: Locale::default(),
                    explicit: false,
                    config: 0,
                });
            };
            (!start.skips(path)).then(|| {
                let (policy, locale) = self.configured(path);
                Resolved {
                    policy,
                    locale,
                    explicit: false,
                    config: start.config,
                }
            })
        }
    }

    struct Source {
        text: String,
        raw: Option<Vec<u8>>,
        lossless: bool,
    }

    fn read(path: &Path, explicit: bool, policy: &Policy<'_>) -> Option<Source> {
        decode(engine::read_bytes(path)?, explicit, policy)
    }

    fn decode(bytes: Vec<u8>, explicit: bool, policy: &Policy<'_>) -> Option<Source> {
        use content_inspector::ContentType;

        match content_inspector::inspect(&bytes) {
            ContentType::UTF_8 | ContentType::UTF_8_BOM => Some(utf8(bytes)),
            ContentType::UTF_16LE => utf16(encoding_rs::UTF_16LE, &bytes),
            ContentType::UTF_16BE => utf16(encoding_rs::UTF_16BE, &bytes),
            ContentType::BINARY | ContentType::UTF_32LE | ContentType::UTF_32BE => {
                (explicit || policy.binary).then(|| utf8(bytes))
            }
        }
    }

    fn utf8(bytes: Vec<u8>) -> Source {
        match String::from_utf8(bytes) {
            Ok(text) => Source {
                text,
                raw: None,
                lossless: true,
            },
            Err(error) => {
                let bytes = error.into_bytes();
                let mut text = String::with_capacity(bytes.len());
                for chunk in bytes.utf8_chunks() {
                    text.push_str(chunk.valid());
                    text.extend(std::iter::repeat_n('?', chunk.invalid().len()));
                }
                Source {
                    text,
                    raw: Some(bytes),
                    lossless: false,
                }
            }
        }
    }

    fn utf16(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<Source> {
        let (text, had_errors) = encoding.decode_with_bom_removal(bytes);
        (!had_errors).then(|| Source {
            text: text.into_owned(),
            raw: None,
            lossless: false,
        })
    }

    fn find(text: &str, resolved: &Resolved<'_>) -> Vec<Finding> {
        find_in(text, text.as_bytes(), resolved)
    }

    fn find_in(text: &str, raw: &[u8], resolved: &Resolved<'_>) -> Vec<Finding> {
        let policy = &resolved.policy;
        let ignored: Vec<std::ops::Range<usize>> = policy
            .ignore
            .iter()
            .flat_map(|pattern| pattern.find_iter(text).map(|found| found.range()))
            .collect();
        typos::check_bytes(raw, policy.tokenizer, &resolved.spelling())
            .filter(|typo| {
                let first = typo.byte_offset;
                let last = (first + typo.typo.len()).saturating_sub(1);
                !ignored
                    .iter()
                    .any(|range| range.contains(&first) || range.contains(&last))
            })
            .filter_map(|typo| {
                let start = typo.byte_offset;
                let end = start + typo.typo.len();
                describe(&typo).map(|(message, fix)| {
                    let finding = Finding::new(start, end, message);
                    match fix {
                        Some(fix) => finding.with_fix(fix),
                        None => finding,
                    }
                })
            })
            .collect()
    }

    fn describe<'t>(typo: &'t typos::Typo<'t>) -> Option<(String, Option<&'t str>)> {
        match &typo.corrections {
            typos::Status::Valid => None,
            typos::Status::Invalid => Some((format!("`{}` is disallowed", typo.typo), None)),
            typos::Status::Corrections(corrections) => {
                let list = corrections
                    .iter()
                    .map(|c| format!("`{c}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let fix = match corrections.as_slice() {
                    [only] => Some(only.as_ref()),
                    _ => None,
                };
                Some((format!("`{}` should be {list}", typo.typo), fix))
            }
        }
    }

    fn file_name_typos(path: &Path, resolved: &Resolved<'_>) -> Vec<String> {
        if !resolved.policy.check_filenames {
            return Vec::new();
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return Vec::new();
        };
        find(name, resolved)
            .into_iter()
            .map(|finding| format!("file name {}", finding.message))
            .collect()
    }

    pub(crate) fn run(request: &Request<'_>, progress: &(dyn Fn(usize) + Sync)) -> Result<Outcome> {
        let started = Instant::now();
        let storage = typos_cli::policy::ConfigStorage::new();
        let speller = Speller::new(&storage, request.root, &request.paths)?;
        let files = speller.files(request)?;
        let plan = Plan::new(request.config, &request.rule_filter)?;
        let results = engine::result_cache(request, "spell");
        let done = AtomicUsize::new(0);
        let fixed_files = AtomicUsize::new(0);
        let fixes_applied = AtomicUsize::new(0);
        let too_big = std::sync::Mutex::new(Vec::new());
        let unsaved = std::sync::Mutex::new(Vec::new());
        let mut diagnostics: Vec<Diagnostic> = files
            .par_iter()
            .flat_map_iter(|path| {
                let count = done.fetch_add(1, Ordering::Relaxed) + 1;
                if count.is_multiple_of(64) {
                    progress(count);
                }
                let rel = engine::relative(request.root, path);
                let level = plan.engine_level(RULE, &rel);
                let Some(resolved) = speller.policy(path).filter(|_| level != Severity::Off) else {
                    return Vec::new();
                };
                let Resolved {
                    policy, explicit, ..
                } = &resolved;
                if let Ok(meta) = std::fs::metadata(path)
                    && meta.len() > super::MAX_BYTES
                {
                    too_big
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(format!(
                            "{rel} is {} MiB, over the {} MiB that rasp spell reads, so it was not checked",
                            meta.len() >> 20,
                            super::MAX_BYTES >> 20
                        ));
                    return Vec::new();
                }
                let cached: Vec<Diagnostic> = results
                    .get_or_compute(path, &resolved.cache_key(&rel), |bytes| {
                        let source = bytes
                            .filter(|_| policy.check_files && !engine::is_encrypted(&rel))
                            .and_then(|bytes| decode(bytes, *explicit, policy));
                        Some(Computed::keep(diagnose(path, &rel, level, &resolved, source)))
                    })
                    .unwrap_or_default();
                if !request.fix || !cached.iter().any(|d| d.fixable) {
                    return cached;
                }
                let Some(Source { text, lossless, .. }) = read(path, *explicit, policy) else {
                    return cached;
                };
                let edits = engine::wanted_fixes(&text, &tagged(find(&text, &resolved), level));
                let count = edits.len();
                let Some(updated) = engine::apply_fixes(&text, edits)
                    .filter(|_| lossless)
                    .filter(|updated| {
                        let saved = engine::overwrite(path, &text, updated)
                            .map_err(|error| engine::Unsaved::new(path, error));
                        saved
                            .map_err(|error| {
                                unsaved
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .push(engine::ToolFailure::new("spell", &error.into()));
                            })
                            .is_ok()
                    })
                else {
                    return cached;
                };
                _ = fixed_files.fetch_add(1, Ordering::Relaxed);
                _ = fixes_applied.fetch_add(count, Ordering::Relaxed);
                diagnose(
                    path,
                    &rel,
                    level,
                    &resolved,
                    Some(Source {
                        text: updated,
                        raw: None,
                        lossless,
                    }),
                )
            })
            .collect();
        progress(files.len());
        diagnostics.sort();
        let mut notes = too_big
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        notes.sort();
        Ok(Outcome {
            notes,
            failed: unsaved
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            diagnostics,
            files_checked: files.len(),
            files_fixed: fixed_files.into_inner(),
            fixes_applied: fixes_applied.into_inner(),
            duration: started.elapsed(),
        })
    }

    fn diagnose(
        path: &Path,
        rel: &str,
        level: Severity,
        resolved: &Resolved<'_>,
        source: Option<Source>,
    ) -> Vec<Diagnostic> {
        let mut diagnostics: Vec<Diagnostic> = file_name_typos(path, resolved)
            .into_iter()
            .map(|message| Diagnostic {
                rule: RULE.to_owned(),
                severity: level,
                path: rel.to_owned(),
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
                message,
                source: None,
                fixable: false,
            })
            .collect();
        let Some(Source {
            text,
            raw,
            lossless,
        }) = source
        else {
            return diagnostics;
        };
        let mut found = find_in(&text, raw.as_deref().unwrap_or(text.as_bytes()), resolved);
        if !lossless {
            for finding in &mut found {
                finding.fix = None;
            }
        }
        diagnostics.extend(engine::to_diagnostics(rel, &text, tagged(found, level)));
        diagnostics
    }

    fn tagged(found: Vec<Finding>, level: Severity) -> Vec<(String, Severity, Finding)> {
        found
            .into_iter()
            .map(|finding| (RULE.to_owned(), level, finding))
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::{Locale, Policy, Resolved, find};

        #[test]
        fn finds_and_fixes_typos() {
            let word = ["t", "eh"].concat();
            let resolved = Resolved {
                policy: Policy::new(),
                locale: Locale::default(),
                explicit: false,
                config: 0,
            };
            let found = find(
                &format!("let {word} = 1;\nfn calculate() {{}}\n"),
                &resolved,
            );
            assert_eq!(found.len(), 1, "one typo");
            let fix = found.first().and_then(|f| f.fix.as_ref());
            assert_eq!(fix.map(|f| f.replacement.as_str()), Some("the"), "fix");
        }
    }
}
