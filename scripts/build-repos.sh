#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/build-repos.sh <packages-dir> <out-dir> <base-url> <tag>"
packages="$(cd "${1:?$usage}" && pwd)"
out="${2:?$usage}"
base="${3:?$usage}"
tag="${4:?$usage}"
version="${tag#v}"
repo="${RASP_REPO:-pulkitxm/rasp}"
root="$(cd "$(dirname "$0")/.." && pwd)"
apk_key="${RASP_APK_KEY_FILE:?set RASP_APK_KEY_FILE to the Alpine RSA private key}"
fingerprint="$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
if [ -z "$fingerprint" ]; then
  echo "build-repos: no secret key in the gpg keyring" >&2
  exit 1
fi
mkdir -p "$out"
out="$(cd "$out" && pwd)"
gpg --batch --armor --export "$fingerprint" >"$out/.rasp.asc"
openssl rsa -in "$apk_key" -pubout -out "$out/.rasp.rsa.pub" 2>/dev/null
if [ "${RASP_ALLOW_TEST_KEY:-}" != 1 ]; then
  published="$(gpg --batch --with-colons --show-keys "$root/packaging/keys/rasp.asc" | awk -F: '$1 == "fpr" { print $10; exit }')"
  if [ "$fingerprint" != "$published" ]; then
    echo "build-repos: the signing key $fingerprint is not packaging/keys/rasp.asc ($published)" >&2
    exit 1
  fi
  if ! cmp -s "$out/.rasp.rsa.pub" "$root/packaging/keys/rasp.rsa.pub"; then
    echo "build-repos: the Alpine key does not match packaging/keys/rasp.rsa.pub" >&2
    exit 1
  fi
fi
sign() {
  gpg --batch --yes --local-user "$fingerprint" "$@"
}
download="https://github.com/$repo/releases/download/$tag"
redirects="$out/_redirects"
: >"$redirects"

apt="$out/apt"
pool="pool/main/r/rasp"
mkdir -p "$apt/$pool"
for arch in amd64 arm64; do
  name="rasp_${version}-1_${arch}.deb"
  cp "$packages/$name" "$apt/$pool/$name"
  echo "/apt/$pool/$name $download/$name 302" >>"$redirects"
  dir="dists/stable/main/binary-$arch"
  mkdir -p "$apt/$dir"
  (cd "$apt" && dpkg-scanpackages --arch "$arch" pool /dev/null >"$dir/Packages" && gzip -9 -n -k -f "$dir/Packages")
done
(
  cd "$apt"
  apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=rasp \
    -o APT::FTPArchive::Release::Label=rasp \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
    -o APT::FTPArchive::Release::Components=main \
    -o APT::FTPArchive::Release::Description="rasp packages" \
    release dists/stable >dists/stable/Release
  sign --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release
  sign --armor --clearsign --output dists/stable/InRelease dists/stable/Release
)
cp "$out/.rasp.asc" "$apt/rasp.asc"

rpm="$out/rpm"
mkdir -p "$rpm"
for arch in x86_64 aarch64; do
  name="rasp-${version}-1.${arch}.rpm"
  cp "$packages/$name" "$rpm/$name"
  echo "/rpm/$name $download/$name 302" >>"$redirects"
done
createrepo_c --quiet "$rpm"
sign --armor --detach-sign --output "$rpm/repodata/repomd.xml.asc" "$rpm/repodata/repomd.xml"
cp "$out/.rasp.asc" "$rpm/rasp.asc"
sed "s|@BASE@|$base|g" "$root/packaging/rasp.repo" >"$rpm/rasp.repo"

apk="$out/apk"
for arch in x86_64 aarch64; do
  mkdir -p "$apk/$arch"
  cp "$packages/rasp-${version}-r1.${arch}.apk" "$apk/$arch/rasp-${version}-r1.apk"
  echo "/apk/$arch/rasp-${version}-r1.apk $download/rasp-${version}-r1.${arch}.apk 302" >>"$redirects"
done
cp "$out/.rasp.rsa.pub" "$apk/rasp.rsa.pub"
cp "$apk_key" "$out/.apk-signing-key"
docker run --rm -v "$out:/repo" alpine:latest sh -euc '
  apk add -q abuild
  mv /repo/.apk-signing-key /tmp/rasp.rsa
  cp /repo/apk/rasp.rsa.pub /etc/apk/keys/rasp.rsa.pub
  for arch in x86_64 aarch64; do
    cd /repo/apk/$arch
    apk index -q -o APKINDEX.tar.gz ./*.apk
    abuild-sign -q -k /tmp/rasp.rsa -p rasp.rsa.pub APKINDEX.tar.gz
  done
  chown -R '"$(id -u):$(id -g)"' /repo
'
rm -f "$out/.apk-signing-key" "$out/.rasp.asc" "$out/.rasp.rsa.pub"
find "$out" -type f | sort
