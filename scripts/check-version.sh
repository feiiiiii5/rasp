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

manifest = tomllib.loads((root / "Cargo.toml").read_text())
members = manifest["workspace"]["members"]
member_manifests = {member: tomllib.loads((root / member / "Cargo.toml").read_text()) for member in members}
crates = {member: data["package"]["name"] for member, data in member_manifests.items()}
lock = collections.defaultdict(list)
for package in tomllib.loads((root / "Cargo.lock").read_text())["package"]:
    lock[package["name"]].append(package["version"])
npm = json.loads((root / "npm/rasp/package.json").read_text())
optional = npm.get("optionalDependencies", {})
plugin = json.loads((root / "plugin/.claude-plugin/plugin.json").read_text())


def locked(name):
    versions = lock.get(name, [])
    return versions[0] if len(versions) == 1 else f"{len(versions)} {name} entries"


found = {
    "Cargo.toml [package] version": manifest["package"]["version"],
    "Cargo.toml [workspace.package] version": manifest.get("workspace", {}).get("package", {}).get("version"),
    "Cargo.lock rasp-cli version": locked("rasp-cli"),
    **{f"Cargo.lock {name} version": locked(name) for name in crates.values()},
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
problems += [
    f"{member}/Cargo.toml must take its version from the workspace (version.workspace = true)"
    for member, data in member_manifests.items()
    if data["package"].get("version") != {"workspace": True}
]


def dependency_tables(data):
    for key in ("dependencies", "build-dependencies", "dev-dependencies"):
        yield key, data.get(key, {})
    for target, tables in data.get("target", {}).items():
        for key in ("dependencies", "build-dependencies", "dev-dependencies"):
            yield f"target.{target}.{key}", tables.get(key, {})


for where, data in [("Cargo.toml", manifest)] + [(f"{m}/Cargo.toml", d) for m, d in member_manifests.items()]:
    for table, dependencies in dependency_tables(data):
        for name, spec in dependencies.items():
            if not isinstance(spec, dict) or "path" not in spec:
                continue
            if table.endswith("dev-dependencies") and "version" not in spec:
                continue
            if spec.get("version") != f"={want}":
                problems.append(f"{where} [{table}] {name} is {spec.get('version')!r}, expected '={want}'")

prefix = "::error title=version::" if os.environ.get("GITHUB_ACTIONS") else "error: "
for problem in problems:
    print(prefix + problem)
if problems:
    print("fix: scripts/bump-version.sh " + want)
    sys.exit(1)
print(f"rasp-cli, its {len(crates)} workspace crates, npm/rasp/package.json and plugin.json are all at {want}")
PY
