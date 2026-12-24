<p align="center">
  <img src="site/public/logo.svg" width="88" height="88" alt="">
</p>

# rasp

One fast binary that keeps any project clean, written in Rust!

rasp fmt is a median 62.3x faster than prettier and 40.2x faster than Black. rasp lint is a median 40.2x faster than ESLint and 23.5x faster than Flake8. [See the benchmarks](https://rasp.pulkit.page/benchmarks/), with how each number is measured and how to check it.

rasp walks your repository in parallel and checks, formats, lints and spell checks every language in it. It also runs your git hooks and your CI pipeline, so one tool replaces a pile of linters, formatters and hook managers.

- Native checks for secrets, conflict markers, invisible Unicode, debug leftovers, whitespace, file budgets and broken JSON or TOML
- `rasp fmt` and `rasp lint` with Prettier, Biome and gofmt compatible formatting, ruff and oxlint built in, pinned official tools for shell, Docker, Java, C and more, and your own toolchain for Rust and `go vet`
- `rasp grep`, `rasp files`, `rasp loc` and `rasp spell` with ripgrep, fd, tokei and typos behavior
- Git hooks, monorepo workspaces and cached, parallel pipelines from one `rasp.toml`
- Dead code, env and schema validation, translations, and a Lighthouse report for every page of a site
- Hooks and an MCP server so coding agents run rasp as they edit

## Install

| Platform         | Command                                                                                                                                        |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS, Linux     | `brew install pulkitxm/tap/rasp`                                                                                                               |
| macOS, Linux     | `curl -fsSL https://rasp.pulkit.page/install.sh \| sh`                                                                                         |
| Windows          | `scoop bucket add pulkitxm https://github.com/pulkitxm/scoop-bucket; scoop install rasp`                                                       |
| Windows          | `powershell -c "irm https://rasp.pulkit.page/install.ps1 \| iex"`                                                                              |
| Node             | `npm i -g @pulkitxm/rasp` (or `bun`, `pnpm`, `yarn`, `deno`; `--prefix ~/.local` without sudo)                                                 |
| Node, one-shot   | `npx @pulkitxm/rasp`, `bunx @pulkitxm/rasp`, `pnpm dlx @pulkitxm/rasp`, `yarn dlx @pulkitxm/rasp` or `deno run -A npm:@pulkitxm/rasp`          |
| Python           | `uv tool install rasp-cli` or `pipx install rasp-cli`                                                                                          |
| Python, one-shot | `uvx --from rasp-cli rasp`, `uv tool run --from rasp-cli rasp` or `pipx run --spec rasp-cli rasp`                                              |
| Rust             | `cargo binstall rasp-cli` or `cargo install rasp-cli --locked`                                                                                 |
| Nix              | `nix profile install github:pulkitxm/rasp`, `nix run github:pulkitxm/rasp` or `nix shell github:pulkitxm/rasp`                                 |
| mise             | `mise use -g github:pulkitxm/rasp`                                                                                                             |
| proto            | `proto plugin add rasp https://raw.githubusercontent.com/pulkitxm/rasp/main/packaging/proto.toml --to user && proto install rasp --pin global` |
| eget, ubi        | `eget pulkitxm/rasp` or `ubi --project pulkitxm/rasp --in ~/.local/bin`                                                                        |
| Docker           | `docker run --rm -v "$PWD:/work" pulkitxm/rasp` (or `ghcr.io/pulkitxm/rasp`)                                                                   |
| Arch Linux       | `curl -fsSLO https://github.com/pulkitxm/rasp/releases/latest/download/rasp-x86_64.pkg.tar.zst && sudo pacman -U rasp-x86_64.pkg.tar.zst`      |

pnpm 12 installs a new release only once it is a day old (its `minimumReleaseAge` setting); add `--minimum-release-age=0` to `pnpm add -g` or `pnpm dlx` to get it on its first day.

Coming soon: `winget install Pulkitxm.Rasp`, `choco install rasp`, `sudo snap install rasp`, `yay -S rasp-bin`, `conda install -c conda-forge rasp` and `pixi global install rasp`.

<details>
<summary>Debian, Ubuntu, Fedora, RHEL, openSUSE and Alpine repositories</summary>

Debian and Ubuntu:

```bash
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://rasp.pulkit.page/apt/rasp.asc | sudo tee /etc/apt/keyrings/rasp.asc >/dev/null
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/rasp.asc] https://rasp.pulkit.page/apt stable main" | sudo tee /etc/apt/sources.list.d/rasp.list >/dev/null
sudo apt update && sudo apt install rasp
```

Fedora, RHEL, Rocky, Alma and Amazon Linux:

```bash
sudo curl -fsSLo /etc/yum.repos.d/rasp.repo https://rasp.pulkit.page/rpm/rasp.repo
sudo dnf install rasp
```

openSUSE:

```bash
sudo zypper addrepo https://rasp.pulkit.page/rpm/rasp.repo
sudo zypper install rasp
```

Alpine, as root:

```bash
wget -qO /etc/apk/keys/rasp.rsa.pub https://rasp.pulkit.page/apk/rasp.rsa.pub
echo https://rasp.pulkit.page/apk >> /etc/apk/repositories
apk add rasp
```

</details>

Every [GitHub release](https://github.com/pulkitxm/rasp/releases) also has `.deb`, `.rpm`, `.apk` and Arch packages. The install scripts check the download against the release `SHA256SUMS` and install to `~/.rasp/bin`; set `RASP_INSTALL_DIR` to choose another directory or `RASP_VERSION` to pin a release.

When that directory is not on `PATH`, `install.ps1` adds it to your user `PATH` and `install.sh` adds one line to your shell's startup file, so new terminals find `rasp`: `~/.zshrc` for zsh, `~/.bashrc` for bash (on macOS also `~/.bash_profile`, or the `~/.profile` bash already reads), `~/.config/fish/conf.d/rasp.fish` for fish and `~/.profile` otherwise. It never adds the line twice, and prints the command that adds `rasp` to the current terminal. Set `RASP_NO_MODIFY_PATH=1` to leave startup files alone. To uninstall, delete `~/.rasp` (or your `RASP_INSTALL_DIR`) and that line.

The macOS binaries need macOS 12 or later. On macOS, a release archive downloaded with a browser is quarantined, and macOS kills the `rasp` it contains as soon as it starts, because the binary is not notarized. Run `xattr -d com.apple.quarantine rasp` once after extracting it, or use the install script, whose download is not quarantined.

## Use

Run it anywhere inside a repository:

```bash
rasp
```

Fix what is safe to fix, then format and lint:

```bash
rasp --fix
rasp fmt
rasp lint
```

Run it before every commit and in CI. Add a `[hooks.pre-commit]` table to `rasp.toml`, or import your husky, lefthook or pre-commit setup with `rasp hooks migrate` (and your ESLint, Black, isort and Flake8 settings with `rasp config migrate`), then:

```bash
rasp hooks install
rasp run
rasp init --ci github
```

## Docs

- [Getting started](https://rasp.pulkit.page/docs/): install to a passing CI run
- [Commands](https://rasp.pulkit.page/docs/commands/): every command and its options
- [Configuration](https://rasp.pulkit.page/docs/configuration/): `rasp.toml`, presets and rule levels
- [Languages](https://rasp.pulkit.page/docs/languages/): the formatter and linter behind each language
- [Git hooks](https://rasp.pulkit.page/docs/hooks/), [Pipelines](https://rasp.pulkit.page/docs/pipelines/) and [CI](https://rasp.pulkit.page/docs/ci/)
- [Coding agents](https://rasp.pulkit.page/docs/agents/)
- [Rules](https://rasp.pulkit.page/docs/rules/)

## License

rasp is available under the [MIT License](LICENSE).
