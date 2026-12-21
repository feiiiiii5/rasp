import type { CommandGuide } from "../commands";
import doctorNext from "../../../../tests/fixtures/docs/doctor-next/output.txt?raw";

const config = `[doctor]
packs = ["rasp/strict@^1", "rasp/react@^1", "./packs/team.json"]
fail-on = "error"
min-score = 80

[doctor.rules]
"eslint/no-console" = "off"
"react/no-array-index-key" = "warn"
"ruff/T201" = "error"`;

const teamPack = `{
  "$schema": "https://rasp.pulkit.page/schemas/doctor-pack-v1.json",
  "schemaVersion": 1,
  "name": "acme/team",
  "version": "1.0.0",
  "minRasp": "0.1.5",
  "extends": ["rasp/strict@^1"],
  "oxlint": { "rules": { "eslint/no-console": "error" } },
  "overrides": [
    { "files": ["legacy/**"], "rules": { "max-lines": "off" } }
  ],
  "ignorePatterns": ["**/fixtures/**"],
  "custom": [
    {
      "id": "acme/no-legacy-api",
      "pattern": "legacyFetch\\\\(",
      "message": "Use the v2 API client",
      "level": "warn"
    }
  ],
  "meta": { "acme/no-legacy-api": { "category": "architecture" } }
}`;

const lock = `version = 1

[[pack]]
spec = "rasp/strict@^1"
name = "rasp/strict"
version = "1.1.0"
url = "https://rasp.pulkit.page/doctor/v1/packs/rasp/strict/1.1.0.json"
sha256 = "6ef3ff4fe056cafd42a5b02a108ffe05134996f5e9a06df882f53b1099a4d2d7"
signer = "rasp-2026"`;

const urlConfig = `[doctor]
packs = [
  "rasp/strict@^1",
  { url = "https://packs.acme.dev/team.json", token-env = "ACME_PACKS_TOKEN", key = "keys/acme.pem" },
]`;

const sarif = `- run: rasp doctor --format sarif > doctor.sarif
- uses: github/codeql-action/upload-sarif@v3
  with:
    sarif_file: doctor.sarif`;

const pullRequests = `name: doctor

on:
  pull_request:

permissions:
  contents: read
  pull-requests: write
  checks: write

concurrency:
  group: doctor-\${{ github.ref }}
  cancel-in-progress: true

jobs:
  doctor:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 2
      - uses: pulkitxm/rasp@v0
        with:
          run: false
          doctor: true
          doctor-args: --min-score 80`;

const comment =
  "<!-- rasp-doctor -->\n## rasp doctor: 80/100 Good (+6 against main @ a1226be)\n\n| Category | main | This PR | Change | New findings |\n| --- | ---: | ---: | ---: | ---: |\n| Security | 100 | 100 |  | 0 |\n| Correctness | 86 | 100 | +14 | 0 |\n| State and effects | 100 | 100 |  | 0 |\n| Accessibility | 100 | 100 |  | 0 |\n| Performance | 86 | 80 | -6 | 1 |\n| Architecture | 100 | 100 |  | 0 |\n| Maintainability | 100 | 100 |  | 0 |\n| Dead code | 100 | 100 |  | 0 |\n\n### New errors\n\n- `app/sale/page.tsx:5` **error** `react/no-array-index-key`: Usage of Array index in keys is not allowed: Use a unique data-dependent key to avoid unnecessary rerenders\n\n1 finding fixed by this PR.\n\nGate failed: 1 new error. With a base, the gate counts only new findings, and --min-score checks this PR's score.";

const guide: CommandGuide = {
  group: "Check and fix",
  lead: "`rasp doctor` gives a project a health score from 0 to 100 and lists what to fix, grouped into security, correctness, state and effects, accessibility, performance, architecture, maintainability and dead code. It runs rasp's native rules, oxlint, ruff and SwiftLint with strict settings from [rule packs](/docs/doctor/rules/). Packs are data files, so the rules can change without a new rasp release.",
  sections: [
    {
      title: "How it works",
      blocks: [
        { h3: "Packs" },
        "A pack lists rules for each engine, their levels and options, and a category for each rule. rasp ships the four official packs built in, and each one applies only when the project matches its condition:",
        {
          table: {
            head: ["Pack", "Applies when", "Adds"],
            rows: [
              [
                "`rasp/strict`",
                "always",
                "Native rules for secrets, conflict markers, invisible Unicode, whitespace and broken JSON or TOML; oxlint with the eslint, typescript, unicorn, oxc, import, promise and vitest plugins; ruff with every rule except a measured list of noisy ones.",
              ],
              [
                "`rasp/react`",
                "a `package.json` lists `react`",
                "React, React Hooks and jsx-a11y rules, including the React Compiler checks for state and effects.",
              ],
              [
                "`rasp/next`",
                "a `package.json` lists `next`, or there is a `next.config.*`",
                "Next.js rules. Route files such as `app/**/page.tsx` and `layout.tsx` may export a default.",
              ],
              [
                "`rasp/swift`",
                "`Package.swift`, an `.xcodeproj` or any `.swift` file",
                "SwiftLint with force casts and force tries as errors and the opt-in rules that catch crashes and leaks.",
              ],
            ],
          },
        },
        "Every rule, its level in each pack and its category is listed under [Doctor rules](/docs/doctor/rules/).",
        { h3: "Engines" },
        "Each engine runs only when the project has files for it: oxlint for JavaScript and TypeScript, ruff for Python and the managed SwiftLint for Swift. The native rules always run. The footer of the report names the engines that ran and why the others were skipped.",
        "When a tool has no build for your platform, such as SwiftLint on Windows on Arm, doctor skips it and marks the score as partial: a line under the score in the pretty and markdown output, and `partial: true` with the engine's status `unavailable` in JSON. The exit code still comes from the findings that were checked.",
        "Doctor uses the packs, not the project's own `.oxlintrc.json`, `ruff.toml` or `.swiftlint.yml`, so two projects with the same packs are scored the same way. `.gitignore`, [`.raspignore`](/docs/raspignore/) and `files.exclude` still apply, and so do the packs' `ignorePatterns`: `rasp/strict` leaves out build output, `vendor`, `coverage` and `generated` folders, generated files and minified files.",
      ],
    },
    {
      title: "The score",
      blocks: [
        "The score is computed offline from the findings and the size of the project, so the same code and packs always give the same score:",
        {
          list: [
            "Each rule with findings adds a penalty of severity weight times category weight times `1 + ln(n)`, where `n` is how many findings it has. Errors weigh 3 and warnings 1. The category weights are security 3, correctness 2, state and effects 2, accessibility 1.5, performance 1.5, architecture 1, maintainability 1 and dead code 0.5.",
            "The logarithm means a rule with 10 findings costs 3.3 times one finding, not 10 times, so fixing a whole kind of problem moves the score more than chasing one noisy rule.",
            "The size factor is the square root of the thousands of lines of code (blank lines and comments do not count), and at least 1.",
            "The score is `round(100 * exp(-penalty / (40 * size)))`.",
            "Any security error caps the score at 59, and any correctness error at 89.",
          ],
        },
        {
          table: {
            head: ["Score", "Label"],
            rows: [
              ["90 to 100", "Great"],
              ["75 to 89", "Good"],
              ["50 to 74", "Needs work"],
              ["0 to 49", "Critical"],
            ],
          },
        },
        "Each category also gets a score from the same formula with only its own findings. Those are for reading, and the caps do not apply to them. The JSON report carries `scoreVersion`, which changes whenever the formula or the weights do.",
        { h3: "Example" },
        "A small Next.js shop with a `debugger` statement, an array index as a React key and a plain `<img>`:",
        { code: doctorNext },
        '`rasp/react` and `rasp/next` applied because `package.json` lists both. The exit code is `1` because `rasp.toml` sets `fail-on = "error"`.',
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings go in a `[doctor]` table in `rasp.toml`:",
        { code: config, lang: "toml", title: "rasp.toml" },
        {
          defs: [
            [
              "`packs`",
              "The packs to use, in order. An official pack is `scope/name@range`, like `rasp/strict@^1`, a path ending in `.json`, `.yaml` or `.yml` is a pack in the repository, and an `https://` URL is a team pack hosted elsewhere. Write an entry as a table to give a URL pack a token or a signing key. Without `packs`, all four official packs are listed and each applies when its condition matches.",
            ],
            [
              "`fail-on`",
              "`error`, `warn` or `none`: the lowest level that fails the run. The default is `error` when the `CI` variable is set and `none` otherwise.",
            ],
            ["`min-score`", "Also fail when the score is below this number."],
            [
              "`[doctor.rules]`",
              "Rule levels that win over every pack: `off`, `warn` or `error`. Rule ids are `plugin/rule` for oxlint, `ruff/CODE`, `swiftlint/rule`, or the name of a [native rule](/docs/rules/). Rules you turn off are listed at the end of the report.",
            ],
          ],
        },
        { h3: "Your own packs" },
        "A pack in the repository can extend an official one, change levels and add custom regex rules. It must match the [pack schema](/schemas/doctor-pack-v1.json):",
        { code: teamPack, lang: "json", title: "packs/team.json" },
        "Packs are applied in order: what a pack extends first, then the pack, then the next one, and `[doctor.rules]` last. A later setting for the same rule wins. The [Project health](/docs/doctor/) guide walks through this, the score and the trust model with real output.",
        "`overrides` sets levels and options of native rules for the files that match its globs, like `[[overrides]]` in `rasp.toml`. `rasp/strict` uses it for its file budgets: `max-lines` warns at 800 lines, is an error at 500 in Rust files and is off for Markdown, JSON and text, and `debug-leftovers` is off in scripts and tests and in JavaScript, TypeScript and Python files, where oxlint and ruff already flag debug leftovers. `ignorePatterns` lists files no engine checks; the lists of every pack are combined.",
        {
          callout:
            "Packs are data only. The schema has no field for commands, scripts or downloads, and rasp refuses any pack that does not match it.",
        },
      ],
    },
    {
      title: "Locking the packs",
      blocks: [
        "Official packs are published at `rasp.pulkit.page/doctor/v1/` with an index signed by the `rasp-2026` key that is built into rasp. `rasp doctor update` reads the index, picks the newest version of each pack that your range allows and this rasp can read, downloads it and writes `.rasp/doctor.lock`. Commit the lock, so every machine and every CI run uses the same bytes:",
        { code: lock, lang: "toml", title: ".rasp/doctor.lock" },
        "Before it writes, `update` lists the packs that change, the rules they add, drop or move to another level, and the score before and after. `rasp doctor update --check` prints the same list without the score, exits `1` when the lock would change and writes nothing. `rasp doctor packs list` shows each pack, its version and where it comes from. Packs from the repository are locked by their hash too.",
        "`rasp doctor packs show <PACK>` prints one pack: where it comes from, its sha256, what it extends, when it applies and every rule it turns on with its level and category. `--format json` gives the same as JSON. `rasp doctor packs verify` hashes every pack the lock lists again, from the cache, the built-in packs or the repository, checks signatures where there are any, prints `ok` or `FAIL` for each and exits `1` on a mismatch. A pack that is not cached is downloaded and checked, except under `RASP_OFFLINE=1`, where that is a failure. It never writes the lock or repairs the cache, so it fits a CI step.",
        { h3: "Team packs from a URL" },
        "A pack can live on any https host, such as an internal server or a raw file in a private repository:",
        { code: urlConfig, lang: "toml", title: "rasp.toml" },
        {
          defs: [
            [
              "`url`",
              "Where the pack is. Only `https://` is accepted, or `http://` to `localhost`, `127.0.0.1` or `::1`. A user name or password in the URL is refused: use `token-env`. The URL is written to the lock, so keep secrets out of its query string.",
            ],
            [
              "`token-env`",
              "The name of an environment variable holding a token. rasp sends it as `Authorization: Bearer` only to the pack's own scheme, host and port, drops it when a redirect goes anywhere else, and never prints it or writes it to the lock or the cache.",
            ],
            [
              "`key`",
              "An Ed25519 public key in PEM form, as a path relative to `rasp.toml` or inline. With a key, rasp also downloads `<url>.sig`, the base64 signature of the exact pack bytes, and refuses the pack unless it verifies.",
            ],
          ],
        },
        "`rasp doctor update` downloads the pack, checks it against the schema, verifies its signature when there is a key, and locks its URL and sha256. A locked run then uses those exact bytes from the cache, downloads them again only when the cache lacks them, and refuses a body whose hash differs. A team pack can extend official packs only. Without a key the pack is unsigned, and `packs list` says `unsigned, pinned by hash`: the hash is trusted when `update` first sees it, and every later change shows up in the next `update`. The [Project health](/docs/doctor/#pin-and-share) guide shows how to sign a pack with openssl.",
        { h3: "Where packs come from" },
        {
          defs: [
            [
              "With a lock",
              "Exactly the locked versions. The bytes come from the cache in `~/.rasp/packs` or from the packs built into rasp, and are downloaded again only when neither has them. Their sha256 must match the lock. A locked run never reads the index.",
            ],
            [
              "Without a lock",
              "The newest version in the cached index if it is newer than the built-in pack, otherwise the built-in pack. A plain `rasp doctor` never goes to the network on its own, except to fetch a URL pack that is not pinned yet, and it says so.",
            ],
            [
              "In CI and with `--locked`",
              "The lock is required and must list every pack in `[doctor] packs`; otherwise the run exits `2` and asks you to run `rasp doctor update`.",
            ],
          ],
        },
        { h3: "Offline and expired" },
        "Set `RASP_OFFLINE=1` to forbid downloads. Locked packs that are cached or built in still run, and a pack that is missing stops the run with exit `2` and a message naming it. The index expires 30 days after it is signed: past that date rasp warns, keeps the locked packs and refuses to move the lock to new versions until a fresh index is published. rasp also refuses an index that is older than one it has already seen, or whose signature does not verify. Set `RASP_HOME` to keep the cache somewhere other than `~/.rasp`.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        {
          defs: [
            [
              "`pretty`",
              "The default in a terminal: the score, a bar per category, then findings by category and file, at most five per rule unless you pass `--verbose`.",
            ],
            [
              "`json`",
              "The whole report: score, categories, packs, engines and every finding with its category, the pack that turned the rule on and a fingerprint.",
            ],
            [
              "`sarif`",
              "SARIF 2.1.0 for GitHub code scanning and other tools, with the category as a tag and the fingerprint in `partialFingerprints`.",
            ],
            [
              "`markdown`",
              "A summary for a pull request comment. Its first line is the marker `<!-- rasp-doctor -->`, so a sticky comment action can find and update it. With `--base` it is the comment `--post github` writes: the score change and only the new findings.",
            ],
            [
              "`github`",
              "The default inside GitHub Actions: an annotation per finding, then the score.",
            ],
          ],
        },
        "A fingerprint is a hash of the rule, the path, the text of the line and how many identical findings came before it in the file. It leaves out the line number, so a finding keeps its fingerprint when code above it moves.",
        {
          defs: [
            ["`0`", "The gate passed."],
            [
              "`1`",
              "The gate failed: a finding at or above `--fail-on`, or a score below `--min-score`. With a base, only new findings count.",
            ],
            [
              "`2`",
              "A usage error, a pack that cannot be read, does not match the schema or extends itself, a lock that is missing or does not match, a pack index that cannot be fetched or verified, or an installed engine that failed to run.",
            ],
          ],
        },
      ],
    },
    {
      title: "In CI",
      blocks: [
        "With `CI` set, doctor uses only the packs in `.rasp/doctor.lock` and fails on errors by default. Inside GitHub Actions it prints annotations, so findings show up on the pull request. Add `--min-score` to hold the line on the score too:",
        { code: "rasp doctor --min-score 80", lang: "sh" },
        "To send findings to GitHub code scanning, upload the SARIF report:",
        { code: sarif, lang: "yaml" },
      ],
    },
    {
      title: "On pull requests",
      blocks: [
        "`rasp doctor --post github` reviews a pull request against its base branch. It runs doctor twice, on the pull request and on the base commit, with the pull request's packs and settings for both, so the score change comes from the code alone. A finding is new when the base has no finding with the same fingerprint, and a file the pull request renames keeps its findings. It then posts three things:",
        {
          defs: [
            [
              "A comment",
              "One comment on the pull request, edited in place on every push: the score and its change against the base, the categories, and only the findings the pull request adds, at most 50 with a link to the rest. A clean pull request gets the score line and `No new findings.`",
            ],
            [
              "A check run",
              "Named `rasp doctor` (`RASP_CHECK_NAME` changes it) on the pull request's head commit, with the same text and an annotation per new finding. It fails when the gate fails.",
            ],
            ["The job summary", "The same text with every new finding."],
          ],
        },
        "With a base, the gate changes: `--fail-on` counts only new findings, so old debt does not block a pull request, and `--min-score` checks the pull request's score. The check run's title says so.",
        { code: comment, lang: "markdown", title: "The comment" },
        "The rasp action runs it with `doctor: true`. Check out two commits so the base is there: on a pull request, `actions/checkout` checks out a merge commit whose first parent is the base. Without one, doctor looks for `origin/<base branch>`, and without that it reports the pull request alone and says why.",
        {
          code: pullRequests,
          lang: "yaml",
          title: ".github/workflows/doctor.yml",
        },
        "The token needs `pull-requests: write` for the comment and `checks: write` for the check run. A pull request from a fork gets a read-only token, so doctor writes the job summary and log annotations instead and says why; a missing or refused token does the same. Posting never changes the exit code: only the gate does. To post as a GitHub App, pass its `app-client-id` and `app-private-key` to the action.",
        "`--base <REF>` compares with any commit without posting, such as `rasp doctor --base origin/main` on your machine.",
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "[PATH]...",
              text: "Files or folders to check, relative to the current directory. The packs still apply to the whole project.",
              default: "the project root",
            },
            {
              flag: "--pack <SPEC>",
              text: "A pack to use instead of `[doctor] packs`. Repeat it for more than one.",
            },
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `json`, `sarif`, `markdown` or `github`.",
              default: "`github` inside GitHub Actions, `pretty` otherwise",
            },
            {
              flag: "--json-out <PATH>",
              text: "Also write the JSON report to this file.",
            },
            {
              flag: "--fail-on <LEVEL>",
              text: "`error`, `warn` or `none`. Overrides `fail-on` in `rasp.toml`.",
              default: "`error` in CI, `none` otherwise",
            },
            {
              flag: "--min-score <N>",
              text: "Also fail when the score is below `N`, from 0 to 100.",
            },
            {
              flag: "--category <NAME>",
              text: "Show only findings in this category. Repeat it for more than one. The score still counts every finding.",
            },
            {
              flag: "--verbose",
              text: "Show every finding instead of the first five for each rule.",
            },
            {
              flag: "--config <PATH>",
              text: "Use this `rasp.toml` instead of searching for one.",
            },
            {
              flag: "--locked",
              text: "Require `.rasp/doctor.lock` and use exactly the packs it lists.",
              default: "on in CI",
            },
            {
              flag: "--base <REF>",
              text: "Compare with this commit: findings are new or existing, fixed ones are listed and the score change is shown. The gate then counts only new findings.",
            },
            {
              flag: "--post <TARGET>",
              text: "`github`: post a check run, one pull request comment edited in place and the job summary. The base defaults to the pull request's.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/doctor/", label: "Project health guide" },
    { href: "/docs/doctor/rules/", label: "Doctor rules" },
    { href: "/docs/commands/check/", label: "rasp check" },
    { href: "/docs/commands/lint/", label: "rasp lint" },
    { href: "/docs/configuration/", label: "Configuration" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
