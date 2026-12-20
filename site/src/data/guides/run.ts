import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Pipelines",
  lead: "`rasp run` runs a task or a pipeline from `rasp.toml`. It runs dependencies first, runs independent tasks in parallel, and restores tasks whose inputs have not changed from a local cache. With no target it runs the `ci` pipeline, which is `check`, `fmt` and `lint` until you define your own.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp finds the project root first: the directory of the nearest `rasp.toml` or `.rasp.toml`, or the git root when there is none. It reads the `[tasks.*]` and `[pipelines.*]` tables there and resolves the target you named:",
        {
          list: [
            "A pipeline name runs every task the pipeline lists.",
            "A task name runs that task. The built-in steps `check`, `lint`, `fmt`, `spell`, `loc`, `env`, `schema` and `audit` are tasks too, so `rasp run lint` works with no configuration.",
            "`task#package` runs one workspace package's instance of a task, such as `build#web`.",
          ],
        },
        "rasp then builds a graph. Every task's `deps` are added, workspace tasks expand into one instance per package, and the graph is split into levels: a task sits one level below the deepest task it depends on. A cycle is an error that names the loop, such as `task dependency cycle: a -> b -> a`.",
        "Tasks start as soon as their dependencies pass and a slot is free. Each `run` command goes to `sh -c` (on Windows, `sh.exe` from `PATH` or from Git) in the task's directory, with stdin closed. Its stdout and stderr are captured and printed together when the task ends, so parallel output never interleaves. Built-in steps call the same rasp binary and read its findings: as JSON for `check`, `lint`, `spell`, `env` and `schema`, and from the `rasp fmt --check` output for `fmt`. An error-level finding counts as a failure. `loc`, `audit` and a `lint` step with `args` keep their output as plain text. Warnings are printed but do not fail the task.",
        "Before a task runs, rasp computes a cache key from its definition, the contents of its inputs, the keys of its dependencies, `rasp.toml`, the rasp version and any `pass_env` values. When a passing run with the same key is stored under `.rasp/cache`, the task is marked `cached`, its log and findings are replayed, and its outputs are copied back. The [pipelines guide](/docs/pipelines/#caching) explains the key in detail.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "As the one command your CI runs, so local and CI runs do the same work.",
            "To replace a Makefile, npm scripts or a task runner when you want dependencies, parallelism and caching without another tool.",
            "In a monorepo, to build and test only the packages a change touches with `--affected`.",
          ],
        },
        "Run a single check directly when you are iterating on it: `rasp check` or `rasp lint` prints richer output than the same step inside a pipeline. Use `rasp run` when you want the whole set, the cache or a report.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "What to run" },
        {
          options: [
            {
              flag: "[TARGET]",
              text: "The task or pipeline to run: a pipeline name, a task name, a built-in step or `task#package`.",
              default: "`ci`",
            },
            {
              flag: "--affected [<REF>]",
              text: "Limit workspace tasks to packages changed since `REF` and the packages that depend on them, and pass `--affected=REF` to the built-in `check`, `lint`, `fmt` and `spell` steps. Needs a monorepo workspace. Without a value it compares with `HEAD`.",
            },
            {
              flag: "--config <CONFIG>",
              text: "Read this `rasp.toml` instead of searching for one. Its directory becomes the project root.",
            },
          ],
        },
        { h3: "Scheduling" },
        {
          options: [
            {
              flag: "-j, --parallel <N>",
              text: "Run at most `N` tasks at once. Wins over the pipeline's `parallel` key.",
              default: "the pipeline's `parallel`, or the number of CPUs",
            },
            {
              flag: "--fail-fast",
              text: "Stop starting new tasks after the first failure. Tasks already running finish.",
            },
            {
              flag: "--no-fail-fast",
              text: "Keep running every task that does not depend on a failed one.",
            },
          ],
        },
        "Without either flag, a pipeline uses its `fail_fast` key, which defaults to `true`. The built-in `ci` pipeline sets it to `false` so you see every problem in one run. A single task target fails fast.",
        { h3: "Cache" },
        {
          options: [
            {
              flag: "--force",
              text: "Ignore stored results and run every task. Passing results are still written, so the next run can hit them.",
            },
            { flag: "--no-cache", text: "Neither read nor write the cache." },
          ],
        },
        { h3: "Output" },
        {
          options: [
            {
              flag: "--report <FORMAT=PATH>",
              text: "Write a report file after the run. `FORMAT` is `junit` (or `xml`), `sarif`, `gitlab` (or `codequality`, `code-quality`), `json` or `markdown` (or `md`, `summary`). Repeat the flag for more files. Relative paths are relative to the current directory, and missing directories are created.",
            },
            {
              flag: "--quiet",
              text: "Print one line per task and the summary, without task logs. There is no short `-q` form.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Tasks and pipelines live in `rasp.toml`. This example builds a bundle, tests it, and runs both with the native checks:",
        {
          code: '[tasks.build]\ndescription = "Bundle the app"\nrun = "npm run build"\ninputs = ["src/**", "package.json"]\noutputs = ["dist/**"]\n\n[tasks.test]\nrun = "npm test"\ndeps = ["build"]\ninputs = ["src/**", "tests/**"]\n\n[tasks.typos]\nstep = "spell"\nargs = ["src"]\n\n[pipelines.ci]\ndescription = "Checks, build and tests"\ntasks = ["check", "fmt", "typos", "test"]\nparallel = 4',
        },
        "`test` pulls in `build` through `deps`, so `build` runs even though the pipeline does not list it. Every task key and pipeline key is explained in the [pipelines guide](/docs/pipelines/#task-keys). Unknown keys are rejected with the list of valid ones.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Each task prints one line when it ends, followed by its log indented underneath. A second run with nothing changed replays every task from the cache:",
        {
          code: "rasp run ci pipeline: 5 tasks, up to 4 at once\n✓ check cached\n✓ fmt cached\n  ✓ 0 files need formatting\n  Scanned 3 files in 22ms\n✓ typos cached\n✓ build cached\n\n  > build\n  > mkdir -p dist && cp src/math.ts dist/app.js\n✓ test cached\n\n  > test\n  > test -f dist/app.js\n✓ pipeline ci: 5 passed (5 cached), 0 failed, 0 skipped in 10ms",
        },
        "When a task fails, the tasks that depend on it are skipped and say why. In this run a `release` pipeline lists `flaky`, which exits 3, and `deploy`, which depends on `test`:",
        {
          code: "rasp run release pipeline: 4 tasks, up to 14 at once\n✗ flaky failed, exit 3, 17ms\n  boom\n- test skipped after an earlier failure\n- deploy skipped, test did not pass\n✓ build 793ms\n\n  > build\n  > mkdir -p dist && cp src/math.ts dist/app.js\n✗ pipeline release: 1 passed (0 cached), 1 failed, 2 skipped in 797ms",
        },
        {
          table: {
            head: ["Exit code", "Meaning"],
            rows: [
              ["`0`", "Every task passed or was restored from the cache."],
              ["`1`", "At least one task failed."],
              [
                "`2`",
                "rasp could not start the run: an unknown target, an invalid `rasp.toml`, a dependency cycle or a bad `--report` value. The message starts with `rasp:`.",
              ],
            ],
          },
        },
        "Inside GitHub Actions (when `GITHUB_ACTIONS` is set) each task's log is wrapped in a collapsible `::group::`, every finding becomes an annotation on the diff, each failed task gets an error annotation with the last 20 lines of its log, and a markdown summary table is appended to the job summary. See [CI](/docs/ci/).",
      ],
    },
    {
      title: "Environment",
      blocks: [
        "Every `run` command sees these variables, on top of the task's `env` table:",
        {
          defs: [
            ["`RASP_TASK`", "The task name, such as `build`."],
            [
              "`RASP_TASK_ID`",
              "The instance id, such as `build#web` in a workspace task.",
            ],
            ["`RASP_ROOT`", "The project root."],
            ["`RASP_PACKAGE`", "The package name, in workspace tasks only."],
            [
              "`RASP_PACKAGE_DIR`",
              "The package directory, in workspace tasks only.",
            ],
          ],
        },
        "`RASP_CACHE_DIR` moves the cache. A relative value is resolved from the project root.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp run", text: "Run the `ci` pipeline." },
            {
              command: "rasp run release",
              text: "Run the pipeline or task named `release`.",
            },
            {
              command: "rasp run lint",
              text: "Run one built-in step with no configuration.",
            },
            {
              command: "rasp run build#web",
              text: "Build one workspace package and the packages it depends on.",
            },
            {
              command: "rasp run --affected=origin/main -j 4",
              text: "In a monorepo, run only what a branch touches, four tasks at a time.",
            },
            {
              command:
                "rasp run --report junit=reports/rasp.xml --report markdown=reports/summary.md",
              text: "Write a JUnit file for the CI test view and a markdown summary.",
            },
            {
              command: "rasp run --force",
              text: "Run everything again after a change rasp cannot see, such as a new compiler.",
            },
            {
              command: "rasp run --no-fail-fast --quiet",
              text: "Report every failure in one short run.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp run` covers the core of task runners such as Turborepo, Nx and Lerna for this purpose: a task graph with `^` dependencies across workspace packages, content-hash caching with restored outputs, parallelism and affected-only runs. It also covers simple Makefiles and chains of npm scripts. It caches on the local disk only; there is no remote cache shared between machines, so CI relies on saving `.rasp/cache` between jobs, which the [rasp GitHub Action](/docs/ci/) does for you.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "A `run` task with no `inputs` is never cached and runs every time. Add `inputs`, or `cache = true` to hash its whole directory.",
            "A task that depends on an uncached task is not cached either, because its key needs the key of every dependency.",
            "Inputs skip files ignored by git, `.git` and `.rasp`. If a task reads a generated file that git ignores, make the task that writes it a dependency so its key carries the change.",
            '`--affected` passes `--affected` to the built-in steps, which need a monorepo workspace. In a single-package repository the steps fail with `no workspace found`. Use a task with `args = ["--changed", "origin/main"]` on the `check` step instead.',
            "Run `rasp plan` to see the graph, what would run and what is cached, without running anything.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/pipelines/", label: "Pipelines guide" },
    { href: "/docs/ci/", label: "CI" },
    { href: "/docs/commands/plan/", label: "rasp plan" },
    { href: "/docs/commands/tasks/", label: "rasp tasks" },
    { href: "/docs/commands/cache/", label: "rasp cache" },
    { href: "/docs/monorepos/", label: "Monorepos" },
  ],
};

export default guide;
