#!/usr/bin/env bash
set -uo pipefail

usage() {
  echo "usage: scripts/release-smoke.sh <dist/rasp-TARGET.tar.xz|.zip>" >&2
  exit 2
}

[ $# -eq 1 ] || usage
archive=$1
[ -f "$archive" ] || {
  echo "release-smoke: no archive at $archive" >&2
  exit 2
}

root=$(cd "$(dirname "$0")/.." && pwd)
version=$(awk -F'"' '/^version = / { print $2; exit }' "$root/Cargo.toml")
fixture="$root/tests/fixtures/release-smoke"
started=$SECONDS

wrap=()
if [[ "$archive" == *x86_64-apple-darwin* && "$(uname -m)" == arm64 ]]; then
  if arch -x86_64 /usr/bin/true 2>/dev/null; then
    wrap=(arch -x86_64)
    echo "running the x86_64 binary under Rosetta on $(uname -m)"
  else
    echo "skipped: x86_64-apple-darwin needs Rosetta on this arm64 runner and arch -x86_64 /usr/bin/true failed"
    exit 0
  fi
fi

work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/project"

case "$archive" in
  *.zip)
    if command -v unzip >/dev/null 2>&1; then
      unzip -q "$archive" -d "$work/bin"
    else
      dest="$work/bin"
      command -v cygpath >/dev/null 2>&1 && dest=$(cygpath -w "$dest")
      7z x -y "-o$dest" "$archive" >/dev/null
    fi
    binary="$work/bin/rasp.exe"
    ;;
  *.tar.xz)
    tar -xJf "$archive" -C "$work/bin"
    binary="$work/bin/rasp"
    ;;
  *) usage ;;
esac
[ -f "$binary" ] || {
  echo "release-smoke: $archive does not contain $(basename "$binary")" >&2
  exit 1
}

cp -R "$fixture/." "$work/project/"
cd "$work/project" || exit 2
git init -q .

export NO_COLOR=1
unset CLAUDECODE AI_AGENT GITHUB_ACTIONS GITHUB_STEP_SUMMARY

fails=0
out="$work/out.txt"

run() {
  ${wrap[@]+"${wrap[@]}"} "$binary" "$@" >"$out" 2>&1
}

expect() {
  local name=$1 want_code=$2 got_code=$3
  shift 3
  local missing=()
  for text in "$@"; do
    grep -qF -- "$text" "$out" || missing+=("$text")
  done
  if [ "$got_code" = "$want_code" ] && [ ${#missing[@]} -eq 0 ]; then
    printf 'ok    %-30s exit %s\n' "$name" "$got_code"
  else
    fails=$((fails + 1))
    printf 'FAIL  %-30s exit %s, wanted %s' "$name" "$got_code" "$want_code"
    [ ${#missing[@]} -eq 0 ] || printf ', missing: %s' "${missing[*]}"
    printf '\n'
    sed 's/^/      | /' "$out"
  fi
}

run --version
expect "--version is $version" 0 $? "rasp $version"

run check
expect "check finds the whitespace" 1 $? "notes.txt" "trailing-whitespace"

run fmt --check
expect "fmt --check lists py and js" 1 $? "util.py" "app.js" "2 files need formatting"

run lint
expect "lint reports oxlint" 0 $? "app.js" "no-unused-vars"

run fmt
expect "fmt writes" 0 $? "formatted 2 files"

run fmt --check
expect "fmt --check is clean after" 0 $? "0 files need formatting"

run files
expect "files lists the project" 0 $? "README.md" "app.js" "notes.txt" "package.json" "util.py"

run loc
expect "loc counts" 0 $? "JavaScript" "Python" "Markdown"

checks=8
if [[ "$archive" == *-linux-musl.* ]]; then
  checks=$((checks + 1))
  readelf -h -r "$binary" >"$out" 2>&1
  expect "starts without relocating" 0 $? "EXEC (Executable file)" "There are no relocations in this file."
fi

echo "release smoke: $((checks - fails)) of $checks passed in $((SECONDS - started))s"
[ "$fails" -eq 0 ]
