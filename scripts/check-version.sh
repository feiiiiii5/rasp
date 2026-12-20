#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
python3 -I - "$root" "${1:-}" <<'PY'
import collections
import json
import os
import re
import sys
import tomllib
from pathlib import Path

root = Path(sys.argv[1])
platforms = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"]

cargo = tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"]
lock = [
    package["version"]
    for package in tomllib.loads((root / "Cargo.lock").read_text())["package"]
    if package["name"] == "rasp-cli"
]
npm = json.loads((root / "npm/rasp/package.json").read_text())
optional = npm.get("optionalDependencies", {})
plugin = json.loads((root / "plugin/.claude-plugin/plugin.json").read_text())

found = {
    "Cargo.toml [package] version": cargo,
    "Cargo.lock rasp-cli version": lock[0] if len(lock) == 1 else f"{len(lock)} rasp-cli entries",
    "npm/rasp/package.json version": npm.get("version"),
    **{
        f"npm/rasp/package.json @pulkitxm/rasp-{platform}": optional.get(f"@pulkitxm/rasp-{platform}")
        for platform in platforms
    },
    "plugin/.claude-plugin/plugin.json version": plugin.get("version"),
}

want = sys.argv[2].removeprefix("v") or collections.Counter(map(str, found.values())).most_common(1)[0][0]
problems = []
if not re.fullmatch(r"\d+\.\d+\.\d+", want):
    problems.append(f"{want!r} is not a version like 1.2.3")
problems += [f"{where} is {value!r}, expected {want}" for where, value in found.items() if value != want]
extra = sorted(set(optional) - {f"@pulkitxm/rasp-{platform}" for platform in platforms})
problems += [f"npm/rasp/package.json has an unexpected optional dependency {name}" for name in extra]

prefix = "::error title=version::" if os.environ.get("GITHUB_ACTIONS") else "error: "
for problem in problems:
    print(prefix + problem)
if problems:
    print("fix: scripts/bump-version.sh " + want)
    sys.exit(1)
print(f"Cargo.toml, Cargo.lock, npm/rasp/package.json and plugin.json are all at {want}")
PY
