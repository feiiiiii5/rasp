use std::path::Path;

use anyhow::{Context as _, Result, bail};

use super::managed::{Archive, Asset, Tool};
use super::run_tool;
use crate::config::FmtTable;

pub(crate) static GOOGLE_JAVA_FORMAT: Tool = Tool {
    name: "google-java-format",
    version: "2.0.0",
    env: "RASP_GOOGLE_JAVA_FORMAT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_linux-x86-64",
            sha256: "c351f587e6dd1f11836be7296894ea2ab3bd91847dbd14101f4f04d390380fe9",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_linux-arm64",
            sha256: "3193ae2e3a32634a45effc9f575005e7adf202699ab4d9d6488ff1a715588d10",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_darwin-arm64",
            sha256: "04b13ad486bcc29ef64f7168c2d3eb330e73ae458610ba5bcf44f6018b655dc4",
            archive: Archive::Raw,
            member: "",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://github.com/google/google-java-format/releases/download/v2.0.0/google-java-format_windows-x86-64.exe",
            sha256: "6e757021d3b5a8133ca3b5b1915c4cf38dc46ad0886bc9059fcc2ccb7b6036e5",
            archive: Archive::Raw,
            member: "",
        },
    ],
};

pub(crate) fn is_java(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext == "java")
}

pub(crate) fn format(path: &Path, text: &str, table: &FmtTable) -> Result<String> {
    let mut args = Vec::new();
    for (key, value) in table {
        let flag = match key.as_str() {
            "style" => match value.as_str().context("fmt.java.style must be a string")? {
                "google" => continue,
                "aosp" => "--aosp",
                other => bail!("fmt.java.style must be google or aosp, not {other}"),
            },
            "sort_imports" => "--skip-sorting-imports",
            "remove_unused_imports" => "--skip-removing-unused-imports",
            "reflow_long_strings" => "--skip-reflowing-long-strings",
            "format_javadoc" => "--skip-javadoc-formatting",
            _ => bail!("unknown option fmt.java.{key}"),
        };
        if key == "style"
            || !value
                .as_bool()
                .context(format!("fmt.java.{key} must be a boolean"))?
        {
            args.push(flag.to_owned());
        }
    }
    args.push("-".to_owned());
    let output = run_tool(&GOOGLE_JAVA_FORMAT, &args, Some(text), path.parent())?;
    if !output.status.success() {
        bail!(
            "{}",
            String::from_utf8_lossy(&output.stderr)
                .trim()
                .replace("<stdin>", &path.display().to_string())
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}
