import argparse
import base64
import hashlib
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

PLATFORMS = {
    "aarch64-apple-darwin/rasp": "macosx_11_0_arm64",
    "x86_64-apple-darwin/rasp": "macosx_10_12_x86_64",
    "x86_64-unknown-linux-musl/rasp": "manylinux_2_17_x86_64.manylinux2014_x86_64.musllinux_1_1_x86_64",
    "aarch64-unknown-linux-musl/rasp": "manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64",
    "x86_64-pc-windows-msvc/rasp.exe": "win_amd64",
}


def digest(data: bytes) -> str:
    return (
        "sha256="
        + base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    )


def metadata(version: str) -> str:
    readme = (ROOT / "README.md").read_text()
    return (
        "Metadata-Version: 2.1\n"
        "Name: rasp-cli\n"
        f"Version: {version}\n"
        "Summary: One fast binary that keeps any project clean: policy checks, formatters, linters and type checkers across every language\n"
        "Home-page: https://rasp.pulkit.page\n"
        "Author: Pulkit\n"
        "License: MIT\n"
        "Project-URL: Source, https://github.com/pulkitxm/rasp\n"
        "Project-URL: Documentation, https://rasp.pulkit.page/docs\n"
        "Project-URL: Issues, https://github.com/pulkitxm/rasp/issues\n"
        "Keywords: cli,lint,formatter,monorepo,ci\n"
        "Classifier: Environment :: Console\n"
        "Classifier: License :: OSI Approved :: MIT License\n"
        "Classifier: Programming Language :: Rust\n"
        "Requires-Python: >=3.8\n"
        "Description-Content-Type: text/markdown\n"
        "\n"
        f"{readme}"
    )


def build(version: str, binary: Path, tag: str, out: Path) -> Path:
    name = "rasp.exe" if binary.name.endswith(".exe") else "rasp"
    info = f"rasp_cli-{version}.dist-info"
    entries = [
        (f"rasp_cli-{version}.data/scripts/{name}", binary.read_bytes(), 0o755),
        (f"{info}/METADATA", metadata(version).encode(), 0o644),
        (
            f"{info}/WHEEL",
            f"Wheel-Version: 1.0\nGenerator: rasp build-wheels\nRoot-Is-Purelib: false\nTag: py3-none-{tag}\n".encode(),
            0o644,
        ),
        (f"{info}/licenses/LICENSE", (ROOT / "LICENSE").read_bytes(), 0o644),
    ]
    record = "".join(
        f"{path},{digest(data)},{len(data)}\n" for path, data, _ in entries
    )
    record += f"{info}/RECORD,,\n"
    entries.append((f"{info}/RECORD", record.encode(), 0o644))
    wheel = out / f"rasp_cli-{version}-py3-none-{tag}.whl"
    with zipfile.ZipFile(wheel, "w", zipfile.ZIP_DEFLATED) as archive:
        for path, data, mode in entries:
            item = zipfile.ZipInfo(path, date_time=(2020, 1, 1, 0, 0, 0))
            item.compress_type = zipfile.ZIP_DEFLATED
            item.external_attr = (0o100000 | mode) << 16
            archive.writestr(item, data)
    return wheel


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("version")
    parser.add_argument("binaries", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--only", action="append", default=[])
    args = parser.parse_args()
    version = args.version.removeprefix("v")
    args.out.mkdir(parents=True, exist_ok=True)
    assets = args.only or list(PLATFORMS)
    for asset in assets:
        binary = args.binaries / asset
        if asset not in PLATFORMS or not binary.is_file():
            print(f"build-wheels: no {asset} in {args.binaries}", file=sys.stderr)
            return 1
        print(build(version, binary, PLATFORMS[asset], args.out))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
