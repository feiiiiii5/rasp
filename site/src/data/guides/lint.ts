import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp lint` runs the real linter for every language in your project from one command. Python goes through ruff and JavaScript and TypeScript through oxlint, both compiled into rasp with their full command lines. Shell, Dockerfiles, workflows, Go, Rust, SQL and a dozen other languages go through their official linters at pinned versions, reported in rasp's own format.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "One run has up to three parts, and the exit code is the highest of them.",
        {
          numbered: [
            "Files handled by an official tool are linted first and reported in rasp's format, with one rule name per finding, such as `shellcheck/SC2086` or `hadolint/DL3008`. Several of these tools run at once: a quarter of the CPU cores, at least one and at most four. Set `RASP_LINT_JOBS` to change that, for example `RASP_LINT_JOBS=1` to run them one at a time on a busy machine. Findings and failures are printed in the same order either way. A value that is not a whole number above 0 prints one warning and the default is used. If one tool crashes, rasp reports it as that tool's failure and still prints the other tools' findings.",
            "JavaScript, TypeScript, JSX, TSX, Vue, Svelte and Astro files go to oxlint 1.98, which runs inside rasp and prints its own report.",
            "Python files (`.py`, `.pyi`, `.ipynb`, and scripts without an extension whose shebang runs Python) go to ruff 0.17.7, which runs inside rasp and prints its own report. A file you name that is not Python, such as `action.yml` or `notes.txt`, is never sent to ruff.",
          ],
        },
        "Your arguments are parsed by both ruff's and oxlint's command line parsers. A flag only ruff knows, such as `--select` or `--force-exclude`, goes to ruff alone, and oxlint still runs as usual. A flag only oxlint knows, such as `-D`, `-A` or `--max-warnings`, goes to oxlint alone, and ruff still runs. Flags both know, such as `--fix` or a list of paths, go to both. When the linter that owns a flag rejects it and has files to lint, the run stops with that linter's error instead of skipping it. The official tools run in every case. `rasp lint --help` lists ruff's flags, which pass straight through, with rasp's own `--staged`, `--changed`, `--affected`, `--explain` and `--online`. In a directory with only JavaScript or TypeScript files it prints oxlint's help instead.",
        "Each linter finds its own config the way it does on its own: `ruff.toml`, `.ruff.toml` and `pyproject.toml` for ruff, `.oxlintrc.json` (nested configs included) for oxlint, and each tool's file for the rest, such as `.shellcheckrc`, `.hadolint.yaml` or `.swiftlint.yml`. An `oxlint.config.ts` or `oxlint.config.mts` is run with the Node.js 22.18 or newer, Bun or Deno already on your PATH, which needs the packages it imports installed. With Node or Deno, rasp caches the result until the config, any file it imported (local or in `node_modules`) or a lockfile next to it or above it changes; files the config reads with `fs`, environment variables and packages relinked without a lockfile change do not refresh it, so run `rasp cache clean` after those. With Bun it runs the config every time. When no runtime can load the config, rasp fails the run and names the file. Directives in code keep working: `# noqa`, `eslint-disable` and `oxlint-disable`, `# shellcheck disable=` and the rest.",
        "Findings of shellcheck, hadolint, ktlint, actionlint and lychee are kept in rasp's result cache, so a repeat run only starts those tools for files that changed, or whose config, tool version or linked files changed. Online link checks are never cached. [rasp cache](/docs/commands/cache/#what-rasp-lint-caches) lists what each result depends on; `RASP_NO_CACHE=1` runs every linter from scratch.",
        { h3: "Languages and linters" },
        {
          table: {
            head: ["Files", "Linter", "Source", "Rule names"],
            rows: [
              [
                "Python",
                "ruff 0.17.7",
                "compiled in",
                "ruff's codes, such as `F401`",
              ],
              [
                "JS, TS, JSX, TSX, Vue, Svelte, Astro",
                "oxlint 1.98.0",
                "compiled in",
                "oxlint's names, such as `eslint(no-debugger)`",
              ],
              ["SQL", "sqruff 0.44.0", "compiled in", "`sqruff/LT01`"],
              ["Shell", "ShellCheck 0.12.0", "managed", "`shellcheck/SC2086`"],
              [
                "Dockerfile, Containerfile",
                "hadolint 2.16.1",
                "managed",
                "`hadolint/DL3008`",
              ],
              [
                "`.github/workflows/*.yml`",
                "actionlint 1.7.12, with the managed ShellCheck",
                "managed",
                "`actionlint/expression`",
              ],
              [
                "Markdown links",
                "lychee 0.24.2",
                "managed",
                "`links/missing-file`, `links/missing-fragment`, `links/broken`",
              ],
              [
                "Terraform",
                "tflint 0.66.0",
                "managed",
                "`tflint/terraform_required_version`",
              ],
              [
                "C, C++",
                "clang-tidy 23.1.7",
                "managed",
                "`clang-tidy/bugprone-branch-clone`",
              ],
              [
                "Java",
                "Checkstyle 14.5.0, or PMD 7.30.0",
                "managed, runs on your Java",
                "`checkstyle/WhitespaceAround`, `pmd/UnnecessaryImport`",
              ],
              [
                "Kotlin",
                "ktlint 2.0.0",
                "managed, runs on your Java",
                "`ktlint/standard/indent`",
              ],
              [
                "Protocol Buffers",
                "buf lint 1.76.0",
                "managed",
                "`buf/PACKAGE_DEFINED`",
              ],
              ["PHP", "mago 1.66.3", "managed", "`mago/strict-types`"],
              [
                "Swift",
                "SwiftLint 0.65.1",
                "managed",
                "`swiftlint/identifier_name`",
              ],
              [
                "Go",
                "`go vet` and `go mod tidy -diff`",
                "toolchain",
                "`govet/printf`, `gomod/tidy`",
              ],
              [
                "Rust",
                "`cargo clippy --workspace --all-targets --keep-going`, with `--locked` when `Cargo.lock` is tracked",
                "toolchain",
                "`clippy/eq_op`, `rustc/unused_variables`, `cargo/lockfile`",
              ],
              ["Dart", "`dart analyze`", "toolchain", "`dart/unused_import`"],
              [
                "Ruby",
                "RuboCop",
                "toolchain",
                "`rubocop/Style/StringLiterals`",
              ],
            ],
          },
        },
        "Managed tools are the official release binaries. rasp downloads each one the first time it is needed, checks it against a SHA-256 built into rasp, and caches it under your user cache directory, in `~/.cache/rasp/tools` on macOS and Linux. Toolchain linters run from your own install. See [Languages](/docs/languages/) for what each tool reads and how to point rasp at your own binaries.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To lint a repository that mixes languages with one command and one exit code.",
            "To keep using ruff and oxlint flags and configs you already have, without installing either.",
            "In CI, where `--output-format github` turns findings into pull request annotations.",
          ],
        },
        "rasp's own policy rules, such as secrets, conflict markers and em-dashes, belong to [rasp check](/docs/commands/check/), not to `rasp lint`. Layout belongs to [rasp fmt](/docs/commands/fmt/).",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Choosing files" },
        {
          options: [
            {
              flag: "[FILES]...",
              text: "Files or directories to lint.",
              default: "the current directory",
            },
            {
              flag: "--staged",
              text: "Only lint files staged in git. One that is missing from the disk is named in a warning.",
            },
            {
              flag: "--changed [<REF>]",
              text: "Only lint files changed since `REF`, plus untracked files. Write `--changed main` or `--changed=main`.",
              default: "`HEAD` when the flag has no value",
            },
            {
              flag: "--affected [<REF>]",
              text: "Only lint the workspace packages changed since `REF` and the packages that depend on them.",
              default: "`HEAD` when the flag has no value",
            },
          ],
        },
        { h3: "Fixing" },
        {
          options: [
            {
              flag: "--fix",
              text: "Apply safe fixes in every part: ruff's and oxlint's fixes, and the fixes of ShellCheck, sqruff, SwiftLint, ktlint, `dart fix`, `cargo clippy --fix`, mago and RuboCop. mago fixes that can change what a program does are only reported. A SQL file is left alone when the fixes would change more of it than their rules intend; rasp names the line and ends with exit code 2. SQL fixes that can change the result of a query are only reported, such as those of `sqruff/ST06`, which moves columns, and `sqruff/RF06`, which removes quotes.",
            },
            { flag: "--unsafe-fixes", text: "Also apply ruff's unsafe fixes." },
            {
              flag: "--fix-suggestions, --fix-dangerously",
              text: "Also apply oxlint's suggestions, or its dangerous fixes.",
            },
          ],
        },
        { h3: "Output and exit code" },
        {
          options: [
            {
              flag: "--output-format <FORMAT>",
              text: "The output format for every linter. ruff gets it as `--output-format` and oxlint as `--format`, with `concise` and `unix`, and `full` and `default`, translated between them. `json`, `github`, `sarif`, `junit` and `gitlab` print rasp's report in the format of the same name, and `concise`, `unix` and `pylint` rasp's compact format, whichever linters have files, with findings sorted by file and position. `full`, `grouped` and `json-lines` print ruff's own output when ruff is the only linter with files; when other linters also have files, it is one rasp report with every finding.",
              default:
                "rasp's pretty format for every linter, or `github` inside GitHub Actions",
            },
            {
              flag: "-f, --format <FORMAT>",
              text: "The same as `--output-format`, spelled the way oxlint spells it, such as `github`, `json` or `unix`. `default` and `stylish` print oxlint's own output when oxlint is the only linter with files; when other linters also have files, it is one rasp report.",
            },
            {
              flag: "-o, --output-file <FILE>",
              text: "Write one report with every linter's findings to this file, in the format `--output-format` or `-f` names, and print only the summary on stdout. ruff, oxlint and the official tools all run, and the file holds the same single document that format prints. Without a format flag, the file gets rasp's pretty format without colors.",
            },
            {
              flag: "--exit-zero",
              text: "Exit `0` even when a linter finds problems. It never hides a wrong config or a path that does not exist: those still exit `2`.",
            },
            {
              flag: "--deny-warnings",
              text: "Exit `1` on any warning from any linter: oxlint, ruff and every official tool such as shellcheck, hadolint and actionlint.",
            },
            {
              flag: "--max-warnings <N>",
              text: "Make oxlint exit `1` on more than `N` warnings. Runs oxlint alone among the compiled linters.",
            },
            {
              flag: "--statistics",
              text: "Print a count per ruff rule instead of each finding.",
            },
          ],
        },
        { h3: "Rules" },
        {
          options: [
            {
              flag: "--select, --ignore, --extend-select <RULE_CODE>",
              text: "Choose ruff rules for this run, such as `--select E,F,I`.",
            },
            {
              flag: "-D, -W, -A <RULE or CATEGORY>",
              text: "Deny, warn on or allow oxlint rules or whole categories, such as `-D correctness -A no-unused-vars`.",
            },
            {
              flag: "--explain <CODE>",
              text: "Print the documentation of a ruff rule, such as `rasp lint --explain F401`.",
            },
            {
              flag: "--rules",
              text: "List every oxlint rule with its category and whether it is on.",
            },
          ],
        },
        { h3: "Other" },
        {
          options: [
            {
              flag: "--online",
              text: "Also check web links in Markdown, not just local files and headings. As in lychee, links to reserved example domains such as `example.com` and `example.org` are skipped.",
            },
            {
              flag: "--add-noqa[=REASON]",
              text: "Add `# noqa` comments to every Python line that fails.",
            },
            {
              flag: "--print-config, --init, --lsp, --type-aware",
              text: "oxlint's own modes: print the resolved config, write a starter `.oxlintrc.json`, run the language server, or lint with type information.",
            },
          ],
        },
        "Every other `ruff check` and oxlint flag works too. The ruff flags are in the reference at the bottom of this page.",
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Each compiled linter keeps its own config file. `rasp.toml` adds a few tables on top:",
        {
          code: '[lint.python]\nline-length = 100\n\n[lint.python.lint]\nselect = ["E", "F", "I"]\nignore = ["E501"]\n\n[lint.cpp]\ncompile_commands = "build"\nchecks = "-*,bugprone-*,performance-*"\n\n[lint.java]\nengine = "pmd"\nconfig = "config/pmd/pmd.xml"\n\n[lint.terraform]\nconfig = "ci/tflint.hcl"\n\n[lint.links]\nonline = true\ntimeout = 20\n\n[rules]\n"shellcheck/SC2086" = "off"\n"hadolint/DL3008" = "warn"\nactionlint = "warn"',
        },
        {
          defs: [
            [
              "`[lint.python]`",
              "Written like a `ruff.toml`. Linter keys such as `select`, `ignore` and `per-file-ignores` work directly under `[lint.python]` or under `[lint.python.lint]`, and rasp moves them into ruff's `lint` section. rasp passes the table to ruff as an override, so it wins over `ruff.toml` and `pyproject.toml`. It is the one open table in rasp's schema: ruff checks its keys, so an editor does not flag a misspelled one.",
            ],
            [
              "`[lint.cpp]`",
              "`compile_commands` names the folder that holds `compile_commands.json`. `checks` sets clang-tidy's checks. For a file with no `.clang-tidy` in its folder or above, rasp enables `clang-diagnostic-*,bugprone-*` except `bugprone-easily-swappable-parameters`, which can spend minutes on one macro-heavy file; add `clang-analyzer-*` to `checks` for the static analyzer, which takes several times longer on large files.",
            ],
            [
              "`[lint.java]`",
              "`engine` is `checkstyle` (the default) or `pmd`. `config` names the rules file. Without it, rasp uses the Checkstyle file named in `pom.xml` or a Gradle file, then looks for `checkstyle.xml` or `config/checkstyle/checkstyle.xml`, or for PMD `pmd.xml`, `pmd-ruleset.xml` or `config/pmd/pmd.xml`, and falls back to Google style or PMD's quickstart rules.",
            ],
            [
              "`[lint.terraform]`",
              "`config` names a tflint config. The default is `.tflint.hcl` in the project root.",
            ],
            [
              "`[lint.links]`",
              '`online = true` checks web links on every run. `max_cache_age` (`"1d"`), `max_concurrency` (`16`), `host_concurrency` (`4`), `host_request_interval` (`"100ms"`), `max_retries` (`2`) and `timeout` (`20` seconds) tune the online check.',
            ],
            [
              "`[rules]`",
              'Sets the level of findings from the official tools and sqruff: `"error"`, `"warn"` (or `"warning"`) or `"off"`, per rule such as `"shellcheck/SC2086"`, or for a whole tool such as `shellcheck`. `[[overrides]]` can set them per glob. These levels do not apply to ruff or oxlint, which you configure in their own files.',
            ],
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Findings from the official tools print in rasp's format, grouped by file, with the source line underlined:",
        {
          code: "scripts/deploy.sh\n       2:9  error  -n doesn't work with unquoted arguments. Quote or use [[ ]].  shellcheck/SC2070\n         │  if [ -n $1 ]; then\n         │          ^^\n       2:9  warn   Double quote to prevent globbing and word splitting. (fixable)  shellcheck/SC2086\n         │  if [ -n $1 ]; then\n         │          ^^\n\n✗ 1 error and 1 warning in 1 file · 1 fixable with --fix\nChecked 2 files in 393ms",
        },
        "`--output-format concise` prints one line per finding. These lines come from a project with a Dockerfile and a README with two broken links:",
        {
          code: "Dockerfile:1:1: error [hadolint/DL3006] Always tag the version of an image explicitly\nREADME.md:3:5: error [links/missing-file] File not found. Check if file exists and path is correct: setup.md\nREADME.md:3:27: error [links/missing-fragment] Cannot find fragment: README.md#intro",
        },
        "ruff's and oxlint's findings join the same report, with one summary and one timing line for every linter, even when one of them has all the files. To get ruff's or oxlint's own output, exactly as the standalone tool prints it, pass one of its display formats, such as `--output-format full` for ruff or `--format default` for oxlint, in a project where it is the only linter with files. The machine-readable formats, `json`, `sarif`, `junit`, `gitlab`, `github`, `concise`, `unix` and `pylint`, always print rasp's report.",
        "Each finding keeps its tool's severity: the tool's errors are rasp errors and its lower levels are rasp warnings. ShellCheck, hadolint, mago and RuboCop also count their `warning` level as an error, PMD counts priorities 1 and 2 as errors, and actionlint, go vet, ktlint, buf and lychee findings are always errors.",
        {
          table: {
            head: ["Exit code", "Meaning"],
            rows: [
              [
                "`0`",
                "No errors. Warnings from the official tools do not fail the run.",
              ],
              [
                "`1`",
                "At least one linter found an error, or oxlint found more warnings than `--max-warnings` allows.",
              ],
              [
                "`2`",
                "A usage error, a managed tool that could not be installed, an oxlint config that could not be loaded, or a tool that could not run on a file named on the command line. A tool that cannot run on files lint found by itself, for example `go vet` without the module downloads or `cargo clippy` when a native dependency does not build, is a warning naming the tool and its first error line, and the other tools' findings decide the exit code. With `--fix` the other tools still fix their files. A missing Java, Dart SDK, RuboCop or `cargo` only skips those files with a warning. Without `go`, rasp runs the checks of go vet that need no types and says so in a warning.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "CI and git hooks",
      blocks: [
        "Inside GitHub Actions the official tools' findings become annotations without any flag. The built-in `lint` step of [rasp run](/docs/commands/run/) runs `rasp lint` and collects ruff's and oxlint's findings into the run's reports as `ruff/<code>` and `oxlint/<rule>`.",
        { code: "rasp lint --output-format github" },
        "Cache the managed tools between CI runs by caching the directory in `RASP_TOOLS_DIR`. A tool download that stalls fails within about two minutes after three attempts, naming the tool and URL with exit 2, instead of holding the job. In a pre-commit hook, lint only what you commit:",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "lint"\nrun = "rasp lint --fix {staged_files}"',
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp lint",
              text: "Lint every language in the project.",
            },
            {
              command: "rasp lint --fix",
              text: "Apply every safe fix, then report what is left.",
            },
            {
              command: "rasp lint --changed main",
              text: "Lint only the files changed since `main`.",
            },
            {
              command: "rasp lint --output-format concise",
              text: "Print one line per finding for ruff and the official tools.",
            },
            {
              command: "rasp lint -D correctness -A no-unused-vars src",
              text: "Run oxlint alone with its correctness rules denied and one rule allowed.",
            },
            {
              command: "rasp lint --select E,F,I app",
              text: "Run ruff alone with a custom rule selection.",
            },
            {
              command: "rasp lint --explain F401",
              text: "Read the docs of a ruff rule.",
            },
            {
              command: "rasp lint --online",
              text: "Also check that web links in Markdown resolve, and let go vet and clippy download modules, crates and Go toolchains. Without it, Go runs with `GOPROXY=off` and `GOTOOLCHAIN=local` and cargo with `--offline`, so lint never reaches the network for them.",
            },
            {
              command: "rasp lint --exit-zero --output-format json > lint.json",
              text: "Save the findings of ruff and the official tools as JSON without failing the step.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp lint` replaces ruff and Flake8 for Python, oxlint and most ESLint setups for JavaScript and TypeScript, and ShellCheck, hadolint, actionlint, sqruff, SwiftLint, ktlint, clang-tidy, Checkstyle, PMD, tflint, buf lint, mago, RuboCop, lychee, `go vet`, `cargo clippy` and `dart analyze` as separate steps.",
        "Parity is exact by construction. ruff 0.17.7 and oxlint 1.98.0 are compiled in with their own command line parsers, and CI compares `rasp lint` with the real ruff and oxlint binaries flag by flag: byte for byte in the formats that keep the tool's own output, and finding by finding, by rule, file, line and column, in rasp's formats. The official tools are the release binaries themselves, and CI checks that rasp reports the same findings at the same positions as each tool run on its own, on Linux, macOS and Windows.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "`[rules]` levels apply to the official tools and sqruff only. Configure ruff in `[lint.python]` or `ruff.toml`, and oxlint in `.oxlintrc.json`.",
            "`--fix` applies every fix a tool offers, including fixes for rules you set to `off` in `[rules]`.",
            "If a tool cannot run, rasp still lints with the others and prints their findings, then prints `rasp: hadolint failed: ...` or the like for the broken tool and exits `2`. Java and Kotlin linting need a working `java`, Dart linting the Dart SDK, Ruby linting RuboCop, Go linting `go` and Rust linting `cargo`. When one is missing, or is a stub such as the macOS `/usr/bin/java` without a JDK, rasp skips those files with one warning, like `warning: Java is not installed, so Java and Kotlin files were not linted; install a JDK or set JAVA_HOME or RASP_JAVA`, and the exit code comes from the other tools.",
            "`go vet` runs per module and fails when the module does not build, for example with C files in a Go package that does not use cgo. A Terraform file that does not parse is a `tflint/error` finding at its position, and the other modules are still linted.",
            "`dart analyze` runs per package, so Dart files outside a folder with `pubspec.yaml` are not analyzed.",
            "The first run that meets a managed language downloads its tool. [Downloads and offline use](/docs/languages/#how-tools-are-installed) explains retries, `RASP_OFFLINE=1` and what fails without a network.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/fmt/", label: "rasp fmt" },
    { href: "/docs/commands/check/", label: "rasp check" },
    { href: "/docs/languages/", label: "Languages" },
    { href: "/docs/commands/run/", label: "rasp run" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
