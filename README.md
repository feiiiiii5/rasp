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

- `rasp fmt` formats Python exactly like `ruff format`, taking every ruff flag, and every other language with Prettier-compatible engines. `--check` lists unformatted files and exits 1, `--diff` prints a unified diff, `-l` prints only the paths, `--stdin-filepath` formats stdin, and `--range 10-20` or `--range-start`/`--range-end` limit changes to part of one file.
- `rasp lint` takes every `ruff check` flag and lints Python exactly like ruff: all rules, `select`/`ignore` and the other rule settings, `ruff.toml`, `.ruff.toml` and `pyproject.toml` discovery, noqa, `--fix`, `--add-noqa`, `--statistics` and every `--output-format`. `rasp lint --explain F401` prints the rule docs. A `[lint.python]` table in rasp.toml, written like a ruff.toml, overrides the discovered settings. JS, TS, JSX, TSX, Vue, Svelte and Astro go through oxlint 1.98 with full CLI parity: every rule and plugin, `-A`/`-W`/`-D` with rules or categories, `.oxlintrc.json` discovery with overrides, extends, ignorePatterns, globals, env, settings and plugins, nested configs, `eslint-disable` and `oxlint-disable` directives, `--fix`, `--fix-suggestions`, `--fix-dangerously`, every `--format`, `--max-warnings`, `--deny-warnings`, `--quiet`, `--type-aware`, `--rules`, `--print-config`, `--init` and `--lsp`. Flags only ruff knows run ruff alone, flags only oxlint knows run oxlint alone, and shared flags lint both languages. `--staged` and `--changed[=REF]` limit both to git changes.
- SQL formats and lints with sqruff, compiled in: `rasp fmt` matches `sqruff fix`, `rasp lint` reports sqruff's rules as `sqruff/LT01` and reads `.sqruff` or `.sqlfluff` settings.
- Go formats with the official gofmt, managed like the tools below, and `rasp lint` runs `go vet` and `go mod tidy -diff` through the Go toolchain on `PATH`, reported as `govet/printf` or `gomod/tidy`.
- Swift lints with a managed SwiftLint (`swiftlint/<rule>`, `--fix` included) and formats with the toolchain's swift-format.
- Kotlin formats and lints with a managed ktlint jar on your Java (`ktlint/standard/<rule>`).
- Dart formats with `dart format` and lints with `dart analyze` from your SDK (`dart/<code>`, `--fix` runs `dart fix`); Terraform formats with a managed `terraform fmt`.
- Rust formats with rustfmt as `cargo fmt` would and lints through `cargo clippy` (`clippy/<lint>`, `rustc/<lint>`, `--fix` included).
- C and C++ format with a managed clang-format, Java with a managed native google-java-format, and protobuf formats and lints with a managed buf (`buf/<rule>`).
- PHP formats and lints with a managed mago (`mago/<rule>`); Ruby with your RuboCop (`rubocop/<Cop>`), `--fix` included for both.
- Markdown links are checked offline with a managed lychee: missing files and headings fail as `links/missing-file` and `links/missing-fragment`.
- Shell scripts format with shfmt and lint with ShellCheck, Dockerfiles lint with hadolint, and GitHub Actions workflows lint with actionlint. These run as the official release binaries at a pinned version, downloaded on first use, verified against a SHA-256 built into rasp and cached under the user cache directory, so the output matches the tools exactly and is reported in rasp's format. `[fmt.shell]` takes shfmt's options and `[rules]` sets levels such as `"shellcheck/SC2086" = "off"` or `"hadolint/DL3008" = "warn"`. `rasp init` lists the ecosystems it finds and installs their tools. See the [languages docs](https://rasp.pulkit.page/docs/languages/).
- `rasp spell` finds misspelled words with the typos dictionary; `--fix` applies unambiguous corrections.

| Language | Formatter |
| --- | --- |
| Python | ruff |
| JS, TS, JSX, TSX | oxc_formatter |
| JSON, JSONC, JSON5 | oxc_formatter_json |
| Markdown | oxc_formatter_markdown |
| CSS, SCSS, Less | oxc_formatter_css |
| HTML, Vue, Astro | oxc_formatter_htmlish |
| Svelte | markup_fmt |
| YAML | oxc_formatter_yaml |
| TOML | oxc_formatter_toml |
| SQL | sqruff |
| Shell | shfmt (managed) |
| Go | gofmt (managed) |
| Swift | swift-format (toolchain) |
| Kotlin | ktlint (managed jar) |
| Dart | dart format (SDK) |
| Terraform | terraform fmt (managed) |
| Rust | rustfmt (toolchain) |
| C, C++ | clang-format (managed) |
| Java | google-java-format (managed) |
| Protocol Buffers | buf format (managed) |
| PHP | mago (managed) |
| Ruby | RuboCop layout (installed) |

Formatting defaults follow Prettier (80 columns, 2 spaces, double quotes) and Black for Python (88 columns, 4 spaces). `rasp fmt` reads the project's Prettier config (every `.prettierrc` format, `prettier.config.*` read statically, `package.json`, overrides, `.prettierignore`), its `biome.json`, and `.editorconfig`. `[fmt]` in `rasp.toml` takes Prettier's options in snake case, globally, per language (`python`, `javascript`, `json`, `markdown`, `css`, `html`, `yaml`, `toml`) or per glob, and wins over the other sources:

```toml
[fmt]
print_width = 100
single_quote = true

[fmt.python]
print_width = 88

[[fmt.overrides]]
files = ["legacy/**"]
options = { semi = false }
```

Measured parity with Prettier and Biome per language is on the [fmt docs page](https://rasp.pulkit.page/docs/commands/fmt/).

Engine rules are configured like native ones: `[rules]` accepts `"ruff/E501" = "off"` or a whole family such as `ruff = "warn"`. Each engine is a cargo feature (`python`, `js` for the oxc linter and formatters, `markup`, `spell`, `sql`), all on by default; `cargo build --release --no-default-features` builds the lean binary.

## Translations

- `rasp i18n check` is a CI gate for locale files. It finds JSON, YAML, gettext PO/POT, ARB, XLIFF, Android `strings.xml`, Apple `.strings` and `.xcstrings` catalogs in next-intl, react-i18next, vue-i18n, Lingui, FormatJS, Flutter and Rails layouts, then reports missing, extra, empty and duplicate keys, placeholder, ICU plural and select, and markup mismatches checked against each locale's CLDR plural categories, untranslated and fuzzy values, key naming, and keys used in code but undefined or defined but unused.
- `rasp i18n extract` finds hardcoded text in JSX, TSX, Vue and Svelte, proposes keys, and with `--write` rewrites it to `t()` calls and adds the keys to the source locale.
- `rasp i18n split` splits a large locale JSON into namespace files by key prefix or by route, and `rasp i18n merge` joins them back.
- `rasp i18n translate` hands missing translations to an installed coding agent (claude, codex, gemini, cursor-agent and others) with a generated prompt and glossary, then validates the reply with the same checks before writing it. `--print-prompt` and `--apply` work without an agent, and `--yes` runs in CI.

Settings live under `[i18n]` in `rasp.toml`; see the [translations docs](https://rasp.pulkit.page/docs/i18n/).

## Web audits

- `rasp audit web` runs real Lighthouse against URLs or a built static directory it serves itself, on mobile and desktop, several runs each, and keeps the median. It uses a system Chrome or downloads a pinned Chrome for Testing, and installs a pinned Lighthouse release into the user cache, verifying both against pinned checksums.
- Budgets in `[audit.web.budgets]` cover category scores, LCP, CLS, INP, TBT, FCP, Speed Index, and transfer size and request count per resource type. `--update-baseline` saves the medians and later runs fail on regressions.
- Reports come out as pretty text, JSON, markdown, HTML or GitHub annotations, with the markdown table appended to the GitHub job summary, and the `audit` pipeline step runs it from `rasp run`.
- An offline static pass checks every page and asset for missing alt text, `lang`, viewport and title, render-blocking scripts and CSS, images without dimensions and oversized assets. `--static-only` runs it without a browser.

See the [web audit docs](https://rasp.pulkit.page/docs/audit/).

## Dead code

`rasp deadcode` finds unused files, exports, types, enum members, dependencies, unlisted packages, binaries and unresolved imports in JavaScript and TypeScript with knip's rules, plugins, config files and JSON output; dead Python code with vulture's rules and confidences plus deptry's DEP001 to DEP004 dependency checks; and unused Rust dependencies like cargo-machete. `--fix` removes unused exports, dependencies and, with `--allow-remove-files`, files.

```sh
rasp deadcode
rasp deadcode --lang js --reporter json
rasp deadcode --lang python --min-confidence 80
```

See the [dead code docs](https://rasp.pulkit.page/docs/deadcode/).

## Pipelines and CI

Tasks and pipelines live in `rasp.toml`. A task runs a shell command or a built-in step (`check`, `lint`, `fmt`, `spell`, `loc`, `env`, `schema`), waits for its `deps`, and is restored from a content-hash cache under `.rasp/cache` when its `inputs` have not changed, outputs included. `workspaces = true` runs a task in every monorepo package, `"^build"` depends on the same task in upstream packages, and `--affected` limits a run to changed packages and their dependents.

```toml
[tasks.build]
run = "npm run build"
deps = ["^build"]
workspaces = true
inputs = ["src/**", "package.json"]
outputs = ["dist/**"]

[pipelines.ci]
tasks = ["check", "fmt", "lint", "build"]
parallel = 4
```

- `rasp run` runs the `ci` pipeline (built in as check, fmt and lint until you define one); `rasp run <task|pipeline>` runs any other.
- `rasp plan` prints the task graph and what is cached; `--json` for scripts.
- `--report junit=rasp.xml`, `sarif=`, `gitlab=`, `json=` and `markdown=` write CI reports. Inside GitHub Actions findings become annotations and the run goes to the job summary.
- `rasp init --ci github` writes a workflow that uses the `pulkitxm/rasp` action, which installs a checksum-verified release, caches `.rasp/cache` and runs a pipeline. A reusable workflow lives at `pulkitxm/rasp/.github/workflows/rasp.yml`.

## Env and schema validation

- `rasp env check` validates `.env` and `.env.*` against a typed schema in `[env.vars]` or `.env.schema` (string, int, float, bool, url, email, enum, regex, json, with required, defaults and secrets), reports missing variables and keeps `.env.example` in sync. It never prints a value.
- `rasp schema validate` checks JSON, YAML and TOML files against JSON Schema (draft 2020-12 and older drafts) found through `$schema`, `[[schema.mappings]]`, the SchemaStore catalog, or Zod-like `[[schema.rules]]` written in `rasp.toml`.

## Coding agents

`rasp init --agents` wires rasp into Claude Code and every other agent it finds: Codex, Cursor, Gemini CLI, Windsurf, Cline, Zed and GitHub Copilot (`--agents=all`, or a list such as `--agents codex,cursor`). It writes each agent's native hook and MCP config, keeping existing keys, and is safe to rerun. Hooks hand findings back in each agent's own format (`additionalContext`, `followup_message`, `contextModification`, `decision: block`) so the agent fixes them in the same turn. The repository is also a Claude Code plugin marketplace with a `rasp` skill: `/plugin install rasp --marketplace pulkitxm/rasp`.

- After every Edit, Write or MultiEdit, `rasp hook claude post-tool` checks that file, applies safe fixes, and reports remaining errors back to the agent.
- On Stop, `rasp hook claude stop` checks changed files and asks the agent to fix any errors before finishing.
- On SessionStart, `rasp hook claude session-start` prints a short project summary.
- `rasp mcp` serves the `check`, `fix`, `explain`, `rules`, `context`, `i18n_check`, `i18n_missing` and `i18n_apply` tools over stdio, plus the `rasp://rules`, `rasp://rules/{id}`, `rasp://config`, `rasp://context` and `rasp://skill` resources and the `fix-findings`, `explain-rule` and `setup-rasp` prompts.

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
