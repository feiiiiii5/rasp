import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Pipelines",
  lead: "`rasp plan` prints the task graph that `rasp run` would execute, level by level, and says for each task whether it would run or come from the cache. Nothing is run and nothing is written, so it is safe to call anywhere.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp plan` builds exactly the graph `rasp run` builds for the same target and flags: it resolves the pipeline or task, adds every dependency, expands workspace tasks into one instance per package and splits the result into levels. It then computes each task's cache key, hashing the input files, and looks the key up in `.rasp/cache`.",
        "Each task gets one of three states:",
        {
          defs: [
            [
              "`cached`",
              "A passing result with this key is stored. `rasp run` would restore it.",
            ],
            [
              "`run`",
              "The task is cacheable but nothing is stored for this key, usually because an input changed.",
            ],
            [
              "`uncached`",
              "The task is never cached: a `run` task with no `inputs`, a task with `cache = false`, or a task that depends on one of those.",
            ],
          ],
        },
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "To check a new `[tasks.*]` or `[pipelines.*]` table before running it.",
            "To see why a task is not cached, or what a change will rebuild.",
            "To see which packages `--affected` selects in a monorepo.",
            "To feed the graph to a script with `--json`, for example to split tasks across CI jobs.",
          ],
        },
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "[TARGET]",
              text: "The task or pipeline to plan, such as `release` or `build#web`.",
              default: "`ci`",
            },
            {
              flag: "--affected [<REF>]",
              text: "Plan only workspace tasks for packages changed since `REF` and their dependents. Without a value it compares with `HEAD`.",
            },
            {
              flag: "-j, --parallel <N>",
              text: "The parallelism to report in the header. It does not change the graph.",
            },
            {
              flag: "--config <CONFIG>",
              text: "Read this `rasp.toml` instead of searching for one.",
            },
            { flag: "--json", text: "Print the plan as JSON instead of text." },
          ],
        },
      ],
    },
    {
      title: "Output",
      blocks: [
        "The text output starts with a summary line, then lists each level. Dependencies follow `<-`. This is the pipeline from the [rasp run](/docs/commands/run/#configuration) example:",
        {
          code: "pipeline ci (Checks, build and tests): 5 tasks, 5 would run, 0 cached, up to 4 at once\nlevel 1\n  build  run       npm run build\n  check  run       rasp check\n  fmt    run       rasp fmt --check\n  typos  run       rasp spell src\nlevel 2\n  test   run       npm test  <- build",
        },
        "With `--affected`, a second line names the packages selected, or says that every package is in scope because a file outside every package changed. In this monorepo `web` depends on `@shop/ui`, and only `web` changed:",
        {
          code: "pipeline ci: 4 tasks, 4 would run, 0 cached, up to 14 at once\naffected since HEAD~1: web\nlevel 1\n  build#@shop/ui  run       npm run build\n  check           run       rasp check\nlevel 2\n  build#web       run       npm run build  <- build#@shop/ui\nlevel 3\n  test#web        uncached  npm test  <- build#web",
        },
        "`--json` prints one object with `target`, `kind` (`pipeline` or `task`), `description`, `parallel`, `failFast`, `affected` (the base, whether `all` packages are in scope, and the `packages` list, or `null`), `levels` and `nodes`. Each node has:",
        {
          defs: [
            [
              "`id`, `task`, `package`",
              "The instance id such as `build#web`, the task name, and the package name or `null`.",
            ],
            ["`dir`", "Where the task runs, relative to the project root."],
            [
              "`command`, `kind`",
              "The command label, and `run`, `step` or `group` for a task with neither.",
            ],
            [
              "`deps`, `level`",
              "The ids it waits for, and its level starting at 1.",
            ],
            [
              "`inputs`, `outputs`",
              "The globs that are hashed and the globs that are stored. `inputs` is `null` when the task itself is never cached: `cache = false`, or a `run` task with no `inputs`. A task that is uncached only because of a dependency still lists its `inputs`, with `key` `null`.",
            ],
            [
              "`key`, `status`",
              "The cache key, or `null`, and `cached`, `run` or `uncached`.",
            ],
          ],
        },
        "The exit code is `0`. An unknown target, an invalid `rasp.toml` or a cycle exits `2` with a `rasp:` message, as `rasp run` does.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp plan",
              text: "Show the `ci` pipeline and what is cached.",
            },
            {
              command: "rasp plan release --json",
              text: "Print the `release` graph as JSON.",
            },
            {
              command: "rasp plan build --affected=origin/main",
              text: "List the packages a branch would rebuild.",
            },
            {
              command:
                "rasp plan --json | jq -r '.nodes[] | select(.status != \"cached\") | .id'",
              text: "Print the ids of the tasks that would actually run.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/run/", label: "rasp run" },
    { href: "/docs/pipelines/", label: "Pipelines guide" },
    { href: "/docs/commands/tasks/", label: "rasp tasks" },
    { href: "/docs/monorepos/", label: "Monorepos" },
  ],
};

export default guide;
