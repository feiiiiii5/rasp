use std::path::Path;

use anyhow::{Result, bail};

use super::managed::{Archive, Asset, Tool};
use super::run_tool;

pub(crate) static CLANG_FORMAT: Tool = Tool {
    name: "clang-format",
    version: "23.1.8",
    env: "RASP_CLANG_FORMAT",
    assets: &[
        Asset {
            target: "linux-x86_64",
            url: "https://files.pythonhosted.org/packages/1f/59/7b2f54f5ea4a46f6b89d9d514070202b5b75a7f7ca4c3da29376c1545bc3/clang_format-23.1.8-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
            sha256: "c19d177badee30701cdfc7d943102a806bf8455bd5061efda2082f68752ef843",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "linux-aarch64",
            url: "https://files.pythonhosted.org/packages/d5/c0/7d76834f44f2fbad0f71be3a8e97ce18b6b21b98878397b064d167721658/clang_format-23.1.8-py2.py3-none-manylinux_2_26_aarch64.manylinux_2_28_aarch64.whl",
            sha256: "295ee5bbfbf2b6f7746656a424d78fbe9131bcd66939c686b4c0fdf790d618f5",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "macos-x86_64",
            url: "https://files.pythonhosted.org/packages/b3/47/8878417bdf899c2c857ae7c355b3a3c872f25dbf3dd736f54b5921d80e7c/clang_format-23.1.8-py2.py3-none-macosx_10_9_x86_64.whl",
            sha256: "ada3873a68da6f65e04727427c3bf3e4f46f5f22954716f1cf3b15ebfd58a321",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "macos-aarch64",
            url: "https://files.pythonhosted.org/packages/0b/89/ccf3e3ae9069052af3e4a5e464d473b94900cf4b287d60489e485d4a73b5/clang_format-23.1.8-py2.py3-none-macosx_11_0_arm64.whl",
            sha256: "d2cf4a9b154dbd47f7524b534e2886a1e4b51f098257aac90a6e859155f08e83",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format",
        },
        Asset {
            target: "windows-x86_64",
            url: "https://files.pythonhosted.org/packages/8a/e1/810fcf95de967f8c47a9bdbc0f40193da8f18682d330a4f808f9e6d7c177/clang_format-23.1.8-py2.py3-none-win_amd64.whl",
            sha256: "3d78c191de383c77c5e43d7405e15a2851220a1e2b99fb8626033612556d35f7",
            archive: Archive::Zip,
            member: "clang_format/data/bin/clang-format.exe",
        },
    ],
};

pub(crate) fn is_c_family(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "c" | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "c++"
                | "hh"
                | "hpp"
                | "hxx"
                | "h++"
                | "ipp"
                | "inl"
                | "mm"
                | "cu"
                | "cuh"
        )
    })
}

pub(crate) fn format(path: &Path, text: &str) -> Result<String> {
    let args = [format!("--assume-filename={}", path.display())];
    let output = run_tool(&CLANG_FORMAT, &args, Some(text), path.parent())?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}
