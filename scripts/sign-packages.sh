#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/sign-packages.sh <tag> <out-dir>"
tag="${1:?$usage}"
out="${2:?$usage}"
version="${tag#v}"
root="$(cd "$(dirname "$0")/.." && pwd)"
: "${RASP_GPG_KEY_FILE:?set RASP_GPG_KEY_FILE to the armored packages signing key}"
: "${RASP_APK_KEY_FILE:?set RASP_APK_KEY_FILE to the Alpine RSA private key}"
export NFPM_PASSPHRASE="${NFPM_PASSPHRASE:-}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

"$root/scripts/fetch-binaries.sh" "$tag" "$work"

while read -r triple debian rpm apk; do
  stage="$work/stage-$debian"
  mkdir -p "$stage"
  install -m 755 "$work/$triple/rasp" "$stage/rasp"
  install -m 644 "$root/LICENSE" "$stage/LICENSE"
  for target in "deb:rasp_${version}-1_${debian}.deb" "rpm:rasp-${version}-1.${rpm}.rpm" "apk:rasp-${version}-r1.${apk}.apk"; do
    (cd "$stage" && RASP_ARCH="$debian" RASP_VERSION="$version" \
      nfpm package --config "$root/packaging/nfpm.yaml" --packager "${target%%:*}" \
      --target "$out/${target#*:}")
  done
done <<'TABLE'
x86_64-unknown-linux-musl amd64 x86_64 x86_64
aarch64-unknown-linux-musl arm64 aarch64 aarch64
TABLE
ls -l "$out"
