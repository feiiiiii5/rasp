import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Pipelines",
  lead: "`rasp tasks` lists every pipeline and task you can pass to `rasp run`: the ones defined in `rasp.toml` and the built-in steps. Use it to see what a project offers before you run anything.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "rasp loads `rasp.toml` from the project root, the same way `rasp run` does, and prints two sorted lists. Pipelines show the tasks they list. Tasks show their `description`, or their command when they have none. The built-in steps are always listed, so the command works in a project with no configuration at all.",
        "`ci` appears as a pipeline even when you have not defined it, because `rasp run` falls back to the built-in `ci` pipeline of `check`, `fmt` and `lint`. If you define a task named `ci`, the built-in pipeline disappears from the list.",
        "`rasp tasks` takes no options and never runs a task.",
      ],
    },
    {
      title: "Output",
      blocks: [
        "With the configuration from the [pipelines guide](/docs/pipelines/), the output looks like this:",
        {
          code: "pipelines\n  ci               check, fmt, typos, test\n  release          test\ntasks\n  audit            rasp audit web\n  build            Bundle the app\n  check            rasp check\n  env              rasp env check\n  fmt              rasp fmt --check\n  lint             rasp lint\n  loc              rasp loc\n  schema           rasp schema validate\n  spell            rasp spell\n  test             npm test\n  typos            rasp spell src",
        },
        "The built-in steps are listed with the command each one runs:",
        {
          table: {
            head: ["Step", "Runs"],
            rows: [
              ["`check`", "`rasp check`"],
              ["`lint`", "`rasp lint`"],
              ["`fmt`", "`rasp fmt --check`"],
              ["`spell`", "`rasp spell`"],
              ["`loc`", "`rasp loc`"],
              ["`env`", "`rasp env check`"],
              ["`schema`", "`rasp schema validate`"],
              ["`audit`", "`rasp audit web`"],
            ],
          },
        },
        "A task you define with the same name as a step replaces that step everywhere, including in the built-in `ci` pipeline. The exit code is `0`, or `2` when `rasp.toml` is invalid.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp tasks",
              text: "List pipelines, tasks and built-in steps.",
            },
            {
              command: "rasp tasks | sed -n '/^tasks/,$p'",
              text: "Print only the tasks section.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/commands/run/", label: "rasp run" },
    { href: "/docs/commands/plan/", label: "rasp plan" },
    { href: "/docs/pipelines/", label: "Pipelines guide" },
  ],
};

export default guide;
