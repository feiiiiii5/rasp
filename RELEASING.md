# Releasing rasp

The release checklist, in the order it is done. `X.Y.Z` is the new version; every command runs from the repository root.

## 1. Bump the version

```sh
scripts/bump-version.sh X.Y.Z
```

This sets the version in `Cargo.toml` (`[package]` and `[workspace.package]`, which every crate under `crates/` inherits, plus the `=X.Y.Z` pin on every dependency between them), the entries for `rasp-cli` and those crates in `Cargo.lock`, `npm/rasp/package.json` (the package and its five `@pulkitxm/rasp-*` platform packages) and `plugin/.claude-plugin/plugin.json`, then runs `scripts/check-version.sh X.Y.Z`. CI runs the same check on every pull request ("Versions match"), and the Release workflow refuses a tag that does not match all of these files. Every crate is published with the release's version, so crates.io never holds an older build of a crate under the version a new `rasp-cli` asks for. While the version in `Cargo.toml` is not on crates.io yet, CI also runs `cargo package --workspace` ("Crates package for crates.io"), which builds each crate from its packaged sources against crates.io plus the crates packaged with it, the way `cargo publish` verifies them.

## 2. Open and merge the release PR

Stage the changed files, commit them as `Release X.Y.Z` and open a PR with the same title. Merge it once it is green (squash).

## 3. Wait for CI on the merge commit

Wait until the CI workflow passes on `main` for the squash commit before tagging. Do not merge anything else in the meantime: CI on `main` cancels the run in progress when a newer commit lands, so the release commit would never get a finished run.

## 4. Tag the merge commit

Create a lightweight tag (no message) on the full SHA of that commit through Pukbot:

```sh
pukbot tag create --repo pulkitxm/rasp --target <full-sha> vX.Y.Z --json
```

The tag starts the Release workflow (`.github/workflows/release.yml`).

## 5. What the Release workflow publishes

| Job                       | Publishes                                                                                                                                                                                                               |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Tag matches every version | Nothing; fails the release if `scripts/check-version.sh vX.Y.Z` fails                                                                                                                                                   |
| build                     | Release binaries for macOS (arm64, x86_64), Linux musl (arm64, x86_64) and Windows (x86_64)                                                                                                                             |
| gate                      | Nothing; checks the Linux build on the pinned repos in `eval/gate.toml` and stops the release on a new failure                                                                                                          |
| Publish GitHub release    | The GitHub release with the five archives and `SHA256SUMS`                                                                                                                                                              |
| Packages and manifests    | Signed `.deb`, `.rpm`, `.apk` and `.pkg.tar.zst` (with `.sig`) for both architectures, plus `rasp.rb`, `rasp.json`, `rasp-bin.PKGBUILD`, `rasp-chocolatey.zip` and `rasp-winget-manifests.zip`, attached to the release |
| crates.io                 | Every crate under `crates/`, in dependency order, then `rasp-cli`; a version already on crates.io is skipped                                                                                                            |
| npm                       | `@pulkitxm/rasp` and the five platform packages                                                                                                                                                                         |
| PyPI                      | `rasp-cli` wheels for the five platforms                                                                                                                                                                                |
| Container image           | `ghcr.io/pulkitxm/rasp:X.Y.Z` and `:latest`, and the same on Docker Hub when `DOCKERHUB_TOKEN` is set                                                                                                                   |
| WinGet                    | Opens a PR on microsoft/winget-pkgs, or moves the open one to the new version                                                                                                                                           |
| Chocolatey                | Pushes the package for moderation                                                                                                                                                                                       |
| Snap (amd64, arm64)       | Uploads to the Snap Store's stable channel                                                                                                                                                                              |
| AUR                       | Pushes `rasp-bin`                                                                                                                                                                                                       |
| Launchpad PPA             | Uploads signed source packages to `ppa:pulkitxm/rasp`                                                                                                                                                                   |

The gate runs every read-only command and `rasp fmt` twice on about 40 small public repositories, then compares the findings of `rasp check`, `rasp lint` and `rasp spell` with the last release. A panic, timeout, leftover process, tool failure, output that changes between runs, file that a second `rasp fmt` changes or finding the last release had fails it. If the change is intended or already has an issue, add a `[[known]]` entry with the issue or pull request number to `eval/gate.toml` on `main` (without `repo` it covers every repo), then move the tag to that commit: nothing is published before the gate passes. The Stability gate workflow (`.github/workflows/gate.yml`) runs the same check on `main` every week and can be started by hand, so run it before tagging:

```sh
gh workflow run gate.yml -R pulkitxm/rasp
```

The WinGet, Chocolatey, Snap, AUR and PPA jobs skip with a notice when their secret is not set. When the workflow is done, check that the release has all its assets and that `releases/latest` is the new tag.

## 6. Follow-up pin PR

Once the release assets exist, open a PR that points CI and the reusable workflow at the new release: in `.github/workflows/ci.yml` the "The action installs a verified release" step (`version: vX.Y.Z`) and the `test "$INSTALLED" = X.Y.Z` line after it, and in `.github/workflows/rasp.yml` the `uses: pulkitxm/rasp@vX.Y.Z` line. The tag itself keeps the previous pin; callers pass `version`.

## 7. Homebrew tap and Scoop bucket

Until a token that can write to them exists (`TAP_TOKEN`), update both by hand from the release's assets:

- `rasp.rb` becomes `Formula/rasp.rb` in pulkitxm/homebrew-tap, committed as `Update the Rasp formula to X.Y.Z`.
- `rasp.json` becomes `bucket/rasp.json` in pulkitxm/scoop-bucket, committed as `rasp: update to X.Y.Z`.

Both repositories also have an `update.yml` workflow on a schedule, but GitHub runs it only every few hours.

## 8. Deploy the site

The site carries the signed apt, rpm, apk and pacman repositories, built from the latest release. Only a `site.yml` run that started after the Release workflow finished picks up the new version: the run for the release commit itself starts before the tag exists. The domain is served by the Cloudflare Worker `rasp-site`, so deploy the `github-pages` artifact of such a run (for example the one for the pin PR's merge commit) to the Worker with `wrangler deploy`. `site.yml`'s own GitHub Pages deploy does not change what the domain serves.

Check that the repositories serve the new version:

```sh
curl -s https://rasp.pulkit.page/apt/dists/stable/main/binary-amd64/Packages | grep '^Version'
```

## 9. Verify every channel

```sh
scripts/verify-install.sh X.Y.Z
```

It checks the release assets against `SHA256SUMS`, the packages' binaries, the manifests, `install.sh` and `install.ps1`, the Homebrew tap, the Scoop bucket, WinGet, Chocolatey, the AUR, the Snap Store, GHCR, Docker Hub, npm, PyPI, crates.io, the action and the Nix flake.

The Release workflow's last job starts the Install check workflow (`.github/workflows/install-check.yml`) for the new tag once the GitHub release, packages, crates.io, npm, PyPI and the images are published. On a fresh runner per channel and OS it installs that version through the install scripts, npm and npx, pipx and uv, `cargo install` and `cargo binstall`, the Homebrew tap, Docker Hub, GHCR, the release archives (checked against `SHA256SUMS`) and the action, then checks `rasp --version` and the exit codes of `rasp check`, `rasp fmt --check` and `rasp lint` on a three-file repository. WinGet, Scoop, Chocolatey, the AUR, the Snap Store, the PPA and conda-forge skip as "not published yet" until they serve the version. Its Summary job writes one table of channel, OS, version, install time, size and status. It also runs weekly on the latest release; on a pull request that changes it, only its Workflow check runs (actionlint and the driver's self-test, installing nothing). To check a release again, such as after the tap is updated:

```sh
gh workflow run install-check.yml -R pulkitxm/rasp -f version=vX.Y.Z
```

The Published installs workflow (`published.yml`) checks the remaining routes daily: the apt, rpm, apk and pacman repositories, `install.sh` on Debian and Alpine, bun, pnpm, yarn, deno, uvx, mise, eget, ubi, aqua, proto, pixi and Nix.

## 10. Channels that need the owner

| Channel       | State and what to do                                                                                                                                                        |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| AUR           | AUR refuses `AUR_SSH_PRIVATE_KEY`. Add its public key to the AUR account (My Account, SSH Public Key), then re-run the release's AUR job; the first push creates `rasp-bin` |
| Snap          | `SNAPCRAFT_STORE_CREDENTIALS` is not set. Register the `rasp` name, export store credentials into that secret, then re-run the Snap jobs                                    |
| Launchpad PPA | `LAUNCHPAD_SIGNING_KEY` is empty. Set it to the armored private key registered on Launchpad, then run `gh workflow run ppa.yml -R pulkitxm/rasp -f tag=vX.Y.Z`              |
| Chocolatey    | A version waits for human moderation, and a newer push is refused while an older one is still in moderation. Once it is approved, re-run the release's Chocolatey job       |
| WinGet        | Every version waits for review by the winget-pkgs maintainers on the open PR                                                                                                |
