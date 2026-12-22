import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Translations and audits",
  lead: "`rasp i18n` keeps every locale of your app in step with the source locale. It finds your locale files on its own, checks them as a CI gate, moves hardcoded strings out of components, splits catalogs that grew too large and hands missing translations to a coding agent CLI, validating every reply before it writes it.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp walks the project with the same file walker as `rasp check`, so `.gitignore`, `.raspignore`, `[files] exclude` and `[i18n] exclude` apply. Files that differ only by locale are grouped into a bundle, such as `messages/{locale}.json` or `public/locales/{locale}/{namespace}.json`. The locale can sit in the file name, in a directory, in an Android `values-xx` folder or in an Apple `xx.lproj` folder.",
        "It reads JSON, YAML, gettext PO and POT, Flutter ARB, XLIFF 1.2 and 2.0, Android `strings.xml`, Apple `.strings` and `.xcstrings` catalogs. It detects next-intl, react-i18next and i18next, vue-i18n, Lingui, FormatJS, Flutter and Rails from your dependencies and config files.",
        "The source locale is the one every other locale is compared to. rasp takes it from `[i18n] source`, then from the file itself (XLIFF, String Catalogs, a `.pot` template), then from framework config such as `defaultLocale`, `sourceLocale`, `fallbackLng` or `template-arb-file`, then English if it exists, then the locale with the most keys.",
        "For usage checks, rasp parses JavaScript, TypeScript, JSX and the script blocks of Vue and Svelte files with the oxc parser and records every translation call, so comments and look-alike strings never count. It also reads Flutter, Rails, Android and SwiftUI lookups.",
      ],
    },
    {
      title: "Subcommands",
      blocks: [
        {
          table: {
            head: ["Command", "What it does"],
            rows: [
              [
                "`rasp i18n check`",
                "Compares every locale with the source locale and code usage with the catalogs. Exits `1` on errors.",
              ],
              [
                "`rasp i18n extract`",
                "Finds hardcoded user-facing text in JSX, TSX, Vue and Svelte. With `--write` it rewrites the text to translation calls and adds the keys to the source locale.",
              ],
              [
                "`rasp i18n split`",
                "Splits one large locale JSON file into namespace files by key prefix or by the route that uses each key.",
              ],
              [
                "`rasp i18n merge`",
                "Joins a directory of namespace files back into one locale file in the original key order.",
              ],
              [
                "`rasp i18n translate`",
                "Collects what is missing or broken, sends it to a coding agent CLI or prints the prompt, and writes only replies that pass the same checks.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "Run `rasp i18n check` in CI so a pull request cannot ship a missing key, a dropped placeholder or a plural form a locale needs.",
            "Run `rasp i18n extract` when you start translating an app that has text written straight into components.",
            "Run `rasp i18n split` when one catalog has grown so large that every page loads every string.",
            "Run `rasp i18n translate` to fill gaps with the coding agent CLI you already use, or with `--print-prompt` and `--apply` to work with any tool you like.",
          ],
        },
        "It does not translate on its own and it does not call a translation API. It does not add imports or hooks such as `useTranslations` to the files `extract` rewrites; you add those once per component.",
      ],
    },
    {
      title: "rasp i18n check",
      blocks: [
        "Every finding has a rule id under `i18n/`, a level and the exact line and column in the file. The levels below are the defaults; change them in `[i18n.rules]`.",
        {
          table: {
            head: ["Rule", "Default", "Reports"],
            rows: [
              [
                "`missing-key`",
                "error",
                "A source key that a locale lacks, including the i18next plural keys each locale needs.",
              ],
              [
                "`missing-file`",
                "error",
                "A namespace file of the source locale with no counterpart in a locale.",
              ],
              [
                "`extra-key`",
                "warning",
                "A key the source locale does not define.",
              ],
              ["`empty-value`", "error", "An empty message."],
              [
                "`placeholder-mismatch`",
                "error",
                "Placeholders that differ from the source: `{name}`, `{n, number}`, `{{name}}`, `%s`, `%1$d`, `%@`, `%(name)s`, `%{name}` and `$t(key)`.",
              ],
              [
                "`plural-forms`",
                "error",
                "A plural in a target locale that lacks a CLDR plural category that locale needs. Source plurals only need to be valid.",
              ],
              [
                "`select-mismatch`",
                "error",
                "ICU select branches that differ from the source.",
              ],
              [
                "`markup-mismatch`",
                "error",
                "HTML or rich-text tags such as `<b>` or `<0>` that differ from the source.",
              ],
              [
                "`untranslated`",
                "warning",
                "A value identical to the source text in another language.",
              ],
              [
                "`fuzzy`",
                "warning",
                "A gettext fuzzy entry, or an XLIFF or String Catalog entry that needs review.",
              ],
              [
                "`duplicate-key`",
                "error",
                "A key defined twice in a file or a namespace.",
              ],
              [
                "`key-naming`",
                "warning",
                "Empty key segments, stray whitespace, or a key that breaks `key-style` or `key-pattern`.",
              ],
              [
                "`invalid-message`",
                "error",
                "A message that is not valid ICU MessageFormat.",
              ],
              [
                "`parse-error`",
                "error",
                "A locale file that cannot be parsed.",
              ],
              [
                "`undefined-key`",
                "error",
                "A key used in code that no source locale defines.",
              ],
              ["`unused-key`", "warning", "A source key that no code uses."],
            ],
          },
        },
        {
          options: [
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `compact`, `json`, `sarif`, `github`, `junit` or `gitlab`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--deny-warnings",
              text: "Exit `1` when there are warnings, not only errors.",
            },
            {
              flag: "-q, --quiet",
              text: "Print only the problem count, without findings or the timing line. `json`, `sarif`, `junit` and `gitlab` print in full, and `github` keeps its annotations.",
            },
            {
              flag: "--no-usage",
              text: "Skip the code scan, so `undefined-key` and `unused-key` are not reported.",
            },
            {
              flag: "--locale <LOCALE>",
              text: "Only check these locales. Repeat the flag for more.",
            },
            {
              flag: "--config <CONFIG>",
              text: "Read this `rasp.toml` instead of the one found from the current directory.",
            },
          ],
        },
      ],
    },
    {
      title: "rasp i18n extract",
      blocks: [
        "`extract` parses JSX and TSX with oxc and scans Vue and Svelte templates. It reports text nodes and user-facing attributes: `alt`, `title`, `placeholder`, `aria-label`, `aria-description`, `aria-placeholder`, `aria-roledescription`, `aria-valuetext`, `label` and `summary`. Text inside `code`, `pre`, `kbd`, `samp`, `var`, `script`, `style` and translation components such as `Trans` and `FormattedMessage` is skipped, and so are test, spec, story and `.d.ts` files.",
        'Each key is the file name plus the first words of the text in camelCase, such as `login.signIn` for `Sign in` in `login.tsx`. Generic file names such as `page`, `index` or `layout` use the nearest meaningful folder instead. Inside a component whose `t` is bound to a namespace, such as `const t = useTranslations("cart")`, the key goes under that namespace and the call uses the relative key: `t("saveChanges")` for `cart.saveChanges`. Text under a namespace built at runtime is listed as skipped, with a note to extract it by hand. Text that already exists in the source locale reuses its key. Text mixed with simple expressions becomes one ICU message, so `Welcome back, {user.name}!` turns into `{t("login.welcomeBack", { name: user.name })}`.',
        {
          options: [
            {
              flag: "[PATHS]...",
              text: "Files or directories to scan.",
              default: "the project root",
            },
            {
              flag: "--write",
              text: "Rewrite the files to translation calls and add the new keys to the source locale file.",
            },
            {
              flag: "--check",
              text: "Exit `1` when hardcoded strings are found. Use it in CI after the first extraction.",
            },
            {
              flag: "--catalog <CATALOG>",
              text: "The locale file that receives new keys.",
              default: "the source locale file",
            },
            {
              flag: "--function <FUNCTION>",
              text: "The translation function to write in JSX. Vue templates always use `$t`.",
              default: "`t`",
            },
            {
              flag: "--json",
              text: "Print the findings as JSON, with the proposed key and replacement for each.",
            },
            { flag: "--config <CONFIG>", text: "Path to a `rasp.toml`." },
          ],
        },
      ],
    },
    {
      title: "rasp i18n split and merge",
      blocks: [
        "`split` writes one JSON file per namespace into a folder named after the file, so `messages/en.json` becomes `messages/en/home.json`, `messages/en/cart.json` and so on. It records the original key order in `.rasp-split.json` in that folder, which `merge` uses to rebuild the file exactly. Keys with no namespace at the chosen depth go to `_root.json`.",
        "With `--by route`, each key goes to the Next.js, SvelteKit or Remix route that uses it, found by scanning `app`, `pages` and `routes` folders. Keys used by more than one route, or by no route, go to `common.json`. Route files keep full key paths.",
        { h3: "split options" },
        {
          options: [
            { flag: "<FILE>", text: "The locale JSON file to split." },
            {
              flag: "--by <BY>",
              text: "`prefix` groups keys by their leading segments. `route` groups them by the route that uses them.",
              default: "`prefix`",
            },
            {
              flag: "--depth <DEPTH>",
              text: "How many leading key segments name a namespace.",
              default: "`1`",
            },
            {
              flag: "--out <OUT>",
              text: "Folder for the namespace files.",
              default: "a folder named after the file",
            },
            {
              flag: "--keep-prefix",
              text: "Keep the full key path inside each namespace file.",
            },
            {
              flag: "--all-locales",
              text: "Split the matching file of every other locale the same way.",
            },
            {
              flag: "--remove",
              text: "Delete the original file after splitting.",
            },
            { flag: "--dry-run", text: "Print the plan and write nothing." },
          ],
        },
        { h3: "merge options" },
        {
          options: [
            { flag: "<DIR>", text: "The folder of namespace JSON files." },
            {
              flag: "--out <OUT>",
              text: "The output file.",
              default: "the folder name with `.json`",
            },
            {
              flag: "--keep-prefix",
              text: "Say that the files already hold full key paths, as written by `split --keep-prefix` or `--by route`.",
            },
            {
              flag: "--dry-run",
              text: "Print the merged JSON and write nothing.",
            },
          ],
        },
      ],
    },
    {
      title: "rasp i18n translate",
      blocks: [
        "`translate` collects missing, empty and fuzzy messages, and translations that fail a placeholder, plural, select or markup check, which it sends with their current text and the problem. With `--include-untranslated` it also sends values that are identical to the source.",
        "It builds a prompt that lists the rules for placeholders, ICU structure and tags, the CLDR plural categories of each target locale, your glossary and your instructions, and asks for one JSON object of translations. The reply is checked with the same rules as `rasp i18n check`. A translation that drops a placeholder, a tag or a plural category is rejected and not written. When several apps of a repository use the same key for different texts, each key is sent with the path of its file, so every app gets its own translation. After writing, rasp runs the check again and prints the summary.",
        "In a terminal it asks which locales and keys to translate and which agent to use. With `--yes`, when the `CI` variable is set, or when stdin or stdout is not a terminal, it never asks and needs `--agent` or `[i18n.translate] agent`. Known coding agent CLIs found on `PATH` are `claude`, `codex`, `gemini`, `cursor-agent`, `opencode`, `qwen`, `copilot` and `amp`. You can add any other command under `[i18n.translate.agents]`.",
        {
          options: [
            { flag: "--agent <AGENT>", text: "The agent to run, by name." },
            { flag: "--locale <LOCALE>", text: "Only these locales." },
            {
              flag: "--key <GLOB>",
              text: "Only keys matching these globs, such as `login.*`.",
            },
            {
              flag: "--include-untranslated",
              text: "Also retranslate values identical to the source.",
            },
            {
              flag: "--skip-fuzzy",
              text: "Leave values marked fuzzy or needing review alone.",
            },
            {
              flag: "--print-prompt",
              text: "Print the prompt and exit. No agent is needed.",
            },
            {
              flag: "--apply <FILE>",
              text: "Validate and write a reply saved in a file instead of running an agent. The reply can be bare JSON or text with a fenced JSON block.",
            },
            {
              flag: "--dry-run",
              text: "Validate and report, but write nothing.",
            },
            { flag: "-y, --yes", text: "Run without prompts, for CI." },
            {
              flag: "--batch-size <BATCH_SIZE>",
              text: "Keys per agent call.",
              default: "`150`",
            },
            {
              flag: "--list-agents",
              text: "List the agents found on `PATH` and those you configured, then exit.",
            },
            { flag: "--json", text: "Print the result as JSON." },
            { flag: "--config <CONFIG>", text: "Path to a `rasp.toml`." },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Every setting lives under `[i18n]` in `rasp.toml`. Unknown keys are rejected with exit code `2`. The full list of keys, with an explanation of each, is on the [Translations guide](/docs/i18n/#configuration-reference).",
        {
          code: '[i18n]\nsource = "en"\nlocales = ["de", "fr"]\nexclude = ["legacy/**"]\nallow-untranslated = ["OK", "Email"]\nkey-style = "camelCase"\n\n[i18n.rules]\nunused-key = "error"\nuntranslated = "off"\n\n[i18n.usage]\nignore-unused = ["errors.*"]\n\n[i18n.translate]\nagent = "codex"\ninstructions = "Use the informal register."',
        },
        'Rule names in `[i18n.rules]` are written without the `i18n/` prefix. Each takes `"error"`, `"warn"` or `"off"`.',
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "`check` prints findings grouped by file, then a coverage line per bundle and locale:",
        {
          code: 'messages/de.json\n       1:1  error  de is missing `cart.checkout` (en: "Check out")  i18n/missing-key\n         │  {\n         │  ^\n       4:6  error  `home.greeting`: placeholders differ from the source: missing `{name}`  i18n/placeholder-mismatch\n         │  "greeting": "Hallo!"\n         │   ^^^^^^^^\n\n✗ 2 errors and 0 warnings in 1 file\nChecked 2 files in 61ms\n\nmessages/{locale}.json (next-intl)  source en\n  de           66.7%  2/3 translated',
        },
        {
          table: {
            head: ["Command", "Exit 0", "Exit 1", "Exit 2"],
            rows: [
              [
                "`check`",
                "No errors, or only warnings without `--deny-warnings`.",
                "Errors, or warnings with `--deny-warnings`.",
                "Invalid config or arguments.",
              ],
              [
                "`extract`",
                "Always, unless `--check` finds strings.",
                "`--check` found hardcoded strings.",
                "Invalid config or a path that does not exist.",
              ],
              [
                "`translate`",
                "Every translation was written or validated.",
                "At least one translation was rejected.",
                "No agent given in CI, an unknown agent, or an unreadable reply.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp i18n check",
              text: "Check every locale against the source locale and code usage.",
            },
            {
              command: "rasp i18n check --format github --deny-warnings",
              text: "Fail a GitHub Actions job on any finding and annotate the pull request.",
            },
            {
              command: "rasp i18n check --locale de --no-usage",
              text: "Check only German, without scanning code.",
            },
            {
              command: "rasp i18n extract",
              text: "List hardcoded strings with the key each would get.",
            },
            {
              command: "rasp i18n extract --write src/app",
              text: "Rewrite hardcoded strings under `src/app` to `t()` calls and add the keys to the source locale.",
            },
            {
              command: "rasp i18n extract --check",
              text: "Fail CI when new hardcoded strings appear.",
            },
            {
              command: "rasp i18n split messages/en.json --all-locales",
              text: "Split every locale into one file per top-level key.",
            },
            {
              command: "rasp i18n split messages/en.json --by route --dry-run",
              text: "Preview a split by the route that uses each key.",
            },
            {
              command: "rasp i18n merge messages/en",
              text: "Join `messages/en/*.json` back into `messages/en.json`.",
            },
            {
              command: "rasp i18n translate --print-prompt > prompt.md",
              text: "Save the prompt to paste into any tool you like.",
            },
            {
              command: "rasp i18n translate --apply reply.md --dry-run",
              text: "Validate a saved reply without writing it.",
            },
            {
              command: "rasp i18n translate --agent codex --locale fr --yes",
              text: "Translate missing French strings with the codex CLI, without prompts.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp i18n` replaces the hand-written scripts that diff locale files, separate locale linters per framework, and one-off extraction tools. One command covers every catalog format above, and the same checks gate both CI and agent translations. It is not a port of another tool, so there is no parity number; its behavior is covered by rasp's own test suite.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "`! no locale files found` means discovery found no catalogs; set `[i18n] paths` when your files use a custom layout. `unknown locale X; found ...` with exit `2` means `--locale` named a locale that does not exist.",
            "A key built at run time, such as a template literal, is reported as dynamic and marks every key under its static prefix as used. Fully dynamic keys cannot be checked.",
            "Unused keys are reported only once at least one key in code resolves, so a project whose calls rasp cannot read does not report every key as unused. Add custom function names to `[i18n.usage] functions`.",
            "`split` and `merge` work on JSON catalogs only.",
            "`extract` does not add imports or translation hooks. Add `useTranslations` or your framework's equivalent to each component it rewrites.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/i18n/", label: "Translations guide" },
    { href: "/docs/agents/", label: "Coding agents" },
    { href: "/docs/ci/", label: "CI" },
    { href: "/docs/pipelines/", label: "Pipelines" },
  ],
};

export default guide;
