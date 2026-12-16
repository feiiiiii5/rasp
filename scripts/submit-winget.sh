#!/usr/bin/env bash
set -euo pipefail

tag="${1:?usage: scripts/submit-winget.sh <tag> [--dry-run]}"
mode="${2:-}"
source_repo=pulkitxm/rasp
fork=pulkitxm/winget-pkgs
upstream=microsoft/winget-pkgs
id=Pulkitxm.Rasp
version="${tag#v}"
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "submit-winget: not a stable release tag: $tag" >&2
  exit 1
fi
manifest_path="manifests/p/Pulkitxm/Rasp/$version"
branch="pulkitxm-rasp-$version"
dry=()
if [ "$mode" = --dry-run ]; then
  dry=(--dry-run)
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$source_repo" --dir "$work" --pattern SHA256SUMS --pattern rasp-winget-manifests.zip
(cd "$work" && grep ' rasp-winget-manifests.zip$' SHA256SUMS | sha256sum -c - >/dev/null)
mkdir "$work/manifests"
unzip -q "$work/rasp-winget-manifests.zip" -d "$work/manifests"
for file in "$id.installer.yaml" "$id.locale.en-US.yaml" "$id.yaml"; do
  grep -Fxq "PackageVersion: \"$version\"" "$work/manifests/$file"
done

git clone --quiet --depth=1 --filter=blob:none --sparse "https://github.com/$upstream.git" "$work/repository"
cd "$work/repository"
git sparse-checkout set manifests/p/Pulkitxm/Rasp
if [ -d "$manifest_path" ]; then
  echo "submit-winget: WinGet already has $id $version"
  exit 0
fi
kind="New version"
if [ ! -d manifests/p/Pulkitxm/Rasp ]; then
  kind="New package"
fi
title="$kind: $id version $version"
body="Rasp $version from https://github.com/$source_repo/releases/tag/$tag, a portable x64 executable checked against the release's SHA256SUMS."
pending="$(gh pr list --repo "$upstream" --author pulkitxm --state open --search "$id in:title" --json number,headRefName,title \
  --jq '[.[] | select(.headRefName | startswith("pulkitxm-rasp-"))][0] // empty | "\(.number) \(.headRefName) \(.title | capture("version (?<v>[0-9.]+)$").v)"')"
if [ -n "$pending" ]; then
  read -r number head previous <<<"$pending"
  if [ "$previous" = "$version" ]; then
    echo "submit-winget: already submitted as https://github.com/$upstream/pull/$number"
    exit 0
  fi
  git fetch --quiet --depth=1 "https://github.com/$fork.git" "$head"
  git switch --quiet -c "$head" FETCH_HEAD
  git rm -rq "manifests/p/Pulkitxm/Rasp/$previous"
  mkdir -p "$manifest_path"
  cp "$work"/manifests/*.yaml "$manifest_path/"
  git add "$manifest_path"
  pukbot commit create --repo "$fork" --branch "$head" --message "$title" --json ${dry[@]+"${dry[@]}"}
  pukbot pr edit "$number" --repo "$upstream" --title "$title" --body "$body" --json ${dry[@]+"${dry[@]}"}
  echo "submit-winget: moved https://github.com/$upstream/pull/$number from $previous to $version"
  exit 0
fi

if [ "$mode" != --dry-run ]; then
  gh api -X POST "repos/$fork/merge-upstream" -f branch=master --jq .message
fi
if ! git ls-remote --exit-code "https://github.com/$fork.git" "refs/heads/$branch" >/dev/null; then
  pukbot ref create "refs/heads/$branch" --repo "$fork" --sha "$(git rev-parse HEAD)" --json ${dry[@]+"${dry[@]}"}
fi
git switch --quiet -c "$branch"
mkdir -p "$manifest_path"
cp "$work"/manifests/*.yaml "$manifest_path/"
git add "$manifest_path"
pukbot commit create --repo "$fork" --branch "$branch" --message "$title" --json ${dry[@]+"${dry[@]}"}
pukbot pr create --repo "$upstream" --head "pulkitxm:$branch" --base master --title "$title" --body "$body" --json ${dry[@]+"${dry[@]}"}
