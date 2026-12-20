#!/bin/sh
set -eu

repo="pulkitxm/rasp"
default_dir="$HOME/.rasp/bin"
dir="${RASP_INSTALL_DIR:-$default_dir}"

say() {
  printf '%s\n' "$*"
}

fail() {
  printf 'rasp: %s\n' "$*" >&2
  exit 1
}

tilde() {
  case "$1" in
    "$HOME") printf '~' ;;
    "$HOME"/*) printf '%s/%s' '~' "${1#"$HOME"/}" ;;
    *) printf '%s' "$1" ;;
  esac
}

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-musl" ;;
  *) fail "unsupported OS $(uname -s); use cargo install rasp-cli" ;;
esac

case "$(uname -m)" in
  arm64 | aarch64) arch="aarch64" ;;
  x86_64 | amd64) arch="x86_64" ;;
  *) fail "unsupported CPU $(uname -m)" ;;
esac

target="$arch-$os"
asset="rasp-$target.tar.xz"
tag="${RASP_VERSION:-}"
if [ -z "$tag" ]; then
  latest="$(curl -fsSL -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest")" ||
    fail "could not find the latest release"
  tag="${latest##*/}"
fi
case "$tag" in
  v*) ;;
  *) tag="v$tag" ;;
esac
base="https://github.com/$repo/releases/download/$tag"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

say "Downloading rasp ${tag#v} for $target"
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "could not download $base/SHA256SUMS"
curl -fsSL "$base/$asset" -o "$tmp/$asset" || fail "could not download $base/$asset"

expected="$(grep " \*\{0,1\}$asset\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$tmp/$asset" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1)"
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  fail "checksum mismatch for $asset"
fi

tar -xJf "$tmp/$asset" -C "$tmp" rasp
mkdir -p "$dir"
dir="$(cd "$dir" && pwd)"
install -m 755 "$tmp/rasp" "$dir/rasp"
version="$("$dir/rasp" --version 2>/dev/null)" || fail "installed $dir/rasp but it does not run"
say "Installed ${version} to $(tilde "$dir")/rasp"

case ":$PATH:" in
  *":$dir:"*)
    say "Then try:  rasp init"
    exit 0
    ;;
esac

escape() {
  printf '%s' "$1" | sed 's/[\\"$`]/\\&/g'
}

if [ -z "${RASP_INSTALL_DIR:-}" ] || [ "$dir" = "$(cd "$default_dir" 2>/dev/null && pwd)" ]; then
  shown_dir="\$HOME/.rasp/bin"
  patterns="\$HOME/.rasp/bin
\${HOME}/.rasp/bin
~/.rasp/bin
$default_dir
$dir"
else
  shown_dir="$(escape "$dir")"
  patterns="$dir"
fi

shell_name="$(basename "${SHELL:-sh}")"
case "$shell_name" in
  fish)
    line="fish_add_path \"$shown_dir\""
    now="fish_add_path \"$shown_dir\""
    ;;
  *)
    line="export PATH=\"$shown_dir:\$PATH\""
    now="$line"
    ;;
esac

bash_login_file() {
  for name in .bash_profile .bash_login .profile; do
    if [ -e "$HOME/$name" ]; then
      printf '%s' "$HOME/$name"
      return
    fi
  done
  printf '%s' "$HOME/.bash_profile"
}

case "$shell_name" in
  zsh) files="${ZDOTDIR:-$HOME}/.zshrc" ;;
  bash)
    files="$HOME/.bashrc"
    if [ "$os" = "apple-darwin" ]; then
      files="$files
$(bash_login_file)"
    fi
    ;;
  fish) files="${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/rasp.fish" ;;
  *) files="$HOME/.profile" ;;
esac

mentions_dir() {
  [ -f "$1" ] || return 1
  printf '%s\n' "$patterns" | while IFS= read -r pattern; do
    if [ -n "$pattern" ] && grep -Fq -- "$pattern" "$1"; then
      echo found
      break
    fi
  done | grep -q found
}

writable() {
  if [ -e "$1" ]; then
    [ -f "$1" ] && [ -w "$1" ]
  else
    parent="$(dirname "$1")"
    while [ ! -e "$parent" ]; do
      parent="$(dirname "$parent")"
    done
    [ -d "$parent" ] && [ -w "$parent" ]
  fi
}

add_line() {
  mkdir -p "$(dirname "$1")"
  if [ -s "$1" ] && [ "$(tail -c 1 "$1")" != "" ]; then
    printf '\n' >>"$1"
  fi
  printf '%s\n' "$line" >>"$1"
}

if [ "${RASP_NO_MODIFY_PATH:-}" = "1" ]; then
  say "$(tilde "$dir") is not on PATH; RASP_NO_MODIFY_PATH=1, so no startup file was changed"
  say "To use rasp, add it to PATH:  $now"
  exit 0
fi

pending=""
printf '%s\n' "$files" >"$tmp/files"
while IFS= read -r file; do
  if mentions_dir "$file"; then
    say "$(tilde "$dir") is already on PATH in $(tilde "$file")"
  elif writable "$file"; then
    add_line "$file"
    say "Added $(tilde "$dir") to PATH in $(tilde "$file")"
  else
    say "Could not write $(tilde "$file"); add this line to it yourself:  $line"
    pending=1
  fi
done <"$tmp/files"

if [ -n "$pending" ]; then
  say "To use rasp now, run:  $now"
else
  say "To use rasp in this terminal, run:  $now"
fi
say "Then try:  rasp init"
