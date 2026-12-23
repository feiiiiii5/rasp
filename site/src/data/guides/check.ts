import type { CommandGuide } from "../commands";
import { version } from "../site";
import checkPretty from "../../../../tests/fixtures/docs/check-pretty/output.txt?raw";
import checkHook from "../../../../tests/fixtures/docs/check-hook/output.txt?raw";

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp check` runs rasp's [native rules](/docs/rules/) over every text file in the project: secrets, conflict markers, invisible Unicode, debug leftovers, whitespace, line endings, file budgets and broken JSON or TOML. It is the default command, so `rasp` and `rasp check` do the same thing. Use it as the fast first gate in your editor, your git hooks and CI.",
  sections: [
    {
      title: "How it works",
      blocks: [
        { h3: "Finding the project and its config" },
        "rasp looks for `rasp.toml` or `.rasp.toml` in the current directory and then in each parent, stopping at the directory that holds `.git`. Every file it finds on the way is merged, the nearest one winning, unless one of them sets `root = true`. The directory of the nearest config becomes the project root, and all paths in the output and in globs are relative to it. With no config at all, the root is the git repository root and the recommended preset applies.",
        "`--config path/to/rasp.toml` skips the search, reads only that file and makes its directory the root.",
        { h3: "Choosing files" },
        "rasp walks the root, or the paths you pass, in parallel. It honors `.gitignore`, `.ignore`, `.git/info/exclude` and [`.raspignore`](/docs/raspignore/) files, even outside a git repository, plus `files.exclude` from `rasp.toml`. It always skips dependency folders such as `node_modules` and `.venv`, and build output folders such as `target`, `dist`, `build`, `out` and `.next`. A `build`, `dist`, `out`, `target` or `coverage` folder inside a `src` tree is source, like the Java package `src/main/java/org/acme/build`, so rasp checks it. So is an `out`, `target` or `coverage` folder with files git tracks, such as `video/out` in a C project, unless it sits next to a `package.json`, and a `build` folder with files git tracks, unless the `package.json` beside it publishes it. A `build`, `dist`, `out`, `target` or `coverage` folder that holds an `__init__.py` is a Python package, so rasp checks it too, even when git does not track it or a `package.json` sits beside it. `rasp lint` and `rasp fmt` still skip the Python files of a `dist` folder unless you name them, because ruff excludes `dist` by default. Vendored folders (`vendor`, `Vendor`, `third_party`, `third-party`, `external`) are skipped too unless `[files] vendored = true`. A folder whose Java or Kotlin files declare it as their package, like `org/acme/external`, is source and is checked. Hidden files like `.github/workflows/ci.yml` are checked; `.git` is not.",
        "Some files are never read: lockfiles (`package-lock.json`, `Cargo.lock`, `go.sum` and the like), minified files (`*.min.*`), source maps, snapshots, encrypted files (`.enc`, `.encrypted`, `.gpg`, `.pgp`, `.age`), binary formats by extension, files with a NUL byte in the first 8 KiB and files that are not valid UTF-8.",
        { h3: "Running the rules" },
        "Each file is read once, matched to a language by its name, and every enabled rule runs on it. Some rules only apply to some files: `json-syntax` to JSON, `toml-syntax` to TOML, `debug-leftovers` to JavaScript, TypeScript, Vue, Svelte, Astro, Python, Rust and Ruby, and `no-smart-quotes` to code. A file larger than the `max-file-size` budget is reported once and skipped by the other rules. `lockfile-conflict` looks at the whole file list once.",
        "With `--fix`, rasp applies every safe fix to the file, writes it, runs the rules again and reports only what is left. Fixes never overlap: when two fixes touch the same text, the first one wins and the other is reported.",
        "Results are kept per file in the [result cache](/docs/performance/#the-result-cache), so files that did not change since the last run with the same config are not checked again. On a large project, also scope runs with `--changed` or `--staged`.",
        { h3: "What it does not do" },
        "`rasp check` runs only rasp's own rules. Formatting, language linters and spelling are separate commands: [`rasp fmt`](/docs/commands/fmt/), [`rasp lint`](/docs/commands/lint/) and [`rasp spell`](/docs/commands/spell/). The [`ci` pipeline](/docs/pipelines/) runs check, fmt and lint together.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "Before every commit, with `--staged`, to stop secrets, conflict markers and debug calls from landing.",
            "In CI on every pull request, where it prints GitHub annotations by itself.",
            "After an agent or a large paste, with `--fix`, to clean whitespace, line endings and invisible characters.",
            "As a policy gate for things no linter checks across languages, such as a ban on em-dashes or on comments.",
          ],
        },
        "It is not a type checker or a linter for one language. Pair it with `rasp lint` for that.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Choosing what to check" },
        {
          options: [
            {
              flag: "[PATHS]...",
              text: "Files or directories to check, relative to the current directory. Ignore files and `files.exclude` still apply inside them.",
              default: "the project root",
            },
            {
              flag: "--changed [<REF>]",
              text: "Only check files that differ from `REF` in the working tree, plus untracked files. Deleted files are left out. Write `--changed main` or `--changed=main`.",
              default: "`HEAD` when the flag has no value",
            },
            {
              flag: "--staged",
              text: "Only check files staged in git. This is the flag for pre-commit hooks. It checks the files as they are on disk, so stage your changes before you run it. A staged file that is missing from the disk is named in a warning, and rasp exits with code 2 when it would have checked that file.",
            },
            {
              flag: "--affected [<REF>]",
              text: "In a monorepo, only check the packages changed since `REF` and every package that depends on them. Combined with `--changed` or `--staged`, only files in both sets are checked. Outside a workspace it fails with exit code 2. See [Monorepos](/docs/monorepos/).",
              default: "`HEAD` when the flag has no value",
            },
            {
              flag: "--rule <ID>",
              text: "Only run this rule. Repeat the flag for more rules: `--rule secrets --rule conflict-markers`. A custom rule is named by its bare `id`, without the `custom/` prefix. A rule the preset turns off runs at its `strict` level, and an id rasp does not know is an error that names the closest one.",
            },
          ],
        },
        { h3: "Fixing" },
        {
          options: [
            {
              flag: "--fix",
              text: "Apply safe fixes in place and report what is left. Only the rules marked autofix in [the rules list](/docs/rules/) and custom rules with `replace` change files.",
            },
          ],
        },
        { h3: "Output and exit code" },
        {
          options: [
            {
              flag: "--format <FORMAT>",
              text: "One of `pretty`, `compact`, `json`, `sarif`, `github`, `junit` or `gitlab`. See the table below.",
              default:
                "`pretty`, or `github` when the `GITHUB_ACTIONS` environment variable is set",
            },
            {
              flag: "-q, --quiet",
              text: "Print only the problem count, without findings or the timing line. `json`, `sarif`, `junit` and `gitlab` print in full, and `github` keeps its annotations.",
            },
            {
              flag: "--deny-warnings",
              text: "Exit with code 1 when there are warnings, not only errors.",
            },
          ],
        },
        { h3: "Configuration" },
        {
          options: [
            {
              flag: "--config <CONFIG>",
              text: "Use this `rasp.toml` instead of searching for one. Its directory becomes the project root.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Everything `rasp check` does can be set in `rasp.toml`. A typical setup for an app repository:",
        {
          code: 'preset = "recommended"\n\n[files]\nexclude = ["fixtures/**", "*.generated.ts"]\n\n[rules]\nno-em-dash = "error"\ntodo-comments = "warn"\nmax-lines = { level = "warn", max = 1000 }\ndebug-leftovers = { level = "error", allow_paths = ["scripts/"] }\n\n[[overrides]]\nfiles = ["tests/**"]\nrules = { debug-leftovers = "off", max-lines = "off" }\n\n[[custom]]\nid = "no-lodash"\npattern = "from [\'\\"]lodash[\'\\"]"\nmessage = "import from lodash-es instead"\nfiles = ["src/**/*.ts"]\nreplace = "from \\"lodash-es\\""',
        },
        {
          defs: [
            [
              "`preset`",
              "Starting level for every rule: `recommended` (default), `strict` or `none`.",
            ],
            [
              "`files.exclude`",
              "Globs to skip, relative to the root. A pattern without a slash matches at any depth.",
            ],
            [
              "`[rules]`",
              'A level per rule, `"error"`, `"warn"` (or `"warning"`) or `"off"`, or a table with `level` and the rule\'s options.',
            ],
            [
              "`[[overrides]]`",
              'Rule levels and options for files matching `files` globs, such as `max-lines = { level = "error", max = 500 }`. Later entries win.',
            ],
            [
              "`[[custom]]`",
              "Your own regex rules. With `replace`, `--fix` rewrites each match.",
            ],
          ],
        },
        "The [configuration guide](/docs/configuration/) explains every key, and each [rule page](/docs/rules/) lists that rule's options.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "The default `pretty` output groups findings by file and underlines the offending text, then prints a summary. In a small project with a broken JSON file, a Python `breakpoint()` and a TypeScript debug call it looks like this:",
        {
          code: checkPretty,
        },
        {
          table: {
            head: ["Format", "What it prints", "Use it for"],
            rows: [
              [
                "`pretty`",
                "Findings grouped by file with source excerpts, then a summary. Colored on a terminal.",
                "Reading in a terminal.",
              ],
              [
                "`compact`",
                "One `path:line:col: level [rule] message` line per finding, then a count line.",
                "Editors, `grep` and quick scripts.",
              ],
              [
                "`json`",
                "An object with `version`, `root`, `filesChecked`, `durationMs`, a `summary` of errors, warnings, fixable and fixes applied, and a `diagnostics` array with rule, severity, path, line, column, end position, message, source line and `fixable`.",
                "Your own tooling.",
              ],
              [
                "`sarif`",
                "A SARIF 2.1.0 log with one run, the rules that fired and their help links.",
                "GitHub code scanning and other SARIF viewers.",
              ],
              [
                "`github`",
                "`::error` and `::warning` workflow commands, then the plain pretty output. When `GITHUB_STEP_SUMMARY` is set, it also appends a table of findings per rule to the job summary.",
                "GitHub Actions annotations on the pull request.",
              ],
              [
                "`junit`",
                "A JUnit XML report with one test case per file that has findings. Errors are failures, warnings go to `system-out`.",
                "CI systems that show test reports.",
              ],
              [
                "`gitlab`",
                "A GitLab Code Quality JSON array with a stable fingerprint per finding. Errors are `major`, warnings `minor`.",
                "GitLab merge request widgets.",
              ],
            ],
          },
        },
        {
          table: {
            head: ["Exit code", "Meaning"],
            rows: [
              [
                "`0`",
                "No errors, and no warnings when `--deny-warnings` is set.",
              ],
              [
                "`1`",
                "At least one error, or a warning with `--deny-warnings`.",
              ],
              [
                "`2`",
                "rasp could not run: an invalid `rasp.toml`, a path that does not exist, `--changed` or `--staged` outside git, a staged file that is missing from the disk, or `--affected` outside a workspace. The reason is printed on stderr after `rasp:`.",
              ],
            ],
          },
        },
        "Colors follow the terminal. Set `NO_COLOR=1` to turn them off, or `FORCE_COLOR=1` to keep them when piping.",
      ],
    },
    {
      title: "In git hooks",
      blocks: [
        "Run it on staged files before each commit with [rasp hooks](/docs/hooks/):",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "rasp"\nrun = "rasp check --staged --deny-warnings"',
        },
        "Then `rasp hooks install` writes the git hook. A failing check blocks the commit and prints the findings:",
        {
          code: checkHook,
        },
      ],
    },
    {
      title: "In CI",
      blocks: [
        "On GitHub Actions, the `pulkitxm/rasp` action installs rasp and puts it on `PATH`. Inside Actions the format switches to `github` by itself, so findings show up as annotations on the pull request:",
        {
          title: ".github/workflows/rasp.yml",
          code:
            "- uses: actions/checkout@v5\n  with:\n    fetch-depth: 0\n- uses: pulkitxm/rasp@v" +
            version +
            "\n  with:\n    run: \"false\"\n- run: rasp check --changed origin/${{ github.base_ref || 'main' }}",
        },
        "To run check together with fmt and lint, use the action's default `ci` pipeline instead. See [CI](/docs/ci/).",
        "On GitLab, write a Code Quality report:",
        {
          title: ".gitlab-ci.yml",
          code: "rasp:\n  script:\n    - rasp check --format gitlab > gl-code-quality.json\n  artifacts:\n    when: always\n    reports:\n      codequality: gl-code-quality.json",
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp",
              text: "Check the whole project with the default preset.",
            },
            {
              command: "rasp --fix",
              text: "Fix trailing whitespace, final newlines, and invisible characters and em-dashes outside of values in place. Line endings and curly quotes are fixed too once you turn on `no-crlf` and `no-smart-quotes`.",
            },
            {
              command: "rasp --changed main",
              text: "Check only the files that differ from `main`, plus untracked files.",
            },
            {
              command: "rasp --staged --deny-warnings",
              text: "Gate a commit on the staged files, failing on warnings too.",
            },
            { command: "rasp src docs", text: "Check two directories only." },
            {
              command: "rasp --rule secrets --rule conflict-markers",
              text: "Run two rules and nothing else.",
            },
            {
              command: "rasp --fix --rule trailing-whitespace",
              text: "Apply one kind of fix across the repository.",
            },
            {
              command: "rasp --format sarif > rasp.sarif",
              text: "Write a SARIF file for code scanning.",
            },
            {
              command: "rasp --format json | jq '.summary'",
              text: "Read the error and warning counts from a script.",
            },
            { command: "rasp -q", text: "Print just the summary line." },
            {
              command: "rasp --affected=origin/main",
              text: "In a monorepo, check only changed packages and their dependents.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp check` covers the file hygiene hooks that projects usually collect from several tools, in one parallel pass over every language:",
        {
          table: {
            head: ["Tool or hook", "rasp rule"],
            rows: [
              [
                "pre-commit-hooks `trailing-whitespace`",
                "[trailing-whitespace](/docs/rules/trailing-whitespace/)",
              ],
              [
                "pre-commit-hooks `end-of-file-fixer`",
                "[final-newline](/docs/rules/final-newline/)",
              ],
              [
                "pre-commit-hooks `mixed-line-ending`",
                "[no-crlf](/docs/rules/no-crlf/)",
              ],
              [
                "pre-commit-hooks `check-merge-conflict`",
                "[conflict-markers](/docs/rules/conflict-markers/)",
              ],
              [
                "pre-commit-hooks `check-json` and `check-toml`",
                "[json-syntax](/docs/rules/json-syntax/) and [toml-syntax](/docs/rules/toml-syntax/)",
              ],
              [
                "pre-commit-hooks `detect-private-key` and `detect-aws-credentials`",
                "[secrets](/docs/rules/secrets/)",
              ],
              [
                "pre-commit-hooks `check-added-large-files`",
                "[max-file-size](/docs/rules/max-file-size/)",
              ],
              [
                "ESLint `no-console` and `no-debugger`",
                "[debug-leftovers](/docs/rules/debug-leftovers/), also for Python, Rust and Ruby",
              ],
            ],
          },
        },
        "These are rasp's own implementations, not ports, so there is no parity number. Each rule page states exactly what it matches. `rasp hooks migrate` maps these pre-commit hooks to `rasp check --rule` for you.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "A file I expected is not checked",
              "It is probably ignored by `.gitignore`, `.raspignore`, `files.exclude` or the built-in excludes, or it is a lockfile, a minified file or binary. Pass the file directly, as in `rasp check path/to/file`: an explicit file is checked even when `.gitignore` or `.raspignore` would skip it. `files.exclude` and the lockfile, minified and binary skips still apply.",
            ],
            [
              "A nested `rasp.toml` is not applied",
              "Config is found from the directory you run rasp in, not per file. Running at the repository root reads only the root config. Run rasp inside the package, or move the settings into an `[[overrides]]` entry in the root config.",
            ],
            [
              "`--rule custom/my-rule` runs nothing",
              "Name custom rules by their bare `id` in `--rule` and in `[[overrides]]`: `--rule my-rule`. Only the output adds the `custom/` prefix.",
            ],
            [
              "`rasp: invalid config ... unknown field`",
              "rasp rejects keys it does not know, so a typo fails loudly. The message lists the accepted keys. A misspelled rule id in `[rules]` or `[[overrides]]` fails the same way with `unknown rule` and the closest id.",
            ],
            [
              "`--staged` misses my latest edit",
              "It selects staged files but reads them from disk. Stage the edit, or use `rasp hooks run pre-commit`, which stashes unstaged changes first.",
            ],
            [
              "`rasp: not inside a git repository`",
              "`--changed` and `--staged` need git. Drop them, or run inside a repository.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/rules/", label: "All rules" },
    { href: "/docs/configuration/", label: "Configuration" },
    { href: "/docs/raspignore/", label: ".raspignore" },
    { href: "/docs/hooks/", label: "Git hooks" },
    { href: "/docs/ci/", label: "CI" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
  ],
};

export default guide;
