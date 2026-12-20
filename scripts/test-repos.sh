#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/test-repos.sh <base-url> <version>"
base="${1:?$usage}"
version="${2:?$usage}"
limit="${RASP_REPO_TEST_TIMEOUT:-300}"

keys="$(mktemp -d)"
trap 'rm -rf "$keys"' EXIT
fetch() {
  curl -fsSL --retry 3 --connect-timeout 10 --max-time 60 -o "$keys/$2" "$base/$1"
}
fetch apt/rasp.asc rasp.asc
fetch rpm/rasp.repo rasp.repo
fetch apk/rasp.rsa.pub rasp.rsa.pub

run() {
  local image="$1" name
  name="rasp-repo-test-$$-${image//[^a-z0-9]/-}"
  echo "== $image"
  local code=0
  timeout -k 10 "$limit" docker run --rm --name "$name" --network host --platform linux/amd64 \
    -v "$keys:/rasp-keys:ro" "$image" sh -euc "$2
rasp --version
test \"\$(rasp --version)\" = 'rasp $version'" || code=$?
  [ "$code" -eq 0 ] && return
  docker rm -f "$name" >/dev/null 2>&1 || true
  if [ "$code" -eq 124 ] || [ "$code" -eq 137 ]; then
    echo "::error::$image did not finish within ${limit}s"
  else
    echo "::error::$image failed with exit code $code"
  fi
  exit 1
}

apt_setup="case $base in https:*) apt-get update -qq && apt-get install -y -qq ca-certificates >/dev/null ;; esac
install -d -m 0755 /etc/apt/keyrings
cp /rasp-keys/rasp.asc /etc/apt/keyrings/rasp.asc
echo \"deb [arch=\$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/rasp.asc] $base/apt stable main\" >/etc/apt/sources.list.d/rasp.list
apt-get update -qq -o Dir::Etc::sourcelist=sources.list.d/rasp.list -o Dir::Etc::sourceparts=- -o Acquire::Retries=3 -o Acquire::http::Timeout=20
apt-get install -y -qq --no-install-recommends rasp >/dev/null"
run debian:stable-slim "$apt_setup"
run ubuntu:24.04 "$apt_setup"
run ubuntu:22.04 "$apt_setup"

rpm_setup="cp /rasp-keys/rasp.repo /etc/yum.repos.d/rasp.repo
dnf install -y -q --disablerepo='*' --enablerepo=rasp --setopt=install_weak_deps=False --setopt=timeout=20 --setopt=retries=3 rasp"
run fedora:latest "$rpm_setup"
run rockylinux:9 "$rpm_setup"
run opensuse/leap:15.6 "zypper -q --non-interactive modifyrepo --disable --all
zypper -q --non-interactive addrepo /rasp-keys/rasp.repo
zypper -q --non-interactive --gpg-auto-import-keys install --repo rasp rasp"

run alpine:latest "cp /rasp-keys/rasp.rsa.pub /etc/apk/keys/rasp.rsa.pub
echo $base/apk >/tmp/repositories
apk add -q --repositories-file /tmp/repositories rasp"

run archlinux:latest "pacman-key --init >/dev/null 2>&1
pacman-key --add /rasp-keys/rasp.asc >/dev/null 2>&1
pacman-key --lsign-key \"\$(gpg --with-colons --show-keys /rasp-keys/rasp.asc | awk -F: '\$1 == \"fpr\" { print \$10; exit }')\" >/dev/null 2>&1
pacman -U --noconfirm $base/arch/rasp-x86_64.pkg.tar.zst >/dev/null"
