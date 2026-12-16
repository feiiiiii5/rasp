#!/usr/bin/env bash
set -euo pipefail

pkgbuild="${1:?usage: scripts/publish-aur.sh <PKGBUILD>}"
pkgbuild="$(cd "$(dirname "$pkgbuild")" && pwd)/$(basename "$pkgbuild")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

field() {
  sed -n "s/^$1=//p" "$pkgbuild" | tr -d "'\"()"
}
version="$(field pkgver)"
x86_url="$(field source_x86_64)"
arm_url="$(field source_aarch64)"
x86_sum="$(field sha256sums_x86_64)"
arm_sum="$(field sha256sums_aarch64)"

git clone --quiet ssh://aur@aur.archlinux.org/rasp-bin.git "$work/aur"
cd "$work/aur"
cp "$pkgbuild" PKGBUILD
cat >.SRCINFO <<SRCINFO
pkgbase = rasp-bin
	pkgdesc = $(field pkgdesc)
	pkgver = $version
	pkgrel = 1
	url = $(field url)
	arch = x86_64
	arch = aarch64
	license = MIT
	provides = rasp
	conflicts = rasp
	source_x86_64 = ${x86_url//\$pkgver/$version}
	sha256sums_x86_64 = $x86_sum
	source_aarch64 = ${arm_url//\$pkgver/$version}
	sha256sums_aarch64 = $arm_sum

pkgname = rasp-bin
SRCINFO
git add PKGBUILD .SRCINFO
if git diff --cached --quiet; then
  echo "publish-aur: rasp-bin $version is already on the AUR"
  exit 0
fi
git -c user.name=Pulkit -c user.email=pulkitxm@users.noreply.github.com commit --quiet -m "Update to $version"
git push --quiet origin HEAD:master
echo "publish-aur: pushed rasp-bin $version"
