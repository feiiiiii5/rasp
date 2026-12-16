# rasp

One fast binary that keeps any project clean. rasp walks your repository in parallel and runs native policy checks across every language: em-dashes, code comments, committed secrets, conflict markers, invisible Unicode, debug leftovers, whitespace, line endings, file budgets and broken JSON or TOML.

## Install

| Channel | Command |
| --- | --- |
| Shell (macOS, Linux) | `curl -fsSL https://raw.githubusercontent.com/pulkitxm/rasp/main/install.sh \| sh` |
| PowerShell (Windows) | `irm https://raw.githubusercontent.com/pulkitxm/rasp/main/install.ps1 \| iex` |
| Cargo | `cargo install rasp-cli` |
| cargo-binstall | `cargo binstall rasp-cli` |
| Homebrew | `brew install pulkitxm/tap/rasp` |
| npm | `npm i -g @pulkitxm/rasp` or `npx @pulkitxm/rasp` |
| PyPI | `pipx install rasp-cli` or `uvx --from rasp-cli rasp` |
| mise | `mise use -g github:pulkitxm/rasp` |
| Nix | `nix profile install github:pulkitxm/rasp` |
| Scoop | `scoop bucket add pulkitxm https://github.com/pulkitxm/scoop-bucket; scoop install rasp` |
| WinGet | `winget install Pulkitxm.Rasp` |
| Chocolatey | `choco install rasp` |
| AUR | `yay -S rasp-bin` |
| Snap | `sudo snap install rasp` |
| Debian, Fedora, Alpine | `.deb`, `.rpm` and `.apk` packages on each GitHub release |
| Docker | `docker run --rm -v "$PWD:/work" ghcr.io/pulkitxm/rasp` |

The install scripts verify the download against the release `SHA256SUMS` and install to `~/.rasp/bin`. Set `RASP_INSTALL_DIR` to choose another directory, or `RASP_VERSION` (such as `v0.1.0`) to pin a release.

## Usage

- `rasp` checks the project.
- `rasp --fix` applies safe fixes in place.
- `rasp --changed` checks files changed since HEAD, plus untracked files.
- `rasp --staged` checks staged files only.
- `rasp --format sarif` picks the output: pretty, compact, json, sarif or github.
- `rasp explain no-em-dash` explains one rule.
- `rasp schema` prints the JSON Schema for `rasp.toml`.

## Bundled engines

Formatters, linters and a spell checker are compiled into the binary and run in process on the same file walk, with no Node, Python or subprocesses.

- `rasp fmt` formats files in place; `rasp fmt --check` lists unformatted files with a line diff summary and exits 1.
- `rasp lint` runs ruff's default rules on Python and oxlint's correctness rules on JS, TS, JSX and TSX. Rule ids look like `ruff/F401` and `oxc/no-debugger`; `--fix` applies safe fixes and the output formats match `rasp check`.
- `rasp spell` finds misspelled words with the typos dictionary; `--fix` applies unambiguous corrections.

| Language | Formatter |
| --- | --- |
| Python | ruff |
| JS, TS, JSX, TSX | dprint-plugin-typescript |
| JSON, JSONC | dprint-plugin-json |
| Markdown | dprint-plugin-markdown |
| CSS, SCSS, Less | malva |
| HTML, Vue, Svelte, Astro | markup_fmt |
| YAML | pretty_yaml |
| TOML | taplo |

Formatting defaults follow Prettier (80 columns, 2 spaces, double quotes) and Black for Python (88 columns, 4 spaces). Override them in `rasp.toml`, globally or per language (`python`, `javascript`, `json`, `markdown`, `css`, `html`, `yaml`, `toml`):

```toml
[fmt]
line_width = 100
quote_style = "single"

[fmt.python]
line_width = 88
```

Engine rules are configured like native ones: `[rules]` accepts `"ruff/E501" = "off"` or a whole family such as `oxc = "warn"`. Each engine is a cargo feature (`python`, `js`, `json`, `markdown`, `css`, `markup`, `yaml`, `toml-fmt`, `spell`), all on by default; `cargo build --release --no-default-features` builds the lean binary.

## Coding agents

`rasp init --agents` wires rasp into Claude Code. It merges hooks into `.claude/settings.json` and adds a `rasp` server to `.mcp.json`, keeping existing keys, and is safe to rerun.

- After every Edit, Write or MultiEdit, `rasp hook claude post-tool` checks that file, applies safe fixes, and reports remaining errors back to the agent.
- On Stop, `rasp hook claude stop` checks changed files and asks the agent to fix any errors before finishing.
- On SessionStart, `rasp hook claude session-start` prints a short project summary.
- `rasp mcp` serves the `check`, `fix`, `explain`, `rules` and `context` tools over stdio.

Set `autofix = false` under `[agents]` in `rasp.toml` to report fixable problems instead of fixing them.

## Rules

`rasp rules` lists every rule with its default and strict levels:

```text
no-em-dash            warning  error     fix  Forbids the em-dash character (U+2014) in code, docs and strings
no-comments           off      error          Forbids code comments in every language, except machine-read directives and license blocks
secrets               error    error          Finds committed API keys, tokens and private keys
conflict-markers      error    error          Finds leftover git merge conflict markers
invisible-unicode     error    error     fix  Finds bidi control and zero-width characters (Trojan Source)
debug-leftovers       warning  error          Finds console.log, debugger, dbg!, breakpoint() and pdb leftovers
trailing-whitespace   warning  error     fix  Finds spaces and tabs at the end of lines
final-newline         warning  error     fix  Requires text files to end with exactly one newline
no-crlf               off      error     fix  Forbids Windows CRLF line endings
max-lines             off      warning        Keeps files under a line budget (option: max, default 800)
max-file-size         warning  error          Keeps text files under a byte budget (option: max_bytes, default 1 MiB)
json-syntax           error    error          Reports JSON files that do not parse
toml-syntax           error    error          Reports TOML files that do not parse
lockfile-conflict     error    error          Reports directories with lockfiles from more than one package manager
todo-comments         off      warning        Finds TODO, FIXME, XXX and HACK markers
no-smart-quotes       off      warning   fix  Forbids curly quotes in code files
```

## License

MIT
