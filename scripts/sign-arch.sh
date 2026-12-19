#!/usr/bin/env bash
set -euo pipefail

dir="${1:?usage: scripts/sign-arch.sh <dir>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
fingerprint="$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
if [ -z "$fingerprint" ]; then
  echo "sign-arch: no secret key in the gpg keyring" >&2
  exit 1
fi
if [ "${RASP_ALLOW_TEST_KEY:-}" != 1 ]; then
  published="$(gpg --batch --with-colons --show-keys "$root/packaging/keys/rasp.asc" | awk -F: '$1 == "fpr" { print $10; exit }')"
  if [ "$fingerprint" != "$published" ]; then
    echo "sign-arch: the signing key $fingerprint is not packaging/keys/rasp.asc ($published)" >&2
    exit 1
  fi
fi
found=0
for package in "$dir"/*.pkg.tar.zst; do
  [ -e "$package" ] || continue
  gpg --batch --yes --local-user "$fingerprint" --detach-sign --output "$package.sig" "$package"
  gpg --batch --verify "$package.sig" "$package"
  found=$((found + 1))
done
if [ "$found" -eq 0 ]; then
  echo "sign-arch: no .pkg.tar.zst in $dir" >&2
  exit 1
fi
