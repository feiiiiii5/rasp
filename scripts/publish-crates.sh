#!/usr/bin/env bash
set -euo pipefail

: "${CARGO_REGISTRY_TOKEN:?set CARGO_REGISTRY_TOKEN}"
root="$(cd "$(dirname "$0")/.." && pwd)"
api="${RASP_CRATES_API:-https://crates.io/api/v1/crates}"
attempts="${RASP_PUBLISH_ATTEMPTS:-8}"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT

crates=(
  rasp-grep rasp-markup-fmt rasp-oxc-macros rasp-oxc-config rasp-oxc-linter
  rasp-oxc-language-server rasp-oxlint rasp-oxc-formatter-core rasp-oxc-formatter-css
  rasp-oxc-formatter-graphql rasp-oxc-formatter-htmlish rasp-oxc-formatter-json
  rasp-oxc-formatter-markdown rasp-oxc-formatter-toml rasp-oxc-formatter-yaml
  rasp-oxc-formatter rasp-cli
)

manifest() {
  if [ "$1" = rasp-cli ]; then
    printf '%s' "$root/Cargo.toml"
  else
    printf '%s' "$root/crates/$1/Cargo.toml"
  fi
}

version_of() {
  sed -n '/^\[package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$(manifest "$1")" | head -n 1
}

published() {
  local status
  status="$(curl -s -o /dev/null -w '%{http_code}' -A rasp-release "$api/$1/$2")"
  [ "$status" = 200 ]
}

wait_seconds() {
  local after target now
  after="$(sed -n 's/.*[Tt]ry again after \(.* GMT\).*/\1/p' "$log" | head -n 1)"
  if [ -n "$after" ] && target="$(date -u -d "$after" +%s 2>/dev/null)"; then
    now="$(date -u +%s)"
    local wait=$((target - now + 15))
    if [ "$wait" -lt 15 ]; then wait=15; fi
    if [ "$wait" -gt 3600 ]; then wait=3600; fi
    printf '%s' "$wait"
  else
    printf '600'
  fi
}

publish() {
  local crate="$1" version="$2" attempt wait
  for ((attempt = 1; attempt <= attempts; attempt++)); do
    if published "$crate" "$version"; then
      echo "publish-crates: $crate $version is on crates.io"
      return 0
    fi
    if cargo publish --locked -p "$crate" 2>&1 | tee "$log"; then
      echo "publish-crates: published $crate $version"
      if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
        echo "crates.io: published $crate $version" >>"$GITHUB_STEP_SUMMARY"
      fi
      return 0
    fi
    if ! grep -qE '429|Too Many Requests' "$log"; then
      echo "publish-crates: $crate failed for a reason other than the rate limit" >&2
      return 1
    fi
    wait="$(wait_seconds)"
    echo "::notice::crates.io rate limit on $crate $version (attempt $attempt of $attempts), waiting ${wait}s"
    sleep "$wait"
  done
  echo "::error::crates.io still rate limits $crate after $attempts attempts; rerun this job later, published crates are skipped" >&2
  return 1
}

for crate in "${crates[@]}"; do
  publish "$crate" "$(version_of "$crate")"
done
