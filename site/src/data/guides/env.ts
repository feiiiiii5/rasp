import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Validate",
  lead: "`rasp env check` validates your `.env` files against a typed schema, reports required variables that are missing, and keeps `.env.example` in sync with what the project really uses. It never prints a value from an env file, so its output is safe to show in CI logs.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp env check` runs in four steps:",
        {
          numbered: [
            "It finds the project root: the directory of the nearest `rasp.toml`, or the git root when there is none.",
            "It loads the schema. Variables come from `.env.schema` at the root, then from `[env.vars]` in `rasp.toml`, which wins for a variable declared in both.",
            "It reads the env files: the files you name, or `[env].files`, or every `.env` and `.env.*` file in the root. Files ending in `.example`, `.sample`, `.template`, `.schema`, `.dist` or `.defaults` are never treated as env files.",
            "It checks each file. A `.env.<name>` file is layered on top of `.env`, so `.env.production` only needs the keys it changes. Then it compares everything against `.env.example`.",
          ],
        },
        "The env file parser accepts `KEY=VALUE`, an `export ` prefix, single, double and backtick quotes, values that span lines inside quotes, escapes in double quotes, and `#` comments, including a comment after a value that follows a space.",
        "With no schema at all, rasp still checks syntax and duplicate keys, and keeps `.env.example` in sync.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "In CI, to fail a build when a deploy would start with a missing or malformed variable.",
            "In a pre-commit hook, to catch a typo in `.env.example` or a real secret pasted into it.",
            "With `--process`, at the start of a CI job or a container, to check the variables the platform injected.",
          ],
        },
        "It checks values that live in env files or the process environment. It does not load variables into your app, and it does not scan your code for `process.env` reads.",
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "[FILES]...",
              text: "Env files to check.",
              default:
                "`[env].files`, or `.env` and `.env.*` in the project root",
            },
            {
              flag: "--process",
              text: "Also check the current process environment against the schema. Only variables the schema declares are read, and a required variable that is not set is an error.",
            },
            {
              flag: "--format <FORMAT>",
              text: "`pretty`, `compact`, `json`, `sarif`, `github`, `junit` or `gitlab`.",
              default: "`pretty`, or `github` inside GitHub Actions",
            },
            {
              flag: "--deny-warnings",
              text: "Exit `1` when there are warnings, not only errors.",
            },
            {
              flag: "-q, --quiet",
              text: "Print only the problem count, without findings or the timing line. `json`, `sarif`, `junit` and `gitlab` print in full, and `github` keeps its annotations.",
            },
            {
              flag: "--config <CONFIG>",
              text: "Use this `rasp.toml`. Its directory becomes the project root.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "Settings live under `[env]` in `rasp.toml`. Each variable is a table under `[env.vars]`:",
        {
          code: '[env]\nfiles = [".env", ".env.*", "config/*.env"]\nexample = "config/env.example"\nallow_extra = false\n\n[env.vars.DATABASE_URL]\ntype = "url"\nrequired = true\nsecret = true\n\n[env.vars.PORT]\ntype = "int"\nmin = 1\nmax = 65535\ndefault = 3000\n\n[env.vars.LOG_LEVEL]\ntype = "enum"\nvalues = ["debug", "info", "warn", "error"]',
        },
        {
          defs: [
            [
              "`files`",
              "Globs, relative to the root, for the env files to check. When set, rasp searches subdirectories too, skipping `.git`, `node_modules`, `.rasp` and `target`.",
            ],
            [
              "`example`",
              "The example file to keep in sync. Default: `.env.example`.",
            ],
            [
              "`schema`",
              "An env-style schema file to read instead of `.env.schema`. It is an error if it does not exist.",
            ],
            [
              "`allow_extra`",
              "When `true`, variables the schema does not declare are not reported. Default: `false`.",
            ],
            [
              "`vars.<NAME>`",
              "One variable: `type`, `required`, `default`, `secret`, `values`, `pattern`, `min`, `max` and `description`. Every type and key is explained in the [env validation guide](/docs/env/).",
            ],
          ],
        },
        "The types are `string`, `int`, `float`, `bool`, `url`, `email`, `enum`, `regex` and `json`. A schema with a mistake, such as an `enum` with no `values` or a `default` that fails its own type, stops the run with exit code `2`.",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Findings name the file, the line and the variable, never its value:",
        {
          code: ".env.production\n       1:1  error  PORT must be at most 65535  env-type\n       2:1  error  LOG_LEVEL must be one of debug, info, warn, error  env-type\n       3:1  warn   DEBUG is not declared in the env schema  env-unknown\n\n✗ 2 errors and 1 warning in 1 file\nChecked 1 file in 845µs",
        },
        {
          table: {
            head: ["Rule", "Level", "Reported when"],
            rows: [
              [
                "`env-type`",
                "error",
                "A value does not match its type, range, enum or pattern, or a required variable is empty.",
              ],
              [
                "`env-missing`",
                "error",
                "A required variable with no default is not set.",
              ],
              [
                "`env-syntax`",
                "error",
                "A line is not `KEY=VALUE`, a name is invalid, or a quote is never closed.",
              ],
              [
                "`env-schema`",
                "error",
                "A line in `.env.schema` has an unknown decorator or a bad value.",
              ],
              [
                "`env-unknown`",
                "warning",
                "A variable is not declared in the schema. Off with `allow_extra = true`.",
              ],
              [
                "`env-duplicate`",
                "warning",
                "A variable is set twice in one file.",
              ],
              [
                "`env-example-missing`",
                "warning",
                "A variable that is set in an env file or declared in the schema is missing from the example file.",
              ],
              [
                "`env-example-extra`",
                "warning",
                "The example lists a variable that `.env` does not set and that has no default.",
              ],
              [
                "`env-example-secret`",
                "warning",
                "A secret variable has a real-looking value in the example file.",
              ],
            ],
          },
        },
        "The exit code is `0` when there are no errors, `1` when there are errors (or warnings with `--deny-warnings`), and `2` when the command cannot run, for example because the schema is invalid.",
      ],
    },
    {
      title: "CI and git hooks",
      blocks: [
        "In GitHub Actions the default format is `github`, so findings show up as annotations. Check the variables your workflow injects with `--process`:",
        {
          title: ".github/workflows/rasp.yml",
          code: "- run: rasp env check --process --deny-warnings\n  env:\n    DATABASE_URL: ${{ secrets.DATABASE_URL }}",
        },
        "In a [pipeline](/docs/pipelines/), the built-in `env` task runs `rasp env check`:",
        { code: '[pipelines.ci]\ntasks = ["check", "env", "schema"]' },
        "As a [git hook](/docs/hooks/), run it before each commit:",
        {
          code: '[[hooks.pre-commit.commands]]\nname = "env"\nrun = "rasp env check"',
        },
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp env check",
              text: "Check every env file in the project root.",
            },
            {
              command: "rasp env check .env.production",
              text: "Check one file, layered on `.env`.",
            },
            {
              command: "rasp env check --process",
              text: "Also check the variables set in the current shell or CI job.",
            },
            {
              command: "rasp env check --format compact",
              text: "Print one finding per line, for logs and editors.",
            },
            {
              command: "rasp env check -q --deny-warnings",
              text: "Fail on any warning and print only the summary.",
            },
            {
              command: "rasp env check --format sarif > env.sarif",
              text: "Write a SARIF report for code scanning.",
            },
          ],
        },
      ],
    },
    {
      title: "What it replaces",
      blocks: [
        "`rasp env check` covers what teams usually put together from an env linter, a schema library that validates `process.env` at startup, and a script that diffs `.env.example`. It does this before the app starts and without a language runtime. There is no parity suite against another tool, because there is no single tool it ports.",
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          defs: [
            [
              "My example file is checked as an env file",
              "With custom `files` globs, an example named like `config/example.env` matches them. Name it so it ends in `.example`, such as `config/env.example`, and set `example` to that path.",
            ],
            [
              "A required variable is reported in `.env.example`",
              "If your `files` globs match the example file, it is validated as a real env file. See the entry above.",
            ],
            [
              "`--process` reports a variable as missing",
              "The variable is required and not set in the environment of the `rasp` process. Set it, give it a `default`, or mark it `required = false`.",
            ],
            [
              "Values never appear in messages",
              "That is on purpose. Open the file at the reported line to see the value.",
            ],
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/env/", label: "Env validation guide" },
    { href: "/docs/commands/schema/", label: "rasp schema" },
    { href: "/docs/pipelines/", label: "Pipelines" },
    { href: "/docs/ci/", label: "CI" },
  ],
};

export default guide;
