#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/test-repos.sh <base-url> <version>"
base="${1:?$usage}"
version="${2:?$usage}"

run() {
  echo "== $1"
  docker run --rm --network host --platform linux/amd64 "$1" sh -euc "$2
rasp --version
test \"\$(rasp --version)\" = 'rasp $version'"
}

apt_setup="apt-get update -qq && apt-get install -y -qq curl ca-certificates >/dev/null
install -d -m 0755 /etc/apt/keyrings
curl -fsSL $base/apt/rasp.asc -o /etc/apt/keyrings/rasp.asc
echo \"deb [arch=\$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/rasp.asc] $base/apt stable main\" >/etc/apt/sources.list.d/rasp.list
apt-get update -qq && apt-get install -y -qq rasp >/dev/null"
run debian:stable-slim "$apt_setup"
run ubuntu:24.04 "$apt_setup"
run ubuntu:22.04 "$apt_setup"

rpm_setup="curl -fsSL $base/rpm/rasp.repo -o /etc/yum.repos.d/rasp.repo && dnf install -y -q rasp"
run fedora:latest "$rpm_setup"
run rockylinux:9 "$rpm_setup"
run opensuse/leap:15.6 "zypper -q --non-interactive modifyrepo --disable --all && zypper -q --non-interactive --gpg-auto-import-keys addrepo $base/rpm/rasp.repo && zypper -q --non-interactive --gpg-auto-import-keys install rasp"

run alpine:latest "wget -qO /etc/apk/keys/rasp.rsa.pub $base/apk/rasp.rsa.pub
echo $base/apk >>/etc/apk/repositories
apk add -q rasp"

run archlinux:latest "curl -fsSL $base/apt/rasp.asc -o /tmp/rasp.asc
pacman-key --init >/dev/null 2>&1
pacman-key --add /tmp/rasp.asc >/dev/null 2>&1
pacman-key --lsign-key \"\$(gpg --with-colons --show-keys /tmp/rasp.asc | awk -F: '\$1 == \"fpr\" { print \$10; exit }')\" >/dev/null 2>&1
pacman -U --noconfirm $base/arch/rasp-x86_64.pkg.tar.zst >/dev/null"
