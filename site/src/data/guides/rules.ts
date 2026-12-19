import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Setup",
  lead: "`rasp rules` lists every native rule with its level in the recommended and strict presets, whether it can fix itself, and a one-line summary. Use it to see what `rasp check` will run before you write a `rasp.toml`, or `--json` to feed the list to a script.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "The list is built into the binary, so it always matches the version you run. It does not read `rasp.toml`: the levels shown are the preset defaults, not your configured levels. The rules of bundled engines, such as `ruff/E501`, are not included; see [rasp lint](/docs/commands/lint/) for those.",
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "--json",
              text: 'Print a JSON array instead of the table. Each entry has `id`, `summary`, `recommended`, `strict` and `fixable`. Levels are `"error"`, `"warn"` or `"off"`.',
            },
          ],
        },
      ],
    },
    {
      title: "Output",
      blocks: [
        "The table has one row per rule: the id, the level in the recommended preset, the level in the strict preset, `fix` when the rule autofixes, and the summary.",
        {
          code: "no-em-dash            warning  error     fix  Forbids the em-dash character (U+2014) in code, docs and strings\nno-comments           off      error          Forbids code comments in every language, except machine-read directives and license blocks\nsecrets               error    error          Finds committed API keys, tokens and private keys\nconflict-markers      error    error          Finds leftover git merge conflict markers\n...",
        },
        "With `--json`:",
        {
          code: '[\n  {\n    "id": "no-em-dash",\n    "summary": "Forbids the em-dash character (U+2014) in code, docs and strings",\n    "recommended": "warn",\n    "strict": "error",\n    "fixable": true\n  },\n  ...\n]',
        },
        "The exit code is always `0`.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            { command: "rasp rules", text: "Print the table." },
            {
              command:
                "rasp rules --json | jq -r '.[] | select(.fixable) | .id'",
              text: "List the ids of rules that `--fix` can repair.",
            },
            {
              command:
                "rasp rules --json | jq -r '.[] | select(.recommended == \"off\") | .id'",
              text: "List the rules the default preset leaves off, the ones to consider turning on.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/rules/", label: "All rules" },
    { href: "/docs/commands/explain/", label: "rasp explain" },
    { href: "/docs/commands/check/", label: "rasp check" },
    { href: "/docs/configuration/", label: "Configuration" },
  ],
};

export default guide;
