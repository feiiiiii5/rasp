#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: scripts/build-snap.sh <version> <binary> <platform> <out-dir>}"
binary="${2:?usage: scripts/build-snap.sh <version> <binary> <platform> <out-dir>}"
platform="${3:?usage: scripts/build-snap.sh <version> <binary> <platform> <out-dir>}"
out="${4:?usage: scripts/build-snap.sh <version> <binary> <platform> <out-dir>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
version="${version#v}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/snap" "$work/binary"
sed "s/@VERSION@/$version/g" "$root/packaging/snap/snapcraft.yaml" >"$work/snap/snapcraft.yaml"
install -m 755 "$binary" "$work/binary/rasp"
(cd "$work" && snapcraft pack --destructive-mode --platform "$platform" --output "rasp_${version}_${platform}.snap")
mv "$work/rasp_${version}_${platform}.snap" "$out/"
ls -l "$out"
