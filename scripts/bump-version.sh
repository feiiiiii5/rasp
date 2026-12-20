#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/bump-version.sh X.Y.Z"
version="${1:?$usage}"
version="${version#v}"
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "error: '$version' is not a version like 1.2.3" >&2
  echo "$usage" >&2
  exit 2
fi
root="$(cd "$(dirname "$0")/.." && pwd)"

python3 -I - "$root" "$version" <<'PY'
import re
import sys
import tomllib
from pathlib import Path

root, version = Path(sys.argv[1]), sys.argv[2]
platforms = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"]
members = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["members"]
crates = ["rasp-cli"] + [
    tomllib.loads((root / member / "Cargo.toml").read_text())["package"]["name"] for member in members
]
path_dependency = r'(?m)^(.*path = "(?:crates/|\.\./)rasp-[^"]*".*)$'
edits = {
    "Cargo.toml": [
        r'(?ms)(^\[package\]\n(?:(?!^\[).)*?^version = ")[^"]*(")',
        r'(?ms)(^\[workspace\.package\]\n(?:(?!^\[).)*?^version = ")[^"]*(")',
    ],
    "Cargo.lock": [rf'(?m)(^name = "{crate}"\nversion = ")[^"]*(")' for crate in crates],
    "npm/rasp/package.json": [r'(?m)(^  "version": ")[^"]*(")']
    + [rf'(?m)(^    "@pulkitxm/rasp-{platform}": ")[^"]*(")' for platform in platforms],
    "plugin/.claude-plugin/plugin.json": [r'(?m)(^  "version": ")[^"]*(")'],
}


def pin(match):
    line, count = re.subn(r'version = "=?[^"]*"', f'version = "={version}"', match.group(1))
    if count != 1:
        sys.exit(f"error: the path dependency has no version: {match.group(1).strip()}")
    return line


updated = {}
for name, patterns in edits.items():
    text = (root / name).read_text()
    for pattern in patterns:
        text, count = re.subn(pattern, rf"\g<1>{version}\g<2>", text, count=1)
        if count != 1:
            sys.exit(f"error: {name}: found no line matching {pattern}")
    updated[name] = text
for manifest in ["Cargo.toml"] + [f"{member}/Cargo.toml" for member in members]:
    text = updated.get(manifest) or (root / manifest).read_text()
    updated[manifest] = re.sub(path_dependency, pin, text)
for name, text in updated.items():
    (root / name).write_text(text)
print(f"{len(updated)} files: {version}")
PY

"$root/scripts/check-version.sh" "$version"
