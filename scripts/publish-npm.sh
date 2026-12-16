#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: scripts/publish-npm.sh <version> [--dry-run]}"
dry_run="${2:-}"
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

"$root/scripts/fetch-binaries.sh" "v${version}" "$work/bin"

publish() {
  local name
  name="$(node -p "require('$1/package.json').name")"
  if [ "$dry_run" != "--dry-run" ] && npm view "$name@$version" version >/dev/null 2>&1; then
    echo "$name@$version is already published"
    return
  fi
  local args=(publish --access public)
  if [ "$dry_run" = "--dry-run" ]; then
    args+=(--dry-run)
  fi
  if [ -n "${NPM_PROVENANCE:-}" ]; then
    args+=(--provenance)
  fi
  npm "${args[@]}" "$1"
}

while read -r suffix target os cpu exe; do
  dir="$work/pkg-$suffix"
  mkdir -p "$dir/bin"
  install -m 755 "$work/bin/$target/rasp$exe" "$dir/bin/rasp$exe"
  cat >"$dir/package.json" <<JSON
{
  "name": "@pulkitxm/rasp-$suffix",
  "version": "$version",
  "description": "The rasp binary for $os $cpu",
  "repository": { "type": "git", "url": "git+https://github.com/pulkitxm/rasp.git" },
  "homepage": "https://rasp.pulkit.page",
  "license": "MIT",
  "os": ["$os"],
  "cpu": ["$cpu"],
  "files": ["bin"],
  "preferUnplugged": true
}
JSON
  publish "$dir"
done <<'TABLE'
darwin-arm64 aarch64-apple-darwin darwin arm64
darwin-x64 x86_64-apple-darwin darwin x64
linux-arm64 aarch64-unknown-linux-musl linux arm64
linux-x64 x86_64-unknown-linux-musl linux x64
win32-x64 x86_64-pc-windows-msvc win32 x64 .exe
TABLE

main="$work/main"
cp -R "$root/npm/rasp" "$main"
cp "$root/README.md" "$main/README.md"
node -e '
const fs = require("fs");
const [file, version] = process.argv.slice(1);
const pkg = JSON.parse(fs.readFileSync(file, "utf8"));
pkg.version = version;
for (const name of Object.keys(pkg.optionalDependencies)) pkg.optionalDependencies[name] = version;
fs.writeFileSync(file, JSON.stringify(pkg, null, 2) + "\n");
' "$main/package.json" "$version"
publish "$main"
