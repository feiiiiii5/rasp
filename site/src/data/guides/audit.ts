import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Translations and audits",
  lead: "`rasp audit web` gives a Lighthouse report for every page of a site, with no list of pages to maintain. It finds the pages through the sitemap or in the build folder, runs real Lighthouse on mobile and desktop, takes the median of several runs, groups the problems by cause, and fails when a budget is missed or a number regresses against a saved baseline. An offline static audit of the HTML and assets runs alongside it and needs no browser.",
  sections: [
    {
      title: "How it works",
      blocks: [
        {
          steps: [
            "rasp picks the targets: the URLs or folder you pass, or `urls` and `dir` under `[audit.web]`. A folder is served on `127.0.0.1` on a free port. Paths resolve to the file, to `index.html` in a folder or to the same name with `.html`, and a missing page gets `404.html` when it exists.",
            "It finds the pages: the sitemap of the folder, or every HTML file when it has none. A URL is one page, or every page of its sitemap with `--sitemap`. Then it applies `include`, `exclude`, `sample` and `--shard`, and the report says what was left out.",
            "The static pass reads every HTML file and asset in the folder, or the HTML of each URL, and reports problems with file and line.",
            "Unless you pass `--static-only`, rasp prepares Chrome and Lighthouse, then runs Lighthouse for every page and form factor, `runs` times each. Pages of a folder whose files did not change since the last run keep their result. A run that crashes or takes too long is tried once more; if it fails again, the page is reported as failed and the others go on.",
            "For each page and form factor it keeps the median of every score, metric and resource total, then checks the medians against `[audit.web.budgets]` and, when a baseline exists, against the baseline.",
            "A page whose performance score, LCP, TBT, FCP, CLS or Speed Index fails there is measured once more, with `runs` more Lighthouse runs. The median of all runs counts, and the report shows both measurements. Values that do not depend on how busy the machine is, such as SEO or the size of files, are not measured again. For a page of a folder, a failure that was measured twice is kept like any other result while the page is unchanged.",
            "It joins the problems of all pages, so one template mistake is one line with the number of pages it affects and the points it costs. It prints the report, writes report files when asked, appends a markdown summary to the GitHub job summary when `GITHUB_STEP_SUMMARY` is set, and exits `1` if anything failed.",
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
            "Once a week against production, to catch what changed without a deploy.",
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
              text: "Audit only this page of the site. Repeat it for more pages.",
              default: "every page of a folder",
            },
            {
              flag: "--sitemap[=<PATH|URL|false>]",
              text: "Take the pages from the sitemap, found through `robots.txt`, `sitemap.xml` or `sitemap-index.xml`, or given here. `false` takes every HTML file of a folder.",
              default: "the sitemap of a folder when it has one",
            },
            {
              flag: "--urls-from <FILE>",
              text: "A file with more URLs or paths, one per line or as JSON. Repeatable. `rasp schema audit-urls` prints the JSON schema.",
            },
            {
              flag: "--include <GLOB>",
              text: "Audit only pages whose path matches, such as `/docs/**`. Repeatable.",
            },
            {
              flag: "--exclude <GLOB>",
              text: "Leave out pages whose path matches. Repeatable.",
            },
            {
              flag: "--sample <N>",
              text: "Audit N pages of each group of alike pages, such as `/blog/*`. The choice is the same on every run.",
              default: "every page",
            },
            {
              flag: "--shard <INDEX/TOTAL>",
              text: "Audit one part of the pages, such as `1/4`. `rasp audit merge` joins the reports.",
            },
            {
              flag: "--header-env <NAME=VARIABLE>",
              text: "Send a header with the value of an environment variable to the URLs given here or in `rasp.toml`, for protected previews. No other host gets it, also not one that a `--urls-from` file, a sitemap or a page names. The value is hidden in the output. Repeatable.",
            },
            {
              flag: "--form-factor <FORM_FACTORS>",
              text: "`mobile` or `desktop`. Repeat it for both.",
              default: "both",
            },
            {
              flag: "--runs <RUNS>",
              text: "Lighthouse runs per page and form factor. The median counts. A page that fails a limit on a value that depends on timing gets this many runs once more.",
              default: "`3`",
            },
            {
              flag: "--chrome <auto|managed|system|PATH>",
              text: "Which Chrome to drive: `auto`, the pinned `managed` Chrome for Testing, only the `system` install, or a path to a Chrome binary.",
              default: "`auto`",
            },
          ],
        },
        { h3: "How to run them" },
        {
          options: [
            {
              flag: "-j, --jobs <N>",
              text: "Pages to audit at the same time. More jobs than half the cores lower the performance score.",
              default: "`2`, or `1` with fewer than 4 cores",
            },
            {
              flag: "--timeout <SECONDS>",
              text: "Give up on one Lighthouse run after this time.",
              default: "`120`",
            },
            {
              flag: "--no-cache",
              text: "Audit pages again even when nothing they load has changed, and keep the new results. Use it when a failure of an unchanged page came from a busy machine.",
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
              flag: "--format <FORMAT>, --output-format <FORMAT>",
              text: "`pretty`, `json`, `markdown`, `html` or `github`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--report-dir <DIR>",
              text: "Also write `report.json`, `report.md` and `report.html` into this folder.",
            },
            {
              flag: "--post github",
              text: "Also publish a check run, and one comment on the pull request that is edited on every run. Needs `GITHUB_TOKEN` or `RASP_GITHUB_TOKEN` with `checks: write` and `pull-requests: write`.",
            },
            { flag: "--config <CONFIG>", text: "Path to a `rasp.toml`." },
          ],
        },
      ],
    },
    {
      title: "Joining shards",
      blocks: [
        "`rasp audit merge <REPORT|DIR>...` reads the `report.json` files that `--shard` runs wrote with `--report-dir`, joins them, and checks the budgets of groups and the whole site. It takes the same `--baseline`, `--update-baseline`, `--format`, `--report-dir`, `--post` and `--config` options. It exits `2` when a shard is missing or the reports come from different runs. The [guide](/docs/audit/#shards) has a workflow with a matrix.",
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings live under `[audit.web]`. Flags win over them. The full key reference, with the static audit rules, is in the [Web audits guide](/docs/audit/#configuration-reference).",
        {
          code: '[audit.web]\ndir = "dist"\nexclude = ["/archive/**"]\nsample = 5\nruns = 3\n\n[audit.web.budgets]\nperformance = 0.9\naccessibility = 0.95\nlcp = 2500\ncls = 0.1\ntbt = 200\n\n[audit.web.budgets.resources]\nscript = { size = "150 KB", count = 10 }\ntotal = { size = "1 MB" }\n\n[audit.web.regression]\nscore = 0.05\nmetric = 0.1',
        },
        {
          defs: [
            [
              "`dir`, `urls`",
              "What to audit when you pass no targets: a built folder to serve, or live URLs.",
            ],
            ["`pages`", "Only these pages of the folder. Default: every page."],
            [
              "`sitemap`, `urls-from`, `include`, `exclude`, `sample`",
              "Where the pages come from and which ones to leave out, like the options above.",
            ],
            [
              "`allow-redirects`",
              "Pages that may end on another page, as globs. Any other page that does has failed, because its scores would be those of the other page.",
            ],
            ["`jobs`, `timeout`", "Like the options above."],
            ["`runs`", "Runs per page and form factor. Default `3`."],
            [
              "`[audit.web.budgets]`",
              "Category scores from 0 to 1, metric limits in milliseconds (CLS is unitless) and resource budgets per type.",
            ],
            [
              '`[audit.web.page-budgets."GLOB"]`, `[audit.web.group-budgets."GLOB"]`, `[audit.web.site-budgets]`',
              "Budgets for some pages, for the median of a group of pages, and for the median of the whole site. When you audit several sites, put the name the report uses first, such as `/a.test/**`.",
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
        "The pretty report prints the scores of every page, worst first, then the problems with the pages and points each one costs, then each failure. This is a real run with an SEO budget of `0.95` and an image budget of `50 KB`:",
        {
          code: 'Perf  A11y  BP   SEO     LCP    CLS     TBT      Size  Page, worst first\n 100    94  96    90  604 ms  0.000   48 ms     382 B  /docs/ [mobile]\n 100    94  96    90  163 ms  0.000    0 ms     382 B  /docs/ [desktop]\n  98    95  92    91  609 ms  0.000  162 ms  120.8 KB  / [mobile]\n 100    95  96    91  342 ms  0.000    0 ms  120.8 KB  / [desktop]\n\n  99  94.5  94  90.5  607 ms  0.000  105 ms   60.6 KB  all pages [mobile], median of 2 pages\n 100  94.5  96  90.5  253 ms  0.000    0 ms   60.6 KB  all pages [desktop], median of 2 pages\n\nProblems, with the points each one costs on the pages it affects\n-9.5 SEO Document does not have a meta description 2 of 2 pages\n-5.1 accessibility Document does not have a main landmark. 2 of 2 pages\n    <html lang="en"> on 2 pages src/index.html:2\n-3.8 best practices Browser errors were logged to the console 2 of 2 pages\n    /favicon.ico on 2 pages\n-3.8 best practices Serves images with low resolution 1 of 2 pages\n    <img src="/hero.png" alt="A sunny storefront" width="1200" height="600"> /hero.png on 1 page src/index.html:11\n-1.9 performance Total Blocking Time 1 of 2 pages\n\n✗ /docs/ [mobile] SEO score 90 is below the budget 95 (and 1 more page: /)\n! / [mobile] INP was not measured in a lab navigation; use TBT as its lab proxy (and 1 more page: /docs/)\n✗ / [mobile] image transfer size 120.2 KB is over the budget 50.0 KB\n✗ /docs/ [desktop] SEO score 90 is below the budget 95 (and 1 more page: /)\n! / [desktop] INP was not measured in a lab navigation; use TBT as its lab proxy (and 1 more page: /docs/)\n✗ / [desktop] image transfer size 120.2 KB is over the budget 50.0 KB\n✗ 2 pages, 6 budget or regression failure(s), 0 static error(s), 0 static warning(s), 4 unchanged since the last run\nAudited 2 pages in 113ms',
        },
        "The exit code is `0` when every budget passes, nothing regressed and the static audit found no errors. Static warnings do not fail the run. It is `1` when anything failed, also when one page could not be audited, and `2` when there is nothing to audit, a part of the sitemap of a live site could not be read, a target is neither a folder nor an `http(s)` URL, or the config is invalid.",
        "With `--format github`, every failure and static finding becomes a workflow annotation, followed by the plain report. `--format json` prints `passed`, the Lighthouse and Chrome versions, `runs`, every result with its medians and, in `measured_again`, both measurements of a page that was measured again and `because` of which values, `problems` with their pages, points, elements and source files, `failed`, `left_out`, `findings`, `static` findings and the `baseline` path.",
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
              text: "Serve `dist`, run Lighthouse three times on every page for mobile and desktop, and check budgets.",
            },
            {
              command:
                "rasp audit web dist --page / --page /docs/ --form-factor mobile",
              text: "Audit two pages on mobile only.",
            },
            {
              command: "rasp audit web dist --sample 1 --runs 1",
              text: "A quick look at a large site: one page of each template, one run each.",
            },
            {
              command: "rasp audit web https://preview.example.com --sitemap",
              text: "Audit every page of a deployed site.",
            },
            {
              command: "rasp audit merge shards --post github",
              text: "Join the reports of a matrix with `--shard` and post one comment.",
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
        "`rasp audit web` replaces a Lighthouse CI setup (the `lhci` CLI with a list of URLs, a budgets file and a static server) for the common case of gating a build. It runs the real Lighthouse 13.9.0, so the scores are Lighthouse's own. It does not upload results to a server; the baseline is a JSON file you commit.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "A lab navigation has no user input, so Lighthouse reports no INP. An INP budget prints a warning that it was not measured. Budget TBT instead.",
            "Budgets and baselines of groups and of the whole site are checked after all pages, so they do not measure a page again.",
            "Lab numbers vary between runs. Keep `runs` at 3 or more and compare on the same kind of runner. A single run can flag a TBT jump that is only noise, which is why such a failure is measured once more and the median of all runs counts. Changes under 50 ms, 0.01 CLS or 1 KB never count as regressions.",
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
