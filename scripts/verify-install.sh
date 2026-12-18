#!/usr/bin/env bash
set -o pipefail

usage() {
  echo "usage: scripts/verify-install.sh <version> [--quick]" >&2
  exit 2
}

[ $# -ge 1 ] || usage
version=${1#v}
tag="v$version"
quick=0
case "${2:-}" in
  "") ;;
  --quick) quick=1 ;;
  *) usage ;;
esac

repo=pulkitxm/rasp
ua=rasp-install-check
base="https://github.com/$repo/releases/download/$tag"
work=$(mktemp -d "${TMPDIR:-/tmp}/rasp-verify.XXXXXX") || exit 2
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/assets"
fails=0
released=0
oks=0
absent=0

row() {
  printf '%-26s %-8s %s\n' "$1" "$2" "$3"
  case $2 in
    FAIL) fails=$((fails + 1)) ;;
    ok) oks=$((oks + 1)) ;;
    absent) absent=$((absent + 1)) ;;
  esac
}

fetch() {
  local url=$1 out=$2
  shift 2
  curl -sSL --retry 2 --connect-timeout 15 --max-time 300 -A "$ua" -o "$out" -w '%{http_code}' "$@" "$url" 2>/dev/null || true
}

file_at() {
  fetch "https://api.github.com/repos/$1/contents/$2?ref=$3" "$4" -H "Accept: application/vnd.github.raw"
}

sha() {
  if command -v sha256sum > /dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi | awk '{ print $1 }'
}

py() {
  python3 -I -c "$@"
}

expected_sha() {
  awk -v n="$1" '$2 == n || $2 == "*" n { print $1 }' "$work/SHA256SUMS" 2> /dev/null
}

asset() {
  local name=$1 file="$work/assets/$1"
  [ -f "$file" ] && return 0
  [ "$(fetch "$base/$name" "$file")" = 200 ] || {
    rm -f "$file"
    return 1
  }
  [ "$(sha "$file")" = "$(expected_sha "$name")" ] || {
    rm -f "$file"
    return 2
  }
}

manifest() {
  py '
import re, sys
text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
sums = {}
for line in open(sys.argv[2]):
    parts = line.split()
    if len(parts) == 2:
        sums[parts[1].lstrip("*")] = parts[0].lower()
version, repo = sys.argv[3], sys.argv[4]
text = text.replace("${pkgver}", version).replace("$pkgver", version)
link = re.compile(r"https://github\.com/" + re.escape(repo) + r"/releases/download/([^/\s\"\x27]+)/([^\s\"\x27)]+)")
digest = re.compile(r"(?<![0-9A-Fa-f])[0-9A-Fa-f]{64}(?![0-9A-Fa-f])")
pairs = []
if "sha256sums_" in text:
    sources = dict(re.findall(r"source_(\w+)=\(\"?[^\"]*?::?(https://[^\s\"\x27)]+)", text))
    digests = dict(re.findall(r"sha256sums_(\w+)=\(\x27?([0-9a-fA-F]{64})", text))
    pairs = [(sources[arch], digests.get(arch)) for arch in sources]
else:
    for match in link.finditer(text):
        if "$" in match.group(1):
            continue
        after = digest.search(text, match.end())
        pairs.append((match.group(0), after.group(0) if after else None))
problems = []
if not pairs:
    problems.append("no release download links")
for url, found in pairs:
    match = link.match(url)
    if not match:
        problems.append(f"unexpected link {url}")
        continue
    release, name = match.groups()
    if release != f"v{version}":
        problems.append(f"{name} points at {release}")
    elif name not in sums:
        problems.append(f"{name} is not in SHA256SUMS")
    elif (found or "").lower() != sums[name]:
        problems.append(f"{name} sha256 does not match SHA256SUMS")
print("; ".join(problems) if problems else f"{len(pairs)} " + ("link matches" if len(pairs) == 1 else "links match") + " SHA256SUMS")
sys.exit(1 if problems else 0)
' "$1" "$work/SHA256SUMS" "$version" "$repo"
}

check_manifest() {
  local label=$1 file=$2 result
  [ -s "$work/SHA256SUMS" ] || {
    row "$label" FAIL "no SHA256SUMS for $tag to compare against"
    return
  }
  if result=$(manifest "$file"); then row "$label" ok "$result"; else row "$label" FAIL "$result"; fi
}

host=""
npm_platform=""
wheel=""
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) host=aarch64-apple-darwin npm_platform=darwin-arm64 wheel=macosx_11_0_arm64 ;;
  Darwin-x86_64) host=x86_64-apple-darwin npm_platform=darwin-x64 wheel=macosx_10_12_x86_64 ;;
  Linux-x86_64) host=x86_64-unknown-linux-musl npm_platform=linux-x64 wheel=musllinux_1_1_x86_64 ;;
  Linux-aarch64 | Linux-arm64) host=aarch64-unknown-linux-musl npm_platform=linux-arm64 wheel=musllinux_1_1_aarch64 ;;
esac

archives="rasp-aarch64-apple-darwin.tar.xz rasp-x86_64-apple-darwin.tar.xz rasp-aarch64-unknown-linux-musl.tar.xz rasp-x86_64-unknown-linux-musl.tar.xz rasp-x86_64-pc-windows-msvc.zip"
packages="rasp-aarch64.deb rasp-x86_64.deb rasp-aarch64.rpm rasp-x86_64.rpm rasp-aarch64.apk rasp-x86_64.apk rasp-aarch64.pkg.tar.zst rasp-x86_64.pkg.tar.zst"
manifests="rasp.rb rasp.json rasp-bin.PKGBUILD rasp-chocolatey.zip rasp-winget-manifests.zip"

echo "rasp $version: install channels"
printf '%-26s %-8s %s\n' channel status detail

code=$(fetch "https://api.github.com/repos/$repo/releases/tags/$tag" "$work/release.json")
if [ "$code" != 200 ]; then
  row release FAIL "no GitHub release $tag (HTTP $code)"
else
  released=1
  missing=$(py '
import json, sys
names = {a["name"] for a in json.load(open(sys.argv[1]))["assets"]}
print(" ".join(n for n in sys.argv[2].split() if n not in names))
' "$work/release.json" "$archives $packages $manifests SHA256SUMS")
  if [ "$(fetch "$base/SHA256SUMS" "$work/SHA256SUMS")" != 200 ]; then
    row release FAIL "SHA256SUMS is missing"
  elif [ -n "$missing" ]; then
    row release FAIL "missing assets: $missing"
  else
    unlisted=""
    for name in $archives $packages $manifests; do
      [ -n "$(expected_sha "$name")" ] || unlisted="$unlisted $name"
    done
    if [ -n "$unlisted" ]; then
      row release FAIL "not in SHA256SUMS:$unlisted"
    elif [ $quick = 1 ]; then
      row release ok "all 18 assets and SHA256SUMS present"
    else
      bad=""
      for name in $archives $packages $manifests; do asset "$name" || bad="$bad $name"; done
      if [ -n "$bad" ]; then row release FAIL "checksum mismatch or download failure:$bad"; else row release ok "all 18 assets match SHA256SUMS"; fi
    fi
  fi
  latest=$(fetch "https://api.github.com/repos/$repo/releases/latest" "$work/latest.json")
  if [ "$latest" = 200 ]; then
    latest_tag=$(py 'import json, sys; print(json.load(open(sys.argv[1]))["tag_name"])' "$work/latest.json")
    if [ "$latest_tag" = "$tag" ]; then row latest ok "releases/latest is $tag"; else row latest WARN "releases/latest is $latest_tag, so install.sh and install.ps1 without RASP_VERSION install that"; fi
  fi
fi

host_sha=""
if [ $released = 0 ]; then
  row binary skip "no release"
elif [ -z "$host" ]; then
  row binary skip "no release binary for $(uname -s) $(uname -m)"
elif asset "rasp-$host.tar.xz"; then
  mkdir -p "$work/host"
  tar -xJf "$work/assets/rasp-$host.tar.xz" -C "$work/host"
  host_sha=$(sha "$work/host/rasp")
  got=$("$work/host/rasp" --version 2> /dev/null)
  if [ "$got" = "rasp $version" ]; then row binary ok "rasp-$host.tar.xz runs and prints '$got'"; else row binary FAIL "rasp-$host.tar.xz prints '$got'"; fi
else
  row binary FAIL "rasp-$host.tar.xz did not download or match SHA256SUMS"
fi

musl_sha() {
  local arch=$1 dir="$work/musl-$1"
  [ -f "$dir/rasp" ] || {
    asset "rasp-$arch-unknown-linux-musl.tar.xz" || return 1
    mkdir -p "$dir"
    tar -xJf "$work/assets/rasp-$arch-unknown-linux-musl.tar.xz" -C "$dir"
  }
  sha "$dir/rasp"
}

if [ $quick = 1 ]; then
  row packages skip "--quick"
elif ! tar --version 2> /dev/null | grep -q bsdtar && ! command -v bsdtar > /dev/null 2>&1; then
  row packages skip "needs bsdtar to read rpm and apk"
else
  tar_cmd=$(command -v bsdtar || command -v tar)
  problems=""
  for arch in aarch64 x86_64; do
    want=$(musl_sha "$arch") || {
      problems="$problems $arch musl archive missing;"
      continue
    }
    for kind in deb rpm apk pkg.tar.zst; do
      file="$work/assets/rasp-$arch.$kind"
      [ -f "$file" ] || {
        problems="$problems rasp-$arch.$kind missing;"
        continue
      }
      if [ $kind = deb ]; then
        data=$(ar t "$file" | grep '^data\.tar')
        got=$(ar p "$file" "$data" | "$tar_cmd" -xOf - ./usr/bin/rasp | sha)
        pkgver=$(ar p "$file" "$(ar t "$file" | grep '^control\.tar')" | "$tar_cmd" -xOf - ./control | sed -n 's/^Version: //p')
      else
        member=$("$tar_cmd" -tf "$file" 2> /dev/null | grep -m1 'usr/bin/rasp$')
        got=$("$tar_cmd" -xOf "$file" "$member" | sha)
        pkgver=$("$tar_cmd" -xOf "$file" .PKGINFO 2> /dev/null | sed -n 's/^pkgver = //p')
      fi
      [ "$got" = "$want" ] || problems="$problems rasp-$arch.$kind has another binary;"
      case "$pkgver" in
        "" | "$version"-*) ;;
        *) problems="$problems rasp-$arch.$kind is version $pkgver;" ;;
      esac
    done
  done
  if [ -n "$problems" ]; then row packages FAIL "$problems"; else row packages ok "deb, rpm, apk and pkg.tar.zst carry the musl binaries, versions $version"; fi
fi

if [ -f "$work/SHA256SUMS" ]; then
  for name in rasp.rb rasp.json rasp-bin.PKGBUILD; do
    if asset "$name"; then check_manifest "asset $name" "$work/assets/$name"; else row "asset $name" FAIL "missing or not in SHA256SUMS"; fi
  done
  for name in rasp-chocolatey.zip rasp-winget-manifests.zip; do
    if asset "$name"; then
      mkdir -p "$work/unzip-$name"
      unzip -o -q "$work/assets/$name" -d "$work/unzip-$name"
      cat "$work/unzip-$name"/*.yaml "$work/unzip-$name"/tools/*.ps1 > "$work/$name.txt" 2> /dev/null
      check_manifest "asset ${name%.zip}" "$work/$name.txt"
    else
      row "asset ${name%.zip}" FAIL "missing or not in SHA256SUMS"
    fi
  done
fi

if [ -z "$host" ]; then
  row install.sh skip "not supported on this OS"
elif [ "$(fetch https://rasp.pulkit.page/install.sh "$work/install.sh")" != 200 ]; then
  row install.sh FAIL "https://rasp.pulkit.page/install.sh is not served"
else
  if RASP_INSTALL_DIR="$work/sh" RASP_VERSION="$tag" sh "$work/install.sh" > "$work/install.log" 2>&1; then
    got=$("$work/sh/rasp" --version 2> /dev/null)
    if [ "$got" = "rasp $version" ]; then row install.sh ok "RASP_VERSION=$tag installs '$got' into a temp dir"; else row install.sh FAIL "installed '$got'"; fi
  else
    row install.sh FAIL "$(tail -1 "$work/install.log")"
  fi
  [ "$(file_at "$repo" install.sh "$tag" "$work/install.sh.tag")" = 200 ] && ! cmp -s "$work/install.sh" "$work/install.sh.tag" \
    && row install.sh WARN "the served script differs from install.sh at $tag"
fi

if [ "$(fetch https://rasp.pulkit.page/install.ps1 "$work/install.ps1")" != 200 ]; then
  row install.ps1 FAIL "https://rasp.pulkit.page/install.ps1 is not served"
elif grep -q "rasp-x86_64-pc-windows-msvc.zip" "$work/install.ps1" && grep -q SHA256SUMS "$work/install.ps1" && [ -n "$(expected_sha rasp-x86_64-pc-windows-msvc.zip)" ]; then
  row install.ps1 ok "served; downloads rasp-x86_64-pc-windows-msvc.zip, which $tag has in SHA256SUMS (read, not run)"
else
  row install.ps1 FAIL "the served script and the release assets disagree"
fi

if [ "$(file_at pulkitxm/homebrew-tap Formula/rasp.rb main "$work/tap.rb")" = 200 ]; then
  check_manifest homebrew "$work/tap.rb"
else
  row homebrew FAIL "pulkitxm/homebrew-tap has no Formula/rasp.rb"
fi

if [ "$(file_at pulkitxm/scoop-bucket bucket/rasp.json main "$work/scoop.json")" = 200 ]; then
  check_manifest scoop "$work/scoop.json"
else
  row scoop FAIL "pulkitxm/scoop-bucket has no bucket/rasp.json"
fi

winget_path="manifests/p/Pulkitxm/Rasp/$version"
code=$(file_at microsoft/winget-pkgs "$winget_path/Pulkitxm.Rasp.installer.yaml" master "$work/winget.yaml")
if [ "$code" = 200 ]; then
  check_manifest winget "$work/winget.yaml"
else
  fetch "https://api.github.com/search/issues?q=repo:microsoft/winget-pkgs+is:pr+is:open+in:title+%22Pulkitxm.Rasp%22+%22$version%22" "$work/winget-prs.json" > /dev/null
  pending=$(py 'import json, sys; d = json.load(open(sys.argv[1])); print(" ".join("#%d" % i["number"] for i in d.get("items", [])))' "$work/winget-prs.json" 2> /dev/null)
  if [ -n "$pending" ]; then row winget pending "not merged yet, open PR $pending on microsoft/winget-pkgs"; else row winget absent "no $winget_path and no open PR"; fi
fi

code=$(fetch "https://community.chocolatey.org/api/v2/Packages(Id='rasp',Version='$version')" "$work/choco.xml")
if [ "$code" = 200 ]; then
  status=$(sed -n 's/.*<d:PackageStatus>\([^<]*\)<.*/\1/p' "$work/choco.xml" | head -1)
  row chocolatey ok "rasp $version is on community.chocolatey.org (${status:-status unknown})"
else
  row chocolatey absent "no rasp $version on community.chocolatey.org; the first push waits in moderation (HTTP $code)"
fi

fetch "https://aur.archlinux.org/rpc/v5/info?arg[]=rasp-bin" "$work/aur.json" > /dev/null
aur=$(py 'import json, sys; r = json.load(open(sys.argv[1]))["results"]; print(r[0]["Version"] if r else "")' "$work/aur.json" 2> /dev/null)
case "$aur" in
  "") row aur absent "no rasp-bin package on the AUR" ;;
  "$version"-*)
    if [ "$(fetch "https://aur.archlinux.org/cgit/aur.git/plain/PKGBUILD?h=rasp-bin" "$work/aur.PKGBUILD")" = 200 ]; then check_manifest aur "$work/aur.PKGBUILD"; else row aur FAIL "rasp-bin $aur is listed but its PKGBUILD did not download"; fi
    ;;
  *) row aur FAIL "rasp-bin is at $aur" ;;
esac

code=$(fetch https://api.snapcraft.io/v2/snaps/info/rasp "$work/snap.json" -H "Snap-Device-Series: 16")
if [ "$code" = 200 ]; then
  snap=$(py '
import json, sys
found = sorted({(c["channel"]["architecture"], c["version"]) for c in json.load(open(sys.argv[1]))["channel-map"] if c["channel"]["name"] == "stable"})
print(("ok " if found and all(v == sys.argv[2] for _, v in found) else "FAIL ") + (" ".join(f"{a}={v}" for a, v in found) or "nothing"))
' "$work/snap.json" "$version")
  row snap "${snap%% *}" "stable: ${snap#* }"
else
  row snap absent "no snap named rasp (HTTP $code)"
fi

token=$(curl -sS --connect-timeout 15 --max-time 60 -A "$ua" "https://ghcr.io/token?scope=repository:pulkitxm/rasp:pull" 2> /dev/null | py 'import json, sys; print(json.load(sys.stdin).get("token", ""))' 2> /dev/null)
accept="application/vnd.oci.image.index.v1+json,application/vnd.docker.distribution.manifest.list.v2+json,application/vnd.oci.image.manifest.v1+json"
ghcr_digest() {
  curl -sSI --connect-timeout 15 --max-time 60 -A "$ua" -H "Authorization: Bearer $token" -H "Accept: $accept" "https://ghcr.io/v2/pulkitxm/rasp/manifests/$1" 2> /dev/null \
    | awk 'tolower($1) == "docker-content-digest:" { print $2 }' | tr -d '\r'
}
if [ -z "$token" ]; then
  row ghcr absent "no public package ghcr.io/pulkitxm/rasp"
else
  pinned=$(ghcr_digest "$version")
  if [ -z "$pinned" ]; then
    row ghcr absent "no tag $version on ghcr.io/pulkitxm/rasp"
  elif [ "$pinned" = "$(ghcr_digest latest)" ]; then
    row ghcr ok "ghcr.io/pulkitxm/rasp:$version is also :latest"
  else
    row ghcr ok "ghcr.io/pulkitxm/rasp:$version exists; :latest is another image"
  fi
fi

if [ "$(fetch "https://hub.docker.com/v2/repositories/pulkitxm/rasp/tags/$version" "$work/hub.json")" = 200 ]; then
  row dockerhub ok "docker.io/pulkitxm/rasp:$version exists"
else
  row dockerhub absent "no tag $version on docker.io/pulkitxm/rasp"
fi

code=$(fetch "https://registry.npmjs.org/@pulkitxm%2frasp/$version" "$work/npm.json")
if [ "$code" != 200 ]; then
  row npm absent "no @pulkitxm/rasp@$version (HTTP $code)"
else
  problems=$(py '
import json, sys
deps = json.load(open(sys.argv[1])).get("optionalDependencies", {})
want = ["darwin-arm64", "darwin-x64", "linux-arm64", "linux-x64", "win32-x64"]
bad = [p for p in want if deps.get(f"@pulkitxm/rasp-{p}") != sys.argv[2]]
print(" ".join(bad))
' "$work/npm.json" "$version")
  for platform in darwin-arm64 darwin-x64 linux-arm64 linux-x64 win32-x64; do
    [ "$(fetch "https://registry.npmjs.org/@pulkitxm%2frasp-$platform/$version" "$work/npm-$platform.json")" = 200 ] || problems="$problems rasp-$platform missing"
  done
  if [ -z "$problems" ] && [ $quick = 0 ] && [ -n "$npm_platform" ] && [ -n "$host_sha" ]; then
    url=$(py 'import json, sys; print(json.load(open(sys.argv[1]))["dist"]["tarball"])' "$work/npm-$npm_platform.json")
    fetch "$url" "$work/npm.tgz" > /dev/null
    mkdir -p "$work/npm"
    tar -xzf "$work/npm.tgz" -C "$work/npm"
    found=$(find "$work/npm" -type f -name rasp | head -1)
    [ -n "$found" ] && [ "$(sha "$found")" = "$host_sha" ] || problems="$problems rasp-$npm_platform binary differs from the release"
  fi
  if [ -n "$problems" ]; then row npm FAIL "$problems"; else row npm ok "@pulkitxm/rasp $version and 5 platform packages$([ $quick = 0 ] && [ -n "$npm_platform" ] && echo ", $npm_platform binary matches the release")"; fi
fi

code=$(fetch "https://pypi.org/pypi/rasp-cli/$version/json" "$work/pypi.json")
if [ "$code" != 200 ]; then
  row pypi absent "no rasp-cli $version (HTTP $code)"
else
  wheels=$(py 'import json, sys; print(len([u for u in json.load(open(sys.argv[1]))["urls"] if u["filename"].endswith(".whl")]))' "$work/pypi.json")
  problems=""
  [ "$wheels" = 5 ] || problems="$wheels wheels, expected 5"
  if [ -z "$problems" ] && [ $quick = 0 ] && [ -n "$wheel" ] && [ -n "$host_sha" ]; then
    read -r wheel_url wheel_sha < <(py '
import json, sys
for u in json.load(open(sys.argv[1]))["urls"]:
    if sys.argv[2] in u["filename"]:
        print(u["url"], u["digests"]["sha256"])
        break
' "$work/pypi.json" "$wheel")
    if [ -n "${wheel_url:-}" ] && [ "$(fetch "$wheel_url" "$work/host.whl")" = 200 ] && [ "$(sha "$work/host.whl")" = "$wheel_sha" ]; then
      mkdir -p "$work/whl"
      unzip -o -q "$work/host.whl" -d "$work/whl"
      found=$(find "$work/whl" -type f -name rasp | head -1)
      [ -n "$found" ] && [ "$(sha "$found")" = "$host_sha" ] || problems="the $wheel wheel has another binary"
    else
      problems="the $wheel wheel is missing or does not match its digest"
    fi
  fi
  if [ -n "$problems" ]; then row pypi FAIL "$problems"; else row pypi ok "rasp-cli $version with 5 wheels$([ $quick = 0 ] && [ -n "$wheel" ] && echo ", $wheel binary matches the release")"; fi
fi

code=$(fetch "https://crates.io/api/v1/crates/rasp-cli/$version" "$work/crate.json")
if [ "$code" = 200 ]; then
  row crates.io ok "rasp-cli $version is published"
else
  row crates.io absent "no rasp-cli $version (HTTP $code)"
fi

if [ "$(file_at "$repo" action.yml "$tag" "$work/action.yml")" != 200 ]; then
  row action FAIL "$tag has no action.yml, so pulkitxm/rasp@$tag cannot run"
else
  missing=""
  for target in $(grep -oE '(aarch64|x86_64)-(apple-darwin|unknown-linux-musl|pc-windows-msvc)' "$work/action.yml" | sort -u); do
    [ -n "$(expected_sha "rasp-$target.tar.xz")$(expected_sha "rasp-$target.zip")" ] || missing="$missing $target"
  done
  if [ -n "$missing" ]; then row action FAIL "no release archive for:$missing"; else row action ok "action.yml at $tag downloads archives that $tag has"; fi
  if [ "$(file_at "$repo" .github/workflows/rasp.yml "$tag" "$work/reusable.yml")" = 200 ]; then
    pin=$(grep -oE 'uses: pulkitxm/rasp@[^ ]+' "$work/reusable.yml" | head -1)
    case "$pin" in
      *"@$tag") row reusable ok "rasp.yml at $tag uses pulkitxm/rasp@$tag" ;;
      *) row reusable WARN "rasp.yml at $tag has '${pin:-no pin}', not @$tag" ;;
    esac
  fi
fi

if [ "$(file_at "$repo" Cargo.toml "$tag" "$work/Cargo.toml")" = 200 ]; then
  cargo_version=$(sed -n '/^\[package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$work/Cargo.toml" | head -1)
  if [ "$cargo_version" != "$version" ]; then
    row nix FAIL "Cargo.toml at $tag says $cargo_version"
  elif command -v nix > /dev/null 2>&1; then
    got=$(nix eval --raw "github:$repo/$tag#default.version" 2> /dev/null || nix eval --raw "github:$repo/$tag#packages.$(nix eval --impure --raw --expr builtins.currentSystem).default.version" 2> /dev/null)
    if [ "$got" = "$version" ]; then row nix ok "the flake at $tag evaluates to $got"; else row nix FAIL "the flake at $tag evaluates to '${got:-an error}'"; fi
  elif [ "$(file_at "$repo" flake.nix "$tag" "$work/flake.nix")" = 200 ]; then
    row nix ok "flake.nix at $tag builds Cargo.toml version $version (nix not installed, not evaluated)"
  else
    row nix absent "$tag has no flake.nix"
  fi
else
  row nix FAIL "$tag has no Cargo.toml"
fi

echo "$oks ok, $fails failed, $absent not published"
[ $fails = 0 ]
