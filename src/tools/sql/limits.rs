use std::path::Path;

use anyhow::{Result, anyhow, bail};
use sqruff_lib::core::config::Value;

use super::config::{Settings, core};
use super::fixed::Use;

const BYTE_LIMIT: &str = "large_file_skip_byte_limit";
const DEFAULT_TO_LINT: i128 = 20_000;
const CHAR_LIMIT: &str = "large_file_skip_char_limit";

#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    bytes: Option<i128>,
    chars: Option<i128>,
    pub(super) fail: bool,
}

impl Limits {
    pub(super) fn new(settings: &Settings, used_for: Use) -> Result<Self> {
        let default = (used_for != Use::Format).then_some(DEFAULT_TO_LINT);
        Ok(Self {
            bytes: limit(settings, BYTE_LIMIT, default)?,
            chars: limit(settings, CHAR_LIMIT, None)?,
            fail: core(settings, "large_file_skip_fail").is_some_and(Value::to_bool),
        })
    }

    pub(super) fn exceeded_by(&self, file: &Path) -> Option<String> {
        let bytes = usize::try_from(std::fs::metadata(file).ok()?.len()).ok()?;
        over(bytes, "bytes", BYTE_LIMIT, self.bytes).or_else(|| {
            _ = self.chars?;
            self.chars_exceeded_by(&std::fs::read_to_string(file).ok()?)
        })
    }

    pub(super) fn exceeded_by_text(&self, text: &str) -> Option<String> {
        over(text.len(), "bytes", BYTE_LIMIT, self.bytes).or_else(|| self.chars_exceeded_by(text))
    }

    fn chars_exceeded_by(&self, text: &str) -> Option<String> {
        let limit = self.chars?;
        over(text.chars().count(), "characters", CHAR_LIMIT, Some(limit))
    }

    pub(super) fn require(&self, text: &str) -> Result<()> {
        if !self.fail {
            return Ok(());
        }
        match self.exceeded_by_text(text) {
            Some(reason) => bail!("{reason}, and large_file_skip_fail is on"),
            None => Ok(()),
        }
    }
}

fn over(size: usize, unit: &str, key: &str, limit: Option<i128>) -> Option<String> {
    limit
        .filter(|limit| i128::try_from(size).is_ok_and(|size| size > *limit))
        .map(|limit| format!("{size} {unit} is over the {key} of {limit}"))
}

fn limit(settings: &Settings, key: &str, default: Option<i128>) -> Result<Option<i128>> {
    let Some(value) = core(settings, key) else {
        return Ok(default);
    };
    if !value.to_bool() {
        return Ok(None);
    }
    let shown = match value {
        Value::Int(limit) => return Ok(Some(i128::from(*limit))),
        Value::Bool(limit) => return Ok(Some(i128::from(*limit))),
        Value::Float(limit) => limit.to_string(),
        Value::String(limit) => limit.to_string(),
        other => format!("{other:?}"),
    };
    let whole = shown.split('.').next().unwrap_or(&shown);
    let digits = if matches!(value, Value::Float(_)) {
        whole
    } else {
        shown.trim()
    };
    digits
        .parse()
        .map(|limit| Some(limit).filter(|limit| *limit != 0))
        .map_err(|_| anyhow!("{key} cannot be converted to an integer: {shown:?}"))
}
