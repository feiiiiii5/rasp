#!/bin/sh
set -eu

repo="pulkitxm/rasp"
dir="${RASP_INSTALL_DIR:-$HOME/.rasp/bin}"

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-musl" ;;
  *)
    echo "rasp: unsupported OS $(uname -s); use cargo install rasp-cli" >&2; exit 1
    ;;
esac

case "$(uname -m)" in
  arm64 | aarch64) arch="aarch64" ;;
  x86_64 | amd64) arch="x86_64" ;;
  *)
    echo "rasp: unsupported CPU $(uname -m)" >&2; exit 1
    ;;
esac

asset="rasp-$arch-$os.tar.xz"
if [ -n "${RASP_VERSION:-}" ]; then
  base="https://github.com/$repo/releases/download/$RASP_VERSION"
else
  base="https://github.com/$repo/releases/latest/download"
fi
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $asset"
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS"
curl -fsSL "$base/$asset" -o "$tmp/$asset"

expected="$(grep " \*\{0,1\}$asset\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$tmp/$asset" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1)"
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  echo "rasp: checksum mismatch for $asset" >&2
  exit 1
fi

tar -xJf "$tmp/$asset" -C "$tmp" rasp
mkdir -p "$dir"
install -m 755 "$tmp/rasp" "$dir/rasp"
echo "Installed rasp to $dir/rasp"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "Add $dir to your PATH to run rasp." ;;
esac
