import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Agents",
  lead: "`rasp mcp` runs a Model Context Protocol server over stdio. Any MCP client, such as a coding agent or an editor, can then call rasp as tools: check files, apply safe fixes, explain rules, summarize the project and work on translations. Use it when an agent has no hooks, or when you want the agent to decide when to check.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "The client starts `rasp mcp` as a child process and sends JSON-RPC messages, one per line, on stdin. rasp answers on stdout. The server speaks MCP protocol version `2025-06-18` and supports `initialize`, `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/templates/list`, `resources/read`, `prompts/list` and `prompts/get`. Notifications get no reply.",
        "Every call works on the project in the server's current directory. rasp finds the project root and `rasp.toml` the same way `rasp check` does, so the client should start the server in the repository. Paths in tool arguments are relative to the project root.",
        "Tool results come back twice: as a JSON string in `content` for clients that only read text, and as `structuredContent` for clients that read structured output. Errors are returned as tool results with `isError: true` and a message that says how to fix the call, so the agent can retry.",
        "When it starts, the server tells the client: call `context` first for a repo summary, `check` after editing files, `fix` to apply safe autofixes and `explain` for any rule id.",
      ],
    },
    {
      title: "Tools",
      blocks: [
        {
          table: {
            head: ["Tool", "What it does", "Arguments"],
            rows: [
              [
                "`check`",
                "Runs rasp's checks and returns the diagnostics with counts of errors, warnings and files checked. Never changes files.",
                "`paths` (array of strings), `changed` (boolean: only files changed since `HEAD` plus untracked files)",
              ],
              [
                "`fix`",
                "Applies rasp's safe autofixes and returns a unified diff per changed file.",
                "`paths` (array of strings), `dry_run` (boolean, default `false`: preview the diffs without writing)",
              ],
              [
                "`audit`",
                "Runs Lighthouse on every page of a built site or of live URLs, as [`rasp audit web`](/docs/commands/audit/) does. Returns the problems grouped by cause with their pages, points, element, source file when known and what to change, and the pages with the lowest scores. A second call continues where a cancelled one stopped.",
                "`target` (a folder in the project or a URL, default `[audit.web]`), `pages`, `include`, `exclude` (arrays), `sitemap`, `static_only` (booleans), `sample`, `runs` (integers), `form_factor` (`mobile` or `desktop`)",
              ],
              [
                "`explain`",
                "Describes one rule: what it flags, its levels in each preset and whether it autofixes.",
                "`rule` (required, a rule id such as `no-em-dash`)",
              ],
              [
                "`rules`",
                "Lists every built-in rule with its preset levels and autofix support.",
                "none",
              ],
              [
                "`context`",
                "Returns a short repo summary: languages by file count, package managers, monorepo markers, rasp.toml settings and top-level directories.",
                "none",
              ],
              [
                "`i18n_check`",
                "Checks every locale against the source locale, as [`rasp i18n check`](/docs/commands/i18n/) does, and returns diagnostics plus completion per locale.",
                "`locales` (array), `usage` (boolean, default `true`: scan code for used and unused keys)",
              ],
              [
                "`i18n_missing`",
                "Lists messages that still need a translation, per locale, with the source text and the plural categories each locale needs.",
                "`locales` (array), `include_untranslated` (boolean: also list values identical to the source), `limit` (integer, default 200)",
              ],
              [
                "`i18n_apply`",
                "Validates translations against their source messages (placeholders, ICU plural and select branches, tags) and writes the valid ones into the locale files.",
                "`translations` (required, locale to item id to text; plural messages take an object of category to text), `dry_run` (boolean)",
              ],
            ],
          },
        },
        "`fix` always writes when `dry_run` is not set. The `[agents] autofix` setting only affects hooks, not this tool.",
      ],
    },
    {
      title: "Resources",
      blocks: [
        {
          table: {
            head: ["URI", "Type", "Content"],
            rows: [
              [
                "`rasp://rules`",
                "JSON",
                "Every rule with its summary, preset levels and whether it autofixes.",
              ],
              [
                "`rasp://rules/{id}`",
                "Markdown",
                "One rule: what it checks, its levels and how to configure or suppress it. This is a resource template.",
              ],
              [
                "`rasp://config`",
                "TOML",
                "The `rasp.toml` that applies to this project, or a note that defaults apply.",
              ],
              [
                "`rasp://context`",
                "Text",
                "Languages, package managers, monorepo layout and rasp settings for this project.",
              ],
              [
                "`rasp://skill`",
                "Markdown",
                "The rasp skill document: how to use rasp while editing code.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "Prompts",
      blocks: [
        {
          table: {
            head: ["Prompt", "Arguments", "What it does"],
            rows: [
              [
                "`fix-findings`",
                "`paths` (optional, space separated, defaults to files changed since `HEAD`)",
                "Runs the checks and asks the agent to fix every error rasp reports.",
              ],
              [
                "`explain-rule`",
                "`rule` (required)",
                "Gives the agent the rule's documentation and asks it to explain the rule with an example that breaks it and how to fix it.",
              ],
              [
                "`setup-rasp`",
                "none",
                "Walks the agent through adding `rasp.toml`, agent hooks and CI to the project.",
              ],
            ],
          },
        },
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "With Zed, which has no hooks, or with any other MCP client.",
            "Next to hooks, so the agent can also run `check` on a whole directory, preview fixes with `fix` and look rules up with `explain`.",
            "To let an agent translate missing strings with `i18n_missing` and `i18n_apply`, with rasp validating every message before it is written.",
          ],
        },
        "If you only want findings fed back after every edit, hooks are enough. See [`rasp hook`](/docs/commands/hook/).",
      ],
    },
    {
      title: "Options",
      blocks: [
        "`rasp mcp` takes no options. Everything is chosen per call by the client.",
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "`rasp init --agents` registers the server for every agent it sets up. The entry it writes to `.mcp.json` for Claude Code, and to `.cursor/mcp.json` and `.gemini/settings.json`, is:",
        {
          title: ".mcp.json",
          code: '{\n  "mcpServers": {\n    "rasp": {\n      "command": "rasp",\n      "args": ["mcp"]\n    }\n  }\n}',
        },
        "Codex gets a table in `.codex/config.toml`:",
        {
          title: ".codex/config.toml",
          code: '[mcp_servers.rasp]\ncommand = "rasp"\nargs = ["mcp"]',
        },
        'Zed gets `context_servers.rasp` in `.zed/settings.json`, and GitHub Copilot gets `servers.rasp` with `"type": "stdio"` in `.vscode/mcp.json`. For any other client, register the command `rasp` with the argument `mcp`.',
        "The tools read the project's `rasp.toml` on every call, so changes apply without restarting the server.",
      ],
    },
    {
      title: "Output",
      blocks: [
        "A `check` call with `changed: true` in a project with one broken JSON file and one line of trailing whitespace returns this `structuredContent`:",
        {
          code: '{\n  "diagnostics": [\n    {\n      "rule": "json-syntax",\n      "severity": "error",\n      "path": "config.json",\n      "line": 1,\n      "column": 18,\n      "end_line": 1,\n      "end_column": 18,\n      "message": "invalid JSON: key must be a string at line 1 column 18",\n      "source": "{ \\"name\\": \\"shop\\",, }",\n      "fixable": false\n    },\n    {\n      "rule": "trailing-whitespace",\n      "severity": "warn",\n      "path": "src/b.ts",\n      "line": 1,\n      "column": 20,\n      "end_line": 1,\n      "end_column": 22,\n      "message": "trailing whitespace",\n      "source": "export const b = 2;  ",\n      "fixable": true\n    }\n  ],\n  "errors": 1,\n  "warnings": 1,\n  "files_checked": 2\n}',
        },
        "A `fix` call with `dry_run: true` on the same project returns the diff it would apply:",
        {
          code: '{\n  "dry_run": true,\n  "files": [\n    {\n      "path": "src/b.ts",\n      "diff": "--- a/src/b.ts\\n+++ b/src/b.ts\\n@@ -1 +1 @@\\n-export const b = 2;  \\n+export const b = 2;\\n"\n    }\n  ]\n}',
        },
        "The server runs until stdin closes, then exits `0`.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp init --agents",
              text: "Register the server, along with the hooks, for Claude Code and every agent the project already uses.",
            },
            {
              command: "rasp init --agents zed",
              text: "Register the server for Zed only.",
            },
            {
              command:
                'printf \'%s\\n\' \'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\' \'{"jsonrpc":"2.0","id":2,"method":"tools/list"}\' | rasp mcp',
              text: "Talk to the server by hand and list its tools.",
            },
            {
              command:
                'printf \'%s\\n\' \'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"fix","arguments":{"paths":["src"],"dry_run":true}}}\' | rasp mcp',
              text: "Preview the fixes rasp would make under `src`.",
            },
          ],
        },
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "If a tool says `no such path`, the path does not exist under the project root. Pass paths relative to the root, and make sure the client starts the server in the repository.",
            "`changed: true` needs a git repository. Call `check` without it to check everything.",
            "A broken `rasp.toml` makes every tool return an error that names the problem. Fix it, see `rasp schema`, and call again.",
            "Windsurf and Cline keep MCP servers in user level settings. Add `rasp` with the argument `mcp` there yourself.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/agents/", label: "Coding agents" },
    { href: "/docs/commands/hook/", label: "rasp hook" },
    { href: "/docs/commands/init/", label: "rasp init" },
    { href: "/docs/commands/i18n/", label: "rasp i18n" },
    { href: "/docs/rules/", label: "All rules" },
  ],
};

export default guide;
