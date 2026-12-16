#!/usr/bin/env bash
set -euo pipefail

tag="${1:?usage: scripts/fetch-binaries.sh <tag> <out-dir>}"
out="${2:?usage: scripts/fetch-binaries.sh <tag> <out-dir>}"
repo="${RASP_REPO:-pulkitxm/rasp}"
mkdir -p "$out/archives"
gh release download "$tag" --repo "$repo" --dir "$out/archives" --clobber \
  --pattern 'rasp-*.tar.xz' --pattern 'rasp-*.zip' --pattern SHA256SUMS
(cd "$out/archives" && sha256sum --check --ignore-missing --quiet SHA256SUMS)
for archive in "$out"/archives/rasp-*; do
  name="$(basename "$archive")"
  target="${name#rasp-}"
  target="${target%.tar.xz}"
  target="${target%.zip}"
  mkdir -p "$out/$target"
  case "$name" in
    *.zip) unzip -qo "$archive" -d "$out/$target" ;;
    *) tar -xJf "$archive" -C "$out/$target" ;;
  esac
done
