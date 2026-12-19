#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/test-ppa-package.sh <sources-dir> <version>"
sources="$(cd "${1:?$usage}" && pwd)"
version="${2:?$usage}"

for dsc in "$sources"/*.dsc; do
  number="${dsc##*~ubuntu}"
  number="${number%.dsc}"
  echo "== ubuntu:$number $(basename "$dsc")"
  docker run --rm --platform linux/amd64 -v "$sources:/sources:ro" "ubuntu:$number" sh -euc "
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq && apt-get install -y -qq --no-install-recommends build-essential debhelper dpkg-dev >/dev/null
cd /tmp && dpkg-source -x /sources/$(basename "$dsc") build >/dev/null
cd build && dpkg-buildpackage -b -us -uc >/dev/null
apt-get install -y -qq /tmp/rasp_*.deb >/dev/null
rasp --version
test \"\$(rasp --version)\" = 'rasp $version'"
done
