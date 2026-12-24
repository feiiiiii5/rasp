use std::path::{Path, PathBuf};

use super::super::glob::absolute;

#[derive(Debug, Clone)]
pub(crate) struct Mapping {
    pub(crate) scope: PathBuf,
    pub(crate) prefix: String,
    pub(crate) wildcard: bool,
    pub(crate) values: Vec<String>,
}

impl Mapping {
    pub(crate) fn new(scope: &Path, key: &str, targets: &[String]) -> Self {
        let (prefix, wildcard) = key
            .find('*')
            .and_then(|at| key.get(..at))
            .map_or((key, false), |prefix| (prefix, true));
        Self {
            scope: scope.to_path_buf(),
            prefix: prefix.to_owned(),
            wildcard,
            values: targets
                .iter()
                .map(|target| absolute(scope, target))
                .collect(),
        }
    }

    pub(crate) fn apply(&self, from: &Path, specifier: &str) -> Vec<String> {
        if !from.starts_with(&self.scope) {
            return Vec::new();
        }
        let captured = match specifier.strip_prefix(self.prefix.as_str()) {
            Some(rest) if self.wildcard || rest.is_empty() => rest,
            _ => return Vec::new(),
        };
        self.values
            .iter()
            .map(|value| value.replacen('*', captured, 1))
            .collect()
    }
}

pub(crate) fn sort(mappings: &mut [Mapping]) {
    mappings.sort_by_key(|m| {
        std::cmp::Reverse((m.scope.as_os_str().len(), !m.wildcard, m.prefix.len()))
    });
}
