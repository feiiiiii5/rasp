import type { CommandGuide } from "../commands";
import {
  biomeOptions,
  engines,
  parity,
  prettierOptions,
  sources,
} from "../fmt";
import fmtUnsupported from "../../../../tests/fixtures/docs/fmt-unsupported/output.txt?raw";
import fmtParser from "../../../../tests/fixtures/docs/fmt-parser/output.txt?raw";
import fmtCheck from "../../../../tests/fixtures/docs/fmt-check/output.txt?raw";
import fmtDiff from "../../../../tests/fixtures/docs/fmt-diff/output.txt?raw";

const percentRows = (
  rows: Record<string, { files: number; matched: number; percent: number }>,
) =>
  Object.entries(rows).map(([language, row]) => [
    language,
    String(row.files),
    String(row.matched),
    `${row.percent}%`,
  ]);

const biomeParity = (
  parity as {
    againstBiome?: Record<
      string,
      { files: number; matched: number; percent: number }
    >;
  }
).againstBiome;

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp fmt` formats every supported file in your project in place. Python goes through ruff format, web languages through Prettier-compatible engines compiled into rasp, and other languages through their official formatter at a pinned version. It reads the Prettier, Biome, EditorConfig and ruff settings you already have, so the style of your project does not change when you switch.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp walks the paths you give it, or the project root, and picks a formatter for each file from its extension or name. The walk skips what `.gitignore`, `.raspignore`, `[files] exclude` and `.prettierignore` exclude, plus the files listed with `--ignore-path`. ruff finds the Python files itself, and rasp passes it the paths that `.raspignore` and `[files] exclude` skip, so one exclude list covers every language; `.prettierignore` and `--ignore-path` do not apply to Python. Files no formatter handles are left alone.",
        "One run has two parts. Python files (`.py`, `.pyi`, `.ipynb`) go to ruff's formatter, which runs inside rasp with ruff's own command line parser, so every `ruff format` flag works and the output is what ruff prints. Every other file goes to the engine in the tables below. Python code blocks in a `.md` file, fenced as `python`, `py`, `python3`, `py3`, `pyi` or `pycon`, are formatted by ruff with the settings it would use for that file, as `ruff format` does, and the file still counts once. A fence inside an HTML block, such as one right under a `<div>` with no blank line between them, is raw HTML in Markdown, so rasp leaves it as written. So is a fence that holds a piece copied out of a list or a call, such as `timeout=30,`, because on its own the comma would turn it into a tuple. ruff prints its report for each Python file first, then rasp prints one line per other changed file and one total that counts the files of both parts, so the ✓ or ✗ matches the exit code. The exit code is the higher of the two parts. When a run has only Python files, the output is exactly ruff's, summary included. With `--diff`, or a ruff `--output-format` that is not text, ruff prints its own summary and rasp's total counts only the other files. With `--check --output-format json` or `json-lines`, the whole output is one JSON array, or one object per line, in ruff's shape: ruff's entries for Python files, an `unformatted` entry for each other file that would change and a `failed-to-format` entry for each file rasp could not format, with no text summary.",
        "`rasp fmt --help` lists ruff format's flags, which pass straight through for Python, together with the flags rasp adds for the other languages, such as `--staged`, `--changed`, `-l` and `--stdin-filepath`. Every option is described under Options on this page.",
        { h3: "Engines compiled into rasp" },
        {
          table: {
            head: ["Files", "Engine"],
            rows: engines.map((row) => [row.files, row.engine]),
          },
        },
        "SQL is also compiled in: `.sql` files are rewritten with the layout and keyword case rules of sqruff 0.44.0 that your config enables. Its other fixes can change what a query does, so only `rasp lint --fix` applies them. `rasp fmt` and `rasp lint` leave out what `.sqruffignore` and `.sqlfluffignore` name. `rasp fmt` formats a file statement by statement and has no size limit of its own below 10 MiB. A file with `noqa` comments, settings inside it, a templater, mixed line endings or, if the dialect is ANSI, Athena or Redshift, a backslash is formatted as a whole, and sqruff gives up on such a file when it has more than a few hundred kilobytes. `rasp lint` skips a file larger than 20,000 bytes and prints a warning. If your config sets `large_file_skip_byte_limit`, both follow it; `0` turns the limit off. With `large_file_skip_fail = True` such a file fails the run.",
        "Before rasp writes a SQL file, it reads the old and the new text with a second reader that sqruff has no part in, and compares them word by word: names, values, strings, operators and comments. White space and the case of keywords may differ, and a comma or an operator may move past a comment. When anything else differs, the file stays as it was, rasp names it with the line, and `rasp fmt` ends with exit code 2. A file that sqruff cannot parse also stays as it was and is named in a warning, so check that `dialect` in `.sqruff` is right when you see one. With `--range`, a SQL file stays as it was when formatting only those lines would change the code. In both cases `rasp fmt --check` ends with exit code 2, because it could not check the file.",
        "Go is compiled in too: `.go` files are formatted by a port of gofmt from Go 1.27.5 that gives the same bytes as gofmt, so no Go toolchain is needed.",
        { h3: "Official tools" },
        "For the languages below, rasp runs the official formatter so the bytes match that tool. Tools marked managed are downloaded the first time a matching file is formatted, checked against a SHA-256 built into rasp and cached under your user cache directory, in `~/.cache/rasp/tools` on macOS and Linux. Tools marked toolchain come from your own install, and files of that language are skipped when the tool is not found. Each file's result is kept in rasp's [result cache](/docs/commands/cache/), so a repeat run skips the tool for files that have not changed, until the tool's version, a config file it reads, such as `.editorconfig`, `rustfmt.toml` or `.clang-format`, or an environment variable it reads changes. `RASP_NO_CACHE=1` runs every tool again.",
        {
          table: {
            head: ["Language", "Files", "Formatter", "Source"],
            rows: [
              [
                "Shell",
                "`.sh`, `.bash`, `.ksh`, `.mksh`, `.bats`",
                "shfmt 3.15.0",
                "managed",
              ],
              [
                "Terraform",
                "`.tf`, `.tfvars`, `.tftest.hcl`, `.tfmock.hcl`, `.tfquery.hcl`",
                "terraform fmt 1.17.3",
                "managed",
              ],
              [
                "C, C++, CUDA, Objective-C++",
                "`.c`, `.h`, `.cc`, `.cpp`, `.cxx`, `.hpp`, `.hh`, `.hxx`, `.ipp`, `.inl`, `.mm`, `.cu`, `.cuh` and more",
                "clang-format 23.1.8",
                "managed",
              ],
              [
                "Java",
                "`.java`",
                "google-java-format 2.0.0",
                "managed native build, or the jar on your JDK",
              ],
              ["Protocol Buffers", "`.proto`", "buf format 1.76.0", "managed"],
              ["PHP", "`.php`", "mago 1.66.3", "managed"],
              [
                "Kotlin",
                "`.kt`, `.kts`",
                "ktlint 2.0.0",
                "managed jar, runs on your Java",
              ],
              [
                "Rust",
                "`.rs`",
                "rustfmt, with the edition from `Cargo.toml`",
                "toolchain",
              ],
              ["Swift", "`.swift`", "swift-format", "toolchain"],
              ["Dart", "`.dart`", "dart format", "toolchain"],
              [
                "Ruby",
                "`.rb`, `.rake`, `.gemspec`, `.jbuilder`, `Gemfile`, `Rakefile`, `Podfile` and the other names RuboCop reads, except `.spec`, `.schema` and `.arb`",
                "RuboCop, layout cops only",
                "toolchain",
              ],
            ],
          },
        },
        "See [Languages](/docs/languages/) for the config files each tool reads and the environment variables that point rasp at your own binaries.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "As the one formatter for a repository that mixes languages, instead of Prettier, Biome, ruff, shfmt, gofmt and the rest side by side.",
            "In CI with `--check`, to fail a pull request that is not formatted.",
            "In a pre-commit hook with `--staged`, to format only what you are about to commit.",
            "In an editor with `--stdin-filepath`, to format the buffer you are editing.",
          ],
        },
        "Do not use it to lint. Formatting never reports bugs or style rules beyond layout. Use [rasp lint](/docs/commands/lint/) for that, and [rasp check](/docs/commands/check/) for rasp's own policy rules.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Check instead of write" },
        {
          options: [
            {
              flag: "--check",
              text: "Write nothing. List the files that would change and exit `1` if any would.",
            },
            {
              flag: "--diff",
              text: "Write nothing. Print a unified diff of every change and exit `1` if there is one.",
            },
            {
              flag: "-l, --list-different",
              text: "Write nothing. Print only the paths of files that would change, one per line, for scripts. Python files are listed too, and files that cannot be formatted are reported on stderr.",
            },
          ],
        },
        { h3: "Choosing files" },
        {
          options: [
            {
              flag: "[FILES]...",
              text: "Files or directories to format. `-` reads Python from stdin.",
              default: "the current directory",
            },
            {
              flag: "--staged",
              text: "Only format files staged in git. One that is missing from the disk is named in a warning.",
            },
            {
              flag: "--changed [<REF>]",
              text: "Only format files changed since `REF`, plus untracked files. Write `--changed main` or `--changed=main`.",
              default: "`HEAD` when the flag has no value",
            },
            {
              flag: "--affected [<REF>]",
              text: "Only format the workspace packages changed since `REF` and the packages that depend on them. See [Monorepos](/docs/monorepos/).",
              default: "`HEAD` when the flag has no value",
            },
            {
              flag: "--ignore-path <FILE>",
              text: "Read ignore patterns from this file instead of `.prettierignore`. Repeat it for more files.",
            },
          ],
        },
        { h3: "Configuration" },
        {
          options: [
            {
              flag: "--config <FILE>",
              text: 'With a Prettier, oxfmt or Biome config file, such as `.prettierrc.json`, `.oxfmtrc.json` or `biome.json`, use it for every web file and skip discovery. Anything else goes to ruff: a `pyproject.toml`, a `ruff.toml`, or a single setting such as `--config "indent-width = 2"`.',
            },
            {
              flag: "--no-config",
              text: "Ignore every config file and use the defaults: Prettier's for web files and ruff's for Python.",
            },
          ],
        },
        { h3: "Part of a file" },
        {
          options: [
            {
              flag: "--stdin-filepath <PATH>",
              text: "Read the file from stdin, format it as if it lived at `PATH`, and print the result. The path picks the language and the config. `--stdin-filename` is an alias.",
            },
            {
              flag: "--range <START-END>",
              text: "Only change lines `START` to `END`, such as `10-20`. Needs exactly one file or `--stdin-filepath`. Python uses ruff's range formatting. Other languages are formatted whole and only the changed lines that touch the range are kept.",
            },
            {
              flag: "--range-start <BYTE>, --range-end <BYTE>",
              text: "The same as `--range`, in byte offsets, as Prettier takes them. Give both, with start before end.",
            },
          ],
        },
        { h3: "Logging" },
        {
          options: [
            {
              flag: "--log-level <LEVEL>",
              text: "One of `silent`, `error`, `warn`, `log` or `debug`. `debug` prints which config file each file used.",
              default: "`log`",
            },
            {
              flag: "-q, --quiet",
              text: "Print errors only, on stderr: files that cannot be formatted, including Python files. No per-file lines, ruff report or total.",
            },
            {
              flag: "-s, --silent",
              text: "Print nothing. The exit code still reports the result.",
            },
          ],
        },
        { h3: "Python only" },
        "Every other `ruff format` flag applies to Python files, including `--line-length`, `--target-version`, `--preview`, `--exclude`, `--extend-exclude`, `--exit-non-zero-on-format`, `--no-cache` and `--isolated`. They are listed in the reference at the bottom of this page.",
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings are resolved per file from the nearest config. From lowest to highest precedence:",
        { numbered: [...sources].reverse() },
        "The `[fmt]` table in `rasp.toml` takes Prettier's options in snake case. Top-level keys apply to every language, a language table applies to one, and `[[fmt.overrides]]` applies to the files that match its globs.",
        {
          code: '[fmt]\nprint_width = 100\nsingle_quote = true\n\n[fmt.python]\nprint_width = 88\n\n[fmt.javascript]\nsemi = false\n\n[[fmt.overrides]]\nfiles = ["legacy/**"]\noptions = { tab_width = 4 }\n\n[fmt.shell]\nindent = 4\nswitch_case_indent = true\n\n[fmt.go]\nsimplify = true\n\n[fmt.java]\nstyle = "aosp"',
        },
        {
          defs: [
            [
              "`[fmt]`",
              "Options for every file: `print_width`, `tab_width`, `use_tabs`, `end_of_line`, `single_quote`, `semi`, `trailing_comma` and the rest of the Prettier options in the table below, in snake case.",
            ],
            [
              "`[fmt.javascript]`, `[fmt.json]`, `[fmt.css]`, `[fmt.markdown]`, `[fmt.html]`, `[fmt.yaml]`, `[fmt.toml]`, `[fmt.graphql]`",
              "The same options for one language group. They win over `[fmt]`.",
            ],
            [
              "`[fmt.python]`",
              "`print_width`, `tab_width`, `use_tabs`, `single_quote` and `end_of_line` become ruff's `line-length`, `indent-width`, `indent-style`, `quote-style` and `line-ending`. The same keys at the top of `[fmt]` reach Python too, and `[fmt.python]` wins over them. They are passed as ruff overrides, so they win over `ruff.toml` and `pyproject.toml`.",
            ],
            [
              "`[[fmt.overrides]]`",
              "`files` is a list of globs, `exclude_files` a list of globs to leave out of it, and `options` a table of options for the matching files. Later overrides win.",
            ],
            [
              "`[fmt.shell]`",
              "shfmt flags: `indent` (`-i`), `binary_next_line` (`-bn`), `switch_case_indent` (`-ci`), `space_redirects` (`-sr`), `keep_padding` (`-kp`), `func_next_line` (`-fn`), `simplify` (`-s`), `minify` (`-mn`) and `language_dialect` (`-ln`: `auto`, `bash`, `posix`, `mksh`, `bats` or `zsh`). With none set, shfmt reads `.editorconfig` as it does on its own.",
            ],
            ["`[fmt.go]`", "`simplify = true` runs `gofmt -s`."],
            [
              "`[fmt.java]`",
              '`style` is `google` or `aosp`; without it, rasp follows the google-java-format setup in your Maven or Gradle build. `sort_imports`, `remove_unused_imports`, `reflow_long_strings` and `format_javadoc` default to `true`; set one to `false` to skip that step. `runtime = "jvm"` runs the jar on your JDK instead of the native build.',
            ],
          ],
        },
        "In a monorepo, a `rasp.toml` inside a package inherits the `[fmt]` settings of the ones above it. See [Configuration](/docs/configuration/).",
        { h3: "Prettier options" },
        {
          table: {
            head: ["Option", "Supported by"],
            rows: prettierOptions.map((row) => [
              `\`${row.option}\``,
              row.support,
            ]),
          },
        },
        "A `parser` in the config, or in one of its `overrides`, picks the formatter as it does in Prettier. A `parser` for the whole config only reaches files of its own language: with `typescript`, YAML, JSON and Markdown files keep their own formatter, where Prettier would write TypeScript into them. Here `lerna.json` is formatted the way `json-stringify` prints it, a `.css` file as SCSS, and a Lightning Web Components template is left alone:",
        {
          code: fmtParser,
        },
        { h3: "Biome formatter options" },
        "In a project with a `biome.json` or `biome.jsonc`, rasp formats JavaScript, TypeScript, JSON, CSS and GraphQL with Biome's own formatter crates. A file Biome does not format, such as SCSS, Vue, Markdown or a file the Biome config ignores, takes the nearest Prettier config instead, as a project that runs both tools does. Without one, rasp formats SCSS, Less, HTML, Vue and Svelte with Biome's settings and leaves the rest alone.",
        {
          table: {
            head: ["Option", "Handling"],
            rows: biomeOptions.map((row) => [`\`${row.option}\``, row.support]),
          },
        },
        "An option rasp cannot honor is reported as a warning on stderr, and the rest of the config still applies:",
        {
          code: fmtUnsupported,
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "`rasp fmt --check` in a project with two Python files and five web files prints ruff's report for the Python file that needs formatting, then one line per web file with the lines added and removed, then a total for all seven files:",
        {
          code: fmtCheck,
        },
        "Without `--check` the same lines read `formatted README.md  +2 -2` and the files are written. `--diff` prints a unified diff above the summary:",
        {
          code: fmtDiff,
        },
        {
          table: {
            head: ["Exit code", "Meaning"],
            rows: [
              ["`0`", "Every file is formatted, or was formatted."],
              [
                "`1`",
                "With `--check`, `--diff` or `-l`, at least one file would change.",
              ],
              [
                "`2`",
                "A file could not be formatted, for example because it does not parse, a Prettier or Ruff config could not be loaded, or a usage error such as `--range` with more than one file. Prettier exits `2` in the same cases.",
              ],
            ],
          },
        },
        "A file that is not UTF-8 text, such as a README saved as UTF-16, is left untouched with one line like `warning: README.md could not be read as UTF-8 text, so it was left unformatted`, and does not change the exit code.",
      ],
    },
    {
      title: "CI and git hooks",
      blocks: [
        "In CI, run `rasp fmt --check`. The built-in `fmt` step of [rasp run](/docs/commands/run/) does exactly that, and it is part of the default `ci` pipeline.",
        { code: "rasp fmt --check" },
        "In a pre-commit hook, format the staged files and let rasp stage the result again. With [rasp hooks](/docs/hooks/), fixed files are re-staged for you:",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "fmt"\nrun = "rasp fmt {staged_files}"',
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp fmt", text: "Format the whole project in place." },
            {
              command: "rasp fmt --check",
              text: "Fail when any file is not formatted, without writing anything.",
            },
            {
              command: "rasp fmt --diff src",
              text: "Show what would change under `src`.",
            },
            {
              command: "rasp fmt -l",
              text: "Print only the paths of unformatted files.",
            },
            {
              command: "rasp fmt --changed main",
              text: "Format only the files changed since `main`, plus untracked files.",
            },
            {
              command: "rasp fmt --range 2-2 src/app.ts",
              text: "Format only line 2 of one file.",
            },
            {
              command: "cat src/app.ts | rasp fmt --stdin-filepath src/app.ts",
              text: "Format a buffer from stdin with the config that applies to `src/app.ts`.",
            },
            {
              command: "rasp fmt --check --log-level debug",
              text: "See which config file each file was formatted with.",
            },
            {
              command: "rasp fmt --config .prettierrc.json",
              text: "Use one Prettier config for every web file, ignoring the others.",
            },
            {
              command: 'rasp fmt --config "indent-width = 2" scripts',
              text: "Pass a one-off ruff setting for the Python files under `scripts`.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp fmt` replaces Prettier, Biome's formatter, ruff format and Black, shfmt, gofmt, terraform fmt, clang-format, google-java-format, buf format, mago, ktlint's formatter, rustfmt, swift-format, dart format and sqruff fix, all behind one command.",
        "Python and the official tools match their originals exactly, because they are the originals: ruff 0.17.7 runs in process, and the managed tools are the official release binaries. Go files are formatted by a port of gofmt. CI checks each of them against the real tool on Linux, macOS and Windows.",
        `The web engines are compiled reimplementations, so parity is measured. ${"`scripts/fmt-parity.mjs`"} formats ${parity.corpus} and counts a file as matching when rasp's output is byte for byte what Prettier ${parity.prettier} prints with default options.`,
        {
          table: {
            head: ["Language", "Files", "Matched", "Same as Prettier"],
            rows: percentRows(parity.againstPrettier),
          },
        },
        ...(biomeParity
          ? [
              `The same corpus against Biome ${parity.biome} with a default ${"`biome.json`"}:`,
              {
                table: {
                  head: ["Language", "Files", "Matched", "Same as Biome"],
                  rows: percentRows(biomeParity),
                },
              },
            ]
          : []),
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "A second `rasp fmt` changes nothing. When a file changes, rasp formats the result again until the text settles and writes the settled text, so `rasp fmt --check` passes right after `rasp fmt`. A file that is already formatted takes one pass. Python files and notebooks always take one pass, written by Ruff's own formatter. This matters where the reference formatter changes its own output when run again: rasp then gives what repeated runs of that formatter end at, not what its first run gives. Known cases: Prettier 3.10.3 puts some member chains and parameter lists it broke one item per line back together on its second pass, google-java-format 2.0.0 re-indents the continuation of a long string it split, and clang-format 23.1.8 moves comments inside multi-line macros.",
            "When a formatter alternates between several texts, rasp always writes the same one, the shortest. A file that still changes after 16 passes, or whose formatted text its own formatter rejects, is left as it was and reported.",
            "A formatter that runs past [`[limits]`](/docs/configuration/#limits), 120 seconds or 4096 MiB per file by default, is stopped and its file is reported as `skipped` without failing the run. Vendored folders (`vendor`, `Vendor`, `third_party`, `third-party`, `external`) are not formatted unless `[files] vendored = true` or they are a Java or Kotlin package.",
            "Django and Jinja tags and the expressions of TYPO3 Fluid templates in HTML files are written back exactly as they were, where Prettier splits or joins them. A page whose tags cannot be kept stays as written.",
            "`experimentalTernaries`, `insertPragma` and `plugins` from a Prettier config are not supported. rasp prints a warning and ignores them. A `parser` that rasp has no formatter for (`lwc`, `glimmer`, or `svelte` on a file that is not `.svelte`) leaves the file as written, with a warning.",
            "An HTML page with server code, such as `<% %>` in ERB and EJS or the `% if` lines of Mako, stays as written, and so does one with FreeMarker or Velocity directives. The same goes for a page of October CMS or Winter CMS, whose settings above the `==` line are no HTML. A warning names the page.",
            'Prettier configs written in JavaScript are read without running them when they are built from object and array literals, local constants, `require()` and `import` of other config files or of a shared config package in `node_modules`, spreads, destructuring (`const { plugins, ...config } = require("../.prettierrc.js")`), `export default` of a constant, `export { default } from`, member access, `??` and `||`, `String.raw`, and TypeScript `satisfies` and `as`. Plugins given as objects are noted and ignored, like plugin names.',
            'In Markdown, MkDocs admonitions, collapsible blocks and content tabs (`!!! note`, `??? tip`, `=== "Tab"`) keep their indented text as written. Pages under the `docs_dir` of a `mkdocs.yml` or `zensical.toml` indent the content of list items by four spaces, which is what MkDocs and Zensical need to nest it, and so does any page with such a block inside a list item.',
            "Markdown code between the Liquid tags `{% highlight %}` and `{% endhighlight %}`, or between `{{< highlight >}}` and `{{< /highlight >}}` in Hugo, stays as written.",
            "A config that computes its options, such as one that calls a function, is evaluated with `node` the way Prettier loads it, once per config file per run. Without `node` on `PATH`, rasp reports that config once, with a hint, and exits 2.",
            "rasp points ruff's own cache at the `ruff` folder of its cache directory, so nothing is written to `.ruff_cache` in the project. `rasp cache stats` shows its size and `rasp cache clean` removes it.",
            "The first run that meets a managed language downloads its formatter, so it is slower. Downloads are retried, and files whose tool cannot be downloaded fail with exit `2` while the rest are formatted; [Downloads and offline use](/docs/languages/#how-tools-are-installed) explains both, and `RASP_OFFLINE=1`. Set `RASP_TOOLS_DIR` to cache tools somewhere you can save between CI runs.",
            "Flow files, JavaScript with an `@flow` or `@noflow` pragma in its leading comments, are refused with `Flow is not supported` and left unchanged, because rasp has no Flow parser. The run exits `2`, like any file that cannot be formatted.",
            "A YAML file that only ERB completes, such as a Rails `config/database.yml` with `<% if %>` lines, stays as written when it parses without its tags. So does a YAML file where formatting would change the Ruby inside a tag or move a line that holds only ERB tags or a tag that writes line breaks of its own, and one with `<% %>` control lines that formatting would change. The quotes around a `<%= %>` value stay as written. rasp names each such file, and `--check` fails on it as not checked; list it in `.prettierignore` to skip it.",
            "A file that does not parse is reported as an error and left unchanged. The other files are still formatted. In a Svelte component, a script, a style or an expression that does not parse stays as written while the rest of the component is formatted, and a warning names the file. TypeScript that breaks only a rule the type checker enforces, such as a method body inside `declare class` or `export =` inside a namespace, is formatted, as Prettier does; a body on a `declare function` or an initializer on `declare let` is still refused, also as Prettier does. One case goes the other way: rasp formats `declare async function f(): Promise<void>;`, which Prettier refuses.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/lint/", label: "rasp lint" },
    { href: "/docs/languages/", label: "Languages" },
    { href: "/docs/configuration/", label: "Configuration" },
    { href: "/docs/hooks/", label: "Git hooks" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
