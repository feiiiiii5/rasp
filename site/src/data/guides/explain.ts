import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Setup",
  lead: "`rasp explain <RULE>` prints what one native rule checks, its level in each preset, whether it autofixes, and how to configure or suppress it. Reach for it when a finding names a rule you do not recognize.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "The text is built into the binary and does not read `rasp.toml`, so it shows the preset defaults. It covers rasp's own rules, the ones `rasp rules` lists. For a ruff rule use `rasp lint --explain`, as described on the [rasp lint](/docs/commands/lint/) page. Each rule also has a longer page on this site, linked from [All rules](/docs/rules/).",
      ],
    },
    {
      title: "Arguments",
      blocks: [
        {
          options: [
            {
              flag: "<RULE>",
              text: "A rule id from `rasp rules`, such as `secrets` or `max-lines`.",
            },
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        {
          code: '$ rasp explain max-lines\nmax-lines\n\nKeeps files under a line budget (option: max, default 800)\n\nrecommended preset: off\nstrict preset:      warning\nautofix:            no\n\nConfigure in rasp.toml:\n\n[rules]\nmax-lines = "error"\n\nSuppress one line with a `rasp-ignore max-lines` comment.',
        },
        "The exit code is `0` for a known rule. An unknown id prints an error on stderr and exits `2`:",
        {
          code: "$ rasp explain nope\nrasp: unknown rule `nope`; run `rasp rules` to list them",
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp explain secrets",
              text: "Read what the secrets rule looks for.",
            },
            {
              command:
                "rasp rules --json | jq -r '.[].id' | xargs -n1 rasp explain",
              text: "Print the explanation of every rule in one go.",
            },
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/rules/", label: "All rules" },
    { href: "/docs/commands/rules/", label: "rasp rules" },
    { href: "/docs/configuration/", label: "Configuration" },
  ],
};

export default guide;
