import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Performance",
  lead: "`rasp cache` shows and clears the two caches rasp keeps: the task cache that `rasp run` stores under `.rasp/cache` in your project, and the per-file result cache that lets `rasp check`, `rasp spell`, `rasp fmt` and the i18n usage scan skip files that have not changed. `rasp cache stats` reports how big the result cache is, and `rasp cache clean` deletes both.",
  sections: [
    {
      title: "The two caches",
      blocks: [
        {
          table: {
            head: ["Detail", "Task cache", "Result cache"],
            rows: [
              [
                "Filled by",
                "`rasp run`, for every task that passes",
                "`rasp check`, `rasp spell`, `rasp fmt` and `rasp i18n check`, per file",
              ],
              [
                "Location",
                "`.rasp/cache` in the project root",
                "`rasp/results/<project>` in your user cache directory, such as `~/.cache/rasp/results/a11c237b94b741d1`",
              ],
              [
                "Holds",
                "Each run's log, findings and output files, under its cache key",
                "One folder per tool, such as `check`, with the results for each file rasp has seen split into up to 256 shard files",
              ],
              [
                "Pruned",
                "Never; clean it yourself",
                "Results unused for 30 days are dropped when the tool next saves",
              ],
              ["Turned off by", "`rasp run --no-cache`", "`RASP_NO_CACHE=1`"],
            ],
          },
        },
        "The task cache is explained in [Caching](/docs/pipelines/#caching). The result cache is explained in [Performance](/docs/performance/#the-result-cache). Both caches are safe to delete at any time: the next run does the work again and fills them back up.",
        "The task cache carries its own `.gitignore` with `*`, so git never picks it up. The result cache lives outside the project. Each project gets its own directory, named by a hash of the project root's path, with a `root` file that records that path.",
      ],
    },
    {
      title: "rasp cache stats",
      blocks: [
        "Prints the result cache directory for the current project, then the number of files and bytes cached per tool, and a total. This is the ripgrep repository after one `rasp check`, `rasp spell` and `rasp fmt --check`:",
        {
          code: "$ rasp cache stats\ncache     /home/you/.cache/rasp/results/a11c237b94b741d1\ncheck     225 files, 36.3 KiB\nfmt       11 files, 2.0 KiB\nspell     207 files, 46.9 KiB\ntotal     443 files, 85.3 KiB",
        },
        "`rasp fmt` only stores files that are already formatted by a formatter built into rasp, so its count is lower. When the cache holds results of projects whose root directory no longer exists, such as deleted checkouts or temporary folders, a last line says so:",
        {
          code: "stale     1 project that no longer exists, removed by rasp cache clean",
        },
        "When `rasp lint` has built a Rust crate whose `target` directory would otherwise appear untracked in the project, as described on the Languages page, that build lives under `cargo-target` next to `results` and a `cargo` line shows how many builds and how much space they take. These builds can reach gigabytes:",
        { code: "cargo     1 build, 412.6 MiB, removed by rasp cache clean" },
        {
          options: [
            {
              flag: "--all",
              text: "Report every project in the result cache, not just this one. Adds a `repos` line and shows the base directory.",
            },
            {
              flag: "--json",
              text: "Print `dir`, `repos`, `entries`, `bytes`, a `tools` object with `entries` and `bytes` per tool, `cargo_builds` with `count` and `bytes`, and `stale_repos`.",
            },
          ],
        },
        {
          code: '$ rasp cache stats --json\n{\n  "dir": "/home/you/.cache/rasp/results/a11c237b94b741d1",\n  "repos": 1,\n  "entries": 443,\n  "bytes": 87340,\n  "tools": {\n    "check": {\n      "entries": 225,\n      "bytes": 37211\n    },\n    "fmt": {\n      "entries": 11,\n      "bytes": 2096\n    },\n    "spell": {\n      "entries": 207,\n      "bytes": 48033\n    }\n  },\n  "cargo_builds": {\n    "count": 0,\n    "bytes": 0\n  },\n  "stale_repos": 0\n}',
        },
        "`rasp cache stats` covers the result cache only. To see how much space the task cache uses, measure the directory: `du -sh .rasp/cache`.",
      ],
    },
    {
      title: "rasp cache clean",
      blocks: [
        "Deletes the task cache of the current project, its per-file results, the cargo builds `rasp lint` made for it, and the results of every project that no longer exists, and prints one line for each:",
        {
          code: "$ rasp cache clean\nremoved /home/you/ripgrep/.rasp/cache\nremoved /home/you/.cache/rasp/results/a11c237b94b741d1\nremoved results of 1 project that no longer exists\n$ rasp cache clean\nno cache at /home/you/ripgrep/.rasp/cache\nno file results cached",
        },
        {
          options: [
            {
              flag: "--all",
              text: "Delete the per-file results and cargo builds of every project, not just this one. The task cache of the current project is deleted as usual; other projects' `.rasp/cache` directories are left alone.",
            },
          ],
        },
        "rasp finds the project root the same way `rasp run` does, so you can call either command from any subdirectory. Both exit `0`, whether or not there was anything to delete.",
      ],
    },
    {
      title: "When to clean",
      blocks: [
        {
          list: [
            "A task depends on something its key does not cover, such as a compiler upgrade, and you want every task to run again. `rasp run --force` does that for one run without deleting anything.",
            "The task cache has grown large. It is not pruned on its own.",
            "You suspect a stale result. Cleaning costs one slower run and rules the cache out.",
            "You edited or deleted files inside `.rasp/cache` by hand. A missing output only costs a rerun: rasp prints a warning such as `cached output ... is missing; rerun with --force`, runs the task and stores a fresh entry.",
          ],
        },
      ],
    },
    {
      title: "Environment",
      blocks: [
        {
          defs: [
            [
              "`RASP_CACHE_DIR`",
              "Moves both caches. The task cache uses the directory itself, the result cache its `results` subdirectory and the cargo builds of `rasp lint` its `cargo-target` subdirectory, each with one directory per project. A relative value is resolved from the project root, a cache directory inside the project gets a `.gitignore` with `*` and is never checked, and `rasp cache clean` reports the shared directory on one line. Projects that share the directory also share its task cache: `rasp cache clean` in one of them keeps the others' file results but deletes every project's task results, so their next `rasp run` starts uncached.",
            ],
            [
              "`RASP_NO_CACHE`",
              "Any value other than empty or `0` turns the per-file result cache off for that command.",
            ],
          ],
        },
      ],
    },
    {
      title: "In CI",
      blocks: [
        "Save `.rasp/cache` between jobs so CI runs hit the task cache. The [rasp GitHub Action](/docs/ci/#the-rasp-action) restores and saves it with `actions/cache`, keyed by runner OS, pipeline, rasp version and commit. On other systems, cache the `.rasp/cache` path with your provider's cache feature. The result cache lives in the runner's home directory and usually starts empty on hosted runners.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp cache stats",
              text: "See how many file results this project has cached.",
            },
            {
              command: "rasp cache stats --all --json",
              text: "Report every project's result cache as JSON.",
            },
            {
              command: "rasp cache clean",
              text: "Delete this project's task results, file results and cargo builds, and the results of deleted projects.",
            },
            {
              command: "rasp cache clean --all",
              text: "Delete every project's file results and cargo builds, plus this project's task cache.",
            },
            {
              command: "RASP_NO_CACHE=1 rasp check",
              text: "Check every file from scratch without reading or writing file results.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/performance/", label: "Performance" },
    { href: "/docs/commands/run/", label: "rasp run" },
    { href: "/docs/pipelines/", label: "Pipelines guide" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
