#!/usr/bin/env bash
set -euo pipefail

tag="${1:?usage: scripts/package.sh <tag> <out-dir>}"
out="${2:?usage: scripts/package.sh <tag> <out-dir>}"
version="${tag#v}"
repo="${RASP_REPO:-pulkitxm/rasp}"
root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

"$root/scripts/fetch-binaries.sh" "$tag" "$work"
sums="$work/archives/SHA256SUMS"

sum_of() {
  local value
  value="$(awk -v name="$1" '$2 == name || $2 == "*" name { print $1 }' "$sums")"
  if [ -z "$value" ]; then
    echo "package: $tag has no checksum for $1" >&2
    exit 1
  fi
  printf '%s' "$value"
}

release_date="$(gh release view "$tag" --repo "$repo" --json publishedAt --jq '.publishedAt[0:10]')"
render() {
  sed -e "s/@VERSION@/$version/g" \
    -e "s/@SHA256_MACOS_AARCH64@/$(sum_of rasp-aarch64-apple-darwin.tar.xz)/g" \
    -e "s/@SHA256_MACOS_X86_64@/$(sum_of rasp-x86_64-apple-darwin.tar.xz)/g" \
    -e "s/@SHA256_LINUX_AARCH64@/$(sum_of rasp-aarch64-unknown-linux-musl.tar.xz)/g" \
    -e "s/@SHA256_LINUX_X86_64@/$(sum_of rasp-x86_64-unknown-linux-musl.tar.xz)/g" \
    -e "s/@SHA256_WINDOWS_X86_64@/$(sum_of rasp-x86_64-pc-windows-msvc.zip)/g" \
    -e "s/@SHA256_WINDOWS_X86_64_UPPER@/$(sum_of rasp-x86_64-pc-windows-msvc.zip | tr '[:lower:]' '[:upper:]')/g" \
    -e "s/@RELEASE_DATE@/$release_date/g" \
    "$1" >"$2"
  if grep -n '@[A-Z0-9_]*@' "$2"; then
    echo "package: unrendered placeholder in $2" >&2
    exit 1
  fi
}

render "$root/packaging/homebrew/rasp.rb" "$out/rasp.rb"
render "$root/packaging/scoop/rasp.json" "$out/rasp.json"
render "$root/packaging/aur/PKGBUILD" "$out/rasp-bin.PKGBUILD"
mkdir -p "$work/winget"
for manifest in "$root"/packaging/winget/*.yaml; do
  render "$manifest" "$work/winget/$(basename "$manifest")"
done
(cd "$work/winget" && zip -q -X -9 "$out/rasp-winget-manifests.zip" ./*.yaml)
mkdir -p "$work/chocolatey/tools"
render "$root/packaging/chocolatey/rasp.nuspec" "$work/chocolatey/rasp.nuspec"
render "$root/packaging/chocolatey/tools/chocolateyinstall.ps1" "$work/chocolatey/tools/chocolateyinstall.ps1"
(cd "$work/chocolatey" && zip -q -X -9 -r "$out/rasp-chocolatey.zip" rasp.nuspec tools)

for pair in x86_64:amd64 aarch64:arm64; do
  arch="${pair%%:*}"
  stage="$work/stage-$arch"
  mkdir -p "$stage"
  install -m 755 "$work/$arch-unknown-linux-musl/rasp" "$stage/rasp"
  install -m 644 "$root/LICENSE" "$stage/LICENSE"
  for format in deb:.deb rpm:.rpm apk:.apk archlinux:.pkg.tar.zst; do
    (cd "$stage" && RASP_ARCH="${pair#*:}" RASP_VERSION="$version" \
      nfpm package --config "$root/packaging/nfpm.yaml" --packager "${format%%:*}" \
      --target "$out/rasp-$arch${format#*:}")
  done
done
ls -l "$out"
