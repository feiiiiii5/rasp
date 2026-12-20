import type { CommandGuide } from "../commands";

const article = ["te", "h"].join("");
const verb = ["recie", "ve"].join("");

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp spell` finds misspelled words in code, comments, strings and docs. It uses the typos engine and dictionary compiled into rasp, so it is fast enough to run on every commit and quiet enough to trust: it only flags known misspellings, not every word it does not recognize.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp starts from the same walk as [rasp check](/docs/commands/check/): everything git would track, minus `.gitignore`, `.raspignore` and `files.exclude` in `rasp.toml`, minus binary files. It then applies typos' file policy, so hidden files such as `.github/` are skipped. Each file is split into words, and identifiers are split too, so `" +
          verb +
          "Order` is read as two words. Every word is looked up in typos' list of known misspellings for English.",
        "A word in that list is reported with its correction. When there is exactly one correction, the finding is fixable and `--fix` rewrites it in place. When there are several, rasp lists them and leaves the choice to you.",
        "Because typos only knows common misspellings, it does not flag names, jargon or words in other languages. You do not need to maintain an allow list of project words.",
        "It checks every file typos would, whatever its size, up to 64 MiB. A larger file is skipped with one warning that names its size and the limit. The [max-file-size](/docs/rules/max-file-size/) budget of `rasp check` does not apply.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "In CI or a pre-commit hook, to stop typos in identifiers, user-facing strings and docs before they spread.",
            "Once over an old codebase with `--fix`, to clean up the unambiguous ones in one pass.",
          ],
        },
        "It is not a grammar or prose checker, and it does not learn your vocabulary. For words typos does not know, it says nothing.",
      ],
    },
    {
      title: "Options",
      blocks: [
        "`rasp spell` takes the same options as [rasp check](/docs/commands/check/).",
        { h3: "Choosing files" },
        {
          options: [
            {
              flag: "[PATHS]...",
              text: "Files or directories to check.",
              default: "the project root",
            },
            { flag: "--staged", text: "Only check files staged in git." },
            {
              flag: "--changed [<REF>]",
              text: "Only check files changed since `REF`, plus untracked files.",
              default: "`HEAD`",
            },
            {
              flag: "--affected [<REF>]",
              text: "Only check the workspace packages changed since `REF` and the packages that depend on them.",
              default: "`HEAD`",
            },
            {
              flag: "--config <CONFIG>",
              text: "Use this `rasp.toml` instead of the one found from the current directory.",
            },
          ],
        },
        { h3: "Fixing and output" },
        {
          options: [
            {
              flag: "--fix",
              text: "Replace every misspelling that has exactly one correction.",
            },
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `compact`, `json`, `sarif`, `github`, `junit` or `gitlab`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--deny-warnings",
              text: 'Exit `1` on warnings too, for when you set `typos` to `"warn"`.',
            },
            { flag: "-q, --quiet", text: "Print only the summary line." },
            {
              flag: "--rule <ID>",
              text: "Accepted for symmetry with `rasp check`. The only rule here is `typos`; an id rasp does not know exits `2` with `unknown rule`, as in `rasp check`.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Findings use the rule id `typos` and are errors by default. Change the level in `[rules]`, and turn it off for some files with `[[overrides]]`:",
        {
          code: '[rules]\ntypos = "warn"\n\n[[overrides]]\nfiles = ["docs/**", "fixtures/**"]\nrules = { typos = "off" }',
        },
        {
          defs: [
            [
              "`[rules] typos`",
              '`"error"` (the default), `"warn"` or `"off"`.',
            ],
            [
              "`[[overrides]]`",
              "`files` is a list of globs and `rules` sets `typos` for the matching files. Later overrides win.",
            ],
            [
              "`[files] exclude`",
              "Globs that every rasp command skips, spell included. See [Configuration](/docs/configuration/).",
            ],
          ],
        },
        "To keep one line as it is, add a `rasp-ignore typos` comment on it, or `rasp-ignore-next-line typos` on the line above.",
        "rasp also honors the project's typos config: `_typos.toml`, `typos.toml`, `.typos.toml` or `[tool.typos]` in `pyproject.toml`, with `extend-exclude`, `extend-words` and `extend-ignore-re`. It follows typos' file policy too, so hidden files and lock or certificate files are skipped and misspelled file names are reported, and an existing typos setup gives the same results under `rasp spell`.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "The default output groups findings by file and points at the word:",
        {
          code: `docs/guide.md\n       3:9  error  \`${article}\` should be \`the\` (fixable)  typos\n         │  This is ${article} order service.\n         │          ^^^\n\nsrc/orders.ts\n      1:17  error  \`${verb}\` should be \`receive\` (fixable)  typos\n         │  export function ${verb}Order(id: string) {\n         │                  ^^^^^^^\n\n✗ 2 errors and 0 warnings in 2 files · 2 fixable with --fix\nChecked 2 files in 11ms`,
        },
        "`--format compact` prints one line per finding, for scripts and editors:",
        {
          code: `docs/guide.md:3:9: error [typos] \`${article}\` should be \`the\`\nsrc/orders.ts:1:17: error [typos] \`${verb}\` should be \`receive\`\n2 errors, 0 warnings, 2 files, 13ms`,
        },
        "`--format json` prints a summary and a `diagnostics` array with `rule`, `severity`, `path`, `line`, `column`, `end_line`, `end_column`, `message`, `source` and `fixable` for each finding. `sarif`, `junit` and `gitlab` write the reports CI systems read.",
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
                "rasp could not run, for example because `rasp.toml` is invalid.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "CI and git hooks",
      blocks: [
        "Inside GitHub Actions the format switches to `github` on its own, so findings show up as annotations on the pull request. `spell` is also a built-in step for [pipelines](/docs/pipelines/).",
        { code: '[pipelines.ci]\ntasks = ["check", "fmt", "lint", "spell"]' },
        "In a pre-commit hook, check only what you commit:",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "spell"\nrun = "rasp spell --staged"',
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp spell", text: "Check the whole project." },
            {
              command: "rasp spell --fix",
              text: "Fix every misspelling that has a single correction.",
            },
            {
              command: "rasp spell docs README.md",
              text: "Check only the docs.",
            },
            {
              command: "rasp spell --changed main --format github",
              text: "Check the files changed since `main` and print GitHub annotations.",
            },
            {
              command: "rasp spell --format json > spelling.json",
              text: "Save the findings as JSON.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp spell` replaces typos and codespell. It runs the dictionary and tokenizer of typos-cli 1.53 in process, so its findings are the ones `typos` reports, at the same lines and columns. There is no parity suite in CI for it. `rasp hooks migrate` turns typos and codespell hooks into `rasp spell`.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "codespell config files are not read. Move their words into a typos config, or use `[rules]`, `[[overrides]]`, `files.exclude` and `rasp-ignore` comments.",
            "Only English is checked.",
            "A misspelling with several corrections is reported but never fixed. Pick the right word by hand.",
            "Generated files and vendored code are often full of misspellings you do not own. Exclude them in `.raspignore` or `files.exclude`.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/check/", label: "rasp check" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
    { href: "/docs/configuration/", label: "Configuration" },
    { href: "/docs/hooks/", label: "Git hooks" },
  ],
};

export default guide;
