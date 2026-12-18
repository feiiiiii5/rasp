import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Pipelines",
  lead: "`rasp cache clean` deletes the task cache that `rasp run` keeps under `.rasp/cache` in your project. The next run does every task again and fills the cache back up.",
  sections: [
    {
      title: "The task cache",
      blocks: [
        "Every task that passes stores its log, findings and output files in `.rasp/cache`, under a key built from its command, inputs and environment. When the key matches on a later run, rasp restores the result instead of running the task. [Caching](/docs/pipelines/#caching) explains how keys are built.",
        "The cache carries its own `.gitignore` with `*`, so git never picks it up. It is safe to delete at any time.",
      ],
    },
    {
      title: "rasp cache clean",
      blocks: [
        "Deletes the task cache of the current project and prints what it did:",
        { code: "$ rasp cache clean\nremoved /home/you/shop/.rasp/cache\n$ rasp cache clean\nno cache at /home/you/shop/.rasp/cache" },
        "rasp finds the project root the same way `rasp run` does, so you can call it from any subdirectory. It exits `0` whether or not there was anything to delete.",
      ],
    },
    {
      title: "When to clean",
      blocks: [
        {
          list: [
            "A task depends on something its key does not cover, such as a compiler upgrade, and you want every task to run again. `rasp run --force` does that for one run without deleting anything.",
            "The cache has grown large. It is not pruned on its own.",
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
            ["`RASP_CACHE_DIR`", "Moves the task cache. A relative value resolves from the project root. `rasp cache clean` deletes the directory it names."],
          ],
        },
      ],
    },
    {
      title: "In CI",
      blocks: [
        "Save `.rasp/cache` between jobs so CI runs hit the task cache. The [rasp GitHub Action](/docs/ci/#the-rasp-action) restores and saves it with `actions/cache`, keyed by runner OS, pipeline, rasp version and commit. On other systems, cache the `.rasp/cache` path with your provider's cache feature.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp cache clean", text: "Delete this project's task results." },
            { command: "du -sh .rasp/cache", text: "See how much space the task cache uses." },
            { command: "rasp run --no-cache", text: "Run the pipeline without reading or writing the cache." },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/run/", label: "rasp run" },
    { href: "/docs/pipelines/", label: "Pipelines guide" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
