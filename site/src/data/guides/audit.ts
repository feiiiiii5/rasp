import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Translations and audits",
  lead: "`rasp audit web` holds a built site to performance and accessibility budgets. It runs real Lighthouse against URLs or a static build folder that rasp serves itself, on mobile and desktop, takes the median of several runs, and fails when a budget is missed or a number regresses against a saved baseline. An offline static audit of the HTML and assets runs alongside it and needs no browser.",
  sections: [
    {
      title: "How it works",
      blocks: [
        {
          steps: [
            "rasp picks the targets: the URLs or folder you pass, or `urls` and `dir` under `[audit.web]`. A folder is served on `127.0.0.1` on a free port. Paths resolve to the file, to `index.html` in a folder or to the same name with `.html`, and a missing page gets `404.html` when it exists.",
            "The static pass reads every HTML file and asset in the folder, or the HTML of each URL, and reports problems with file and line.",
            "Unless you pass `--static-only`, rasp prepares Chrome and Lighthouse, then runs Lighthouse for every page and form factor, `runs` times each.",
            "For each page and form factor it keeps the median of every score, metric and resource total, then checks the medians against `[audit.web.budgets]` and, when a baseline exists, against the baseline.",
            "It prints the report, writes report files when asked, appends a markdown summary to the GitHub job summary when `GITHUB_STEP_SUMMARY` is set, and exits `1` if anything failed.",
          ],
        },
        { h3: "Chrome and Lighthouse" },
        'rasp does not bundle a browser. With `chrome = "auto"` it uses `CHROME_PATH` or an installed Chrome or Chromium, and otherwise downloads a pinned Chrome for Testing (159.0.8154.107). Lighthouse is always a pinned npm release, 13.9.0, installed on first use. Both are stored in `rasp/audit` under the user cache folder (`~/.cache` on Linux and macOS, the local app data folder on Windows), or in `RASP_AUDIT_CACHE` when set. The Chrome archive is checked against a SHA-256 pinned in rasp for each platform, and the Lighthouse tarball against its npm integrity hash. Lighthouse needs Node.js 22.19 or newer on `PATH`.',
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "In CI after the site builds, so a pull request cannot slow the home page or drop the accessibility score without anyone noticing.",
            "Locally with `--static-only` while you work, for instant feedback on alt text, titles, viewport and asset sizes without a browser.",
            "Against a preview deployment URL, when the numbers depend on the real CDN and server.",
          ],
        },
        "Lighthouse numbers are lab numbers on the machine that runs them. They are good for catching regressions on the same runner, not for predicting what real users see. For field data, use real user monitoring.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "What to audit" },
        {
          options: [
            {
              flag: "[TARGETS]...",
              text: "URLs or one built static folder.",
              default: "`urls` and `dir` under `[audit.web]`",
            },
            {
              flag: "--page <PATH>",
              text: "A page of a served folder to audit. Repeat it for more pages.",
              default: "`/`",
            },
            {
              flag: "--form-factor <FORM_FACTORS>",
              text: "`mobile` or `desktop`. Repeat it for both.",
              default: "both",
            },
            {
              flag: "--runs <RUNS>",
              text: "Lighthouse runs per page and form factor. The median counts.",
              default: "`3`",
            },
            {
              flag: "--chrome <auto|managed|system|PATH>",
              text: "Which Chrome to drive: `auto`, the pinned `managed` Chrome for Testing, only the `system` install, or a path to a Chrome binary.",
              default: "`auto`",
            },
          ],
        },
        { h3: "Which passes run" },
        {
          options: [
            {
              flag: "--static-only",
              text: "Only run the offline static audit. No browser, no Node.js.",
            },
            {
              flag: "--no-static",
              text: "Skip the static audit and only run Lighthouse.",
            },
          ],
        },
        { h3: "Baselines" },
        {
          options: [
            {
              flag: "--baseline <BASELINE>",
              text: "The baseline file to compare against. A path named here or in `baseline` under `[audit.web]` must exist, or rasp exits `2`; `--update-baseline` creates it. With no path named and no file at the default location, the run has no baseline to compare against.",
              default: "`.rasp/audit/baseline.json`",
            },
            {
              flag: "--update-baseline",
              text: "Write the medians of this run as the new baseline.",
            },
          ],
        },
        { h3: "Reports" },
        {
          options: [
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `json`, `markdown`, `html` or `github`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--report-dir <DIR>",
              text: "Also write `report.json`, `report.md` and `report.html` into this folder.",
            },
            { flag: "--config <CONFIG>", text: "Path to a `rasp.toml`." },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings live under `[audit.web]`. Flags win over them. The full key reference, with the static audit rules, is in the [Web audits guide](/docs/audit/#configuration-reference).",
        {
          code: '[audit.web]\ndir = "dist"\npages = ["/", "/docs/"]\nruns = 3\n\n[audit.web.budgets]\nperformance = 0.9\naccessibility = 0.95\nlcp = 2500\ncls = 0.1\ntbt = 200\n\n[audit.web.budgets.resources]\nscript = { size = "150 KB", count = 10 }\ntotal = { size = "1 MB" }\n\n[audit.web.regression]\nscore = 0.05\nmetric = 0.1',
        },
        {
          defs: [
            [
              "`dir`, `urls`",
              "What to audit when you pass no targets: a built folder to serve, or live URLs.",
            ],
            ["`pages`", 'Pages of the served folder. Default `["/"]`.'],
            ["`runs`", "Runs per page and form factor. Default `3`."],
            [
              "`[audit.web.budgets]`",
              "Category scores from 0 to 1, metric limits in milliseconds (CLS is unitless) and resource budgets per type.",
            ],
            [
              "`[audit.web.regression]`",
              "How far a score may drop (`score`, default `0.05`) and a metric or size may grow (`metric`, default `0.1`, which is 10%) against the baseline.",
            ],
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "The pretty report prints the medians per page and form factor, then each failure. This is a real run with an SEO budget of `0.95` and an image budget of `50 KB`:",
        {
          code: "/ [mobile] median of 1 run(s)\n  performance 100  accessibility 95  best practices 96  SEO 91\n  LCP 610 ms  CLS 0.000  TBT 0 ms  FCP 610 ms  Speed Index 610 ms\n  3 requests, 98.3 KB transferred\n  ✗ SEO score 91 is below the budget 95\n  ! INP was not measured in a lab navigation; use TBT as its lab proxy\n  ✗ image transfer size 97.7 KB is over the budget 50.0 KB\n✗ 1 target(s), 2 budget or regression failure(s), 0 static error(s), 0 static warning(s)",
        },
        "The exit code is `0` when every budget passes, nothing regressed and the static audit found no errors. Static warnings do not fail the run. It is `1` when anything failed, and `2` when there is nothing to audit, a target is neither a folder nor an `http(s)` URL, or the config is invalid.",
        "With `--format github`, every failure and static finding becomes a workflow annotation, followed by the plain report. `--format json` prints `passed`, the Lighthouse and Chrome versions, `runs`, every result with its medians, `findings`, `static` findings and the `baseline` path.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp audit web dist --static-only",
              text: "Check the HTML and assets of a build without a browser.",
            },
            {
              command: "rasp audit web dist",
              text: "Serve `dist`, run Lighthouse three times on `/` for mobile and desktop, and check budgets.",
            },
            {
              command:
                "rasp audit web dist --page / --page /docs/ --form-factor mobile",
              text: "Audit two pages on mobile only.",
            },
            {
              command: "rasp audit web https://preview.example.com --runs 5",
              text: "Audit a deployed URL with five runs per form factor.",
            },
            {
              command: "rasp audit web dist --update-baseline",
              text: "Save this run's medians as the baseline that later runs compare to.",
            },
            {
              command: "rasp audit web dist --report-dir .rasp/audit",
              text: "Also write JSON, markdown and HTML reports for a CI artifact.",
            },
            {
              command: "rasp audit web dist --chrome managed",
              text: "Ignore the system Chrome and use the pinned Chrome for Testing.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp audit web` replaces a Lighthouse CI setup (the `lhci` CLI with a budgets file and a static server) for the common case of gating a build. It runs the real Lighthouse 13.9.0, so the scores are Lighthouse's own. It does not upload results to a server; the baseline is a JSON file you commit.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "A lab navigation has no user input, so Lighthouse reports no INP. An INP budget prints a warning that it was not measured. Budget TBT instead.",
            "Lab numbers vary between runs. Keep `runs` at 3 or more and compare on the same kind of runner. A single run can flag a TBT jump that is only noise. Changes under 50 ms, 0.01 CLS or 1 KB never count as regressions.",
            '`no system Chrome found` comes from `chrome = "system"`. Install Chrome or Chromium, set `CHROME_PATH`, or use `auto` or `managed`.',
            "`Lighthouse needs Node.js 22.19 or newer` means Node.js is missing or too old on `PATH`. `--static-only` does not need it.",
            "The first Lighthouse run downloads Lighthouse and its npm dependencies, and possibly Chrome. Cache the `RASP_AUDIT_CACHE` folder in CI to skip that.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/audit/", label: "Web audits guide" },
    { href: "/docs/pipelines/", label: "Pipelines" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
