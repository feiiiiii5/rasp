#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/test-install-sh.sh [sh] [bash] [zsh] [fish]"
root="$(cd "$(dirname "$0")/.." && pwd)"
installer="$root/install.sh"
if [ $# -gt 0 ]; then
  shells=("$@")
else
  shells=(sh bash zsh fish)
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
os="$(uname -s)"
passed=0
failed=0

default_line="export PATH=\"\$HOME/.rasp/bin:\$PATH\""
base_path="/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
for shell in "${shells[@]}"; do
  case "$shell" in
    sh | bash | zsh | fish) ;;
    *)
      echo "$usage" >&2
      exit 2
      ;;
  esac
  found="$(command -v "$shell")" || {
    echo "$shell is not installed" >&2
    exit 2
  }
  case ":$base_path:" in
    *":$(dirname "$found"):"*) ;;
    *) base_path="$base_path:$(dirname "$found")" ;;
  esac
done

check() {
  local name="$1"
  shift
  if "$@"; then
    passed=$((passed + 1))
    echo "ok    $name"
  else
    failed=$((failed + 1))
    echo "FAIL  $name"
  fi
}

new_home() {
  local home="$work/$1"
  mkdir -p "$home"
  printf '%s' "$home"
}

install_into() {
  local home="$1" shell="$2"
  shift 2
  env -i HOME="$home" PATH="${TEST_PATH:-$base_path}" SHELL="$(command -v "$shell")" TERM=dumb "$@" \
    sh -s <"$installer" >"$home.out" 2>&1
}

startup_files() {
  local home="$1" shell="$2"
  case "$shell" in
    zsh) echo "$home/.zshrc" ;;
    bash)
      echo "$home/.bashrc"
      if [ "$os" = Darwin ]; then
        echo "$home/.bash_profile"
      fi
      ;;
    fish) echo "$home/.config/fish/conf.d/rasp.fish" ;;
    sh) echo "$home/.profile" ;;
  esac
}

expected_line() {
  local shell="$1" dir="$2"
  if [ "$shell" = fish ]; then
    printf 'fish_add_path "%s"\n' "$dir"
  else
    printf 'export PATH="%s:%s"\n' "$dir" "\$PATH"
  fi
}

lines_matching() {
  grep -Fxc -- "$2" "$1" 2>/dev/null || true
}

finds_rasp() {
  local home="$1" shell="$2" version="$3" flags out path
  path="$(command -v "$shell")"
  case "$shell" in
    zsh) set -- -ic -lic ;;
    bash)
      if [ "$os" = Darwin ]; then
        set -- -lic -ic
      else
        set -- -ic
      fi
      ;;
    fish) set -- -c -lc ;;
    sh) set -- -lc ;;
  esac
  for flags in "$@"; do
    out="$(env -i HOME="$home" PATH="$base_path" SHELL="$path" TERM=dumb "$path" "$flags" 'rasp --version' </dev/null 2>/dev/null)" || return 1
    [ "$out" = "$version" ] || return 1
  done
}

finds_login_bash() {
  local out
  out="$(env -i HOME="$1" PATH="$base_path" SHELL="$(command -v bash)" TERM=dumb bash -lic 'rasp --version' </dev/null 2>/dev/null)" || return 1
  [ "$out" = "$2" ]
}

only_rasp_files() {
  [ -z "$(cd "$1" && find . -type f ! -path './.rasp/*')" ]
}

for shell in "${shells[@]}"; do
  home="$(new_home "$shell-fresh")"
  install_into "$home" "$shell"
  version="$("$home/.rasp/bin/rasp" --version)"
  line="$(expected_line "$shell" "\$HOME/.rasp/bin")"
  check "$shell: installs and prints the version it runs" grep -Fxq "Installed $version to ~/.rasp/bin/rasp" "$home.out"
  check "$shell: says what it downloads" grep -Eq "^Downloading ${version} for (aarch64|x86_64)-(apple-darwin|unknown-linux-musl)$" "$home.out"
  while IFS= read -r file; do
    check "$shell: adds one line to ${file#"$home"/}" [ "$(lines_matching "$file" "$line")" = 1 ]
    check "$shell: ${file#"$home"/} holds only that line" [ "$(wc -l <"$file" | tr -d ' ')" = 1 ]
    check "$shell: reports ${file#"$home"/}" grep -Fxq "Added ~/.rasp/bin to PATH in ~/${file#"$home"/}" "$home.out"
  done < <(startup_files "$home" "$shell")
  check "$shell: prints the command for this terminal" grep -Fxq "To use rasp in this terminal, run:  $line" "$home.out"
  check "$shell: ends with the next step" [ "$(tail -n 1 "$home.out")" = "Then try:  rasp init" ]
  check "$shell: a new shell finds rasp" finds_rasp "$home" "$shell" "$version"

  before="$(startup_files "$home" "$shell" | xargs cat | cksum)"
  install_into "$home" "$shell"
  check "$shell: a re-run adds nothing" [ "$(startup_files "$home" "$shell" | xargs cat | cksum)" = "$before" ]
  check "$shell: a re-run says the line is there" grep -q "is already on PATH in" "$home.out"

  home="$(new_home "$shell-existing")"
  while IFS= read -r file; do
    mkdir -p "$(dirname "$file")"
    printf 'alias ll="ls -l"' >"$file"
  done < <(startup_files "$home" "$shell")
  install_into "$home" "$shell"
  while IFS= read -r file; do
    check "$shell: keeps an existing ${file#"$home"/}" [ "$(head -n 1 "$file")" = 'alias ll="ls -l"' ]
    check "$shell: appends on a new line to ${file#"$home"/}" [ "$(sed -n 2p "$file")" = "$line" ]
  done < <(startup_files "$home" "$shell")
  check "$shell: a new shell finds rasp with existing files" finds_rasp "$home" "$shell" "$version"

  home="$(new_home "$shell-custom")"
  install_into "$home" "$shell" RASP_INSTALL_DIR="$home/tools/bin"
  custom="$(expected_line "$shell" "$home/tools/bin")"
  check "$shell: RASP_INSTALL_DIR installs there" [ -x "$home/tools/bin/rasp" ]
  check "$shell: RASP_INSTALL_DIR writes that folder" [ "$(lines_matching "$(startup_files "$home" "$shell" | head -n 1)" "$custom")" = 1 ]
  check "$shell: a new shell finds rasp in RASP_INSTALL_DIR" finds_rasp "$home" "$shell" "$version"
done

shell="${shells[0]}"

home="$(new_home opt-out)"
install_into "$home" "$shell" RASP_NO_MODIFY_PATH=1
check "RASP_NO_MODIFY_PATH=1 installs rasp" [ -x "$home/.rasp/bin/rasp" ]
check "RASP_NO_MODIFY_PATH=1 changes no startup file" only_rasp_files "$home"
check "RASP_NO_MODIFY_PATH=1 says so" grep -q "RASP_NO_MODIFY_PATH=1" "$home.out"

home="$(new_home on-path)"
mkdir -p "$home/.rasp/bin"
TEST_PATH="$home/.rasp/bin:$base_path" install_into "$home" "$shell"
check "already on PATH: changes no startup file" only_rasp_files "$home"
check "already on PATH: goes straight to the next step" [ "$(tail -n 2 "$home.out" | head -n 1)" = "Installed $version to ~/.rasp/bin/rasp" ]

if [ "$(id -u)" != 0 ]; then
  home="$(new_home read-only)"
  file="$(startup_files "$home" "$shell" | head -n 1)"
  mkdir -p "$(dirname "$file")"
  printf 'keep\n' >"$file"
  chmod 444 "$file"
  check "read-only startup file: the install still succeeds" install_into "$home" "$shell"
  check "read-only startup file: left as it was" [ "$(cat "$file")" = keep ]
  check "read-only startup file: says so" grep -q "^Could not write ~/${file#"$home"/}; add this line to it yourself:" "$home.out"
fi

for shell in "${shells[@]}"; do
  if [ "$shell" = zsh ]; then
    home="$(new_home zdotdir)"
    install_into "$home" zsh ZDOTDIR="$home/zsh"
    check "zsh: ZDOTDIR gets the line" [ "$(lines_matching "$home/zsh/.zshrc" "$default_line")" = 1 ]
    check "zsh: ZDOTDIR leaves ~/.zshrc alone" [ ! -e "$home/.zshrc" ]
  fi
  if [ "$shell" = bash ] && [ "$os" = Darwin ]; then
    line="$default_line"
    home="$(new_home bash-profile-only)"
    printf 'export EDITOR=vi\n' >"$home/.profile"
    install_into "$home" bash
    check "macOS bash: uses an existing .profile" [ "$(lines_matching "$home/.profile" "$line")" = 1 ]
    check "macOS bash: creates no .bash_profile next to .profile" [ ! -e "$home/.bash_profile" ]
    check "macOS bash: a login shell finds rasp through .profile" finds_rasp "$home" bash "$version"
    home="$(new_home bash-login)"
    printf 'export EDITOR=vi\n' >"$home/.bash_login"
    install_into "$home" bash
    check "macOS bash: uses an existing .bash_login" [ "$(lines_matching "$home/.bash_login" "$line")" = 1 ]
    check "macOS bash: creates no .bash_profile next to .bash_login" [ ! -e "$home/.bash_profile" ]
  fi
  if [ "$shell" = bash ] && [ "$os" != Darwin ]; then
    check "Linux bash: creates no login file" [ ! -e "$work/bash-fresh/.bash_profile" ]
    if [ -f /etc/skel/.profile ] && [ -f /etc/skel/.bashrc ]; then
      home="$(new_home bash-skel)"
      cp /etc/skel/.profile /etc/skel/.bashrc "$home/"
      install_into "$home" bash
      check "Linux bash: a login shell from /etc/skel finds rasp" finds_login_bash "$home" "$version"
    fi
  fi
done

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
