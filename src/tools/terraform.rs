use std::path::Path;

use anyhow::{Result, bail};

use super::managed::{Archive, Asset, Tool};
use super::run_tool;

pub(crate) static TERRAFORM: Tool = Tool {
    name: "terraform",
    version: "1.17.3",
    env: "RASP_TERRAFORM",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_linux_amd64.zip",
            sha256: "c020da3e2b9e6ab1484119034bfe4233aa2b1669fc10e2455edded020ccd0510",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_linux_arm64.zip",
            sha256: "f776c79bfd8ab9c2ddef36a2a2c27b8b44f9cd0ab56f7e6ce1e39e5884a985db",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_darwin_amd64.zip",
            sha256: "f5dc415ff9368b0856f3c97c90191bf4715f9f9cfcbd6e9c9926515cd1f9f2c4",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_darwin_arm64.zip",
            sha256: "1ec818694f4905a016f34daf131ea6e8a058d1c8fb031eca3b63a19d1f22d184",
            archive: Archive::Zip,
            member: "terraform",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://releases.hashicorp.com/terraform/1.17.3/terraform_1.17.3_windows_amd64.zip",
            sha256: "21755094fca331f6e29c07f8cb43fbf2827416ed35798eea32fcf6dade10b1b9",
            archive: Archive::Zip,
            member: "terraform.exe",
        },
    ],
};

pub(crate) fn is_terraform(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext, "tf" | "tfvars"))
        || name.ends_with(".tftest.hcl")
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let args = ["fmt".to_owned(), "-no-color".to_owned(), "-".to_owned()];
    let output = run_tool(&TERRAFORM, &args, Some(text), path.parent())?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr)
            .trim()
            .replace("<stdin>", &path.display().to_string());
        bail!("{message}");
    }
    Ok(String::from_utf8(output.stdout)?)
}
