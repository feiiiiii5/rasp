import type { CommandGuide } from "../commands";
import { version } from "../site";

const guide: CommandGuide = {
  group: "Setup",
  lead: "`rasp init` sets rasp up in a project. On its own it finds the ecosystems in the repository and installs the pinned tools they need. With `--agents` it wires rasp into your coding agents, and with `--ci github` it writes a GitHub Actions workflow. Every mode is safe to run again.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "`rasp init` always works on the root of the git repository you run it in, even from a subdirectory. Outside a git repository it uses the current directory. It has three modes, and you can combine `--agents` and `--ci` in one call.",
        { h3: "Plain init: tools for your ecosystems" },
        "With no flags, rasp walks the project, honoring `.gitignore` and including hidden directories such as `.github`, and looks for files that need an external tool: shell scripts, Dockerfiles, GitHub Actions workflows, Go, Swift, Kotlin, Dart, Rust, Terraform, C and C++, Java, protobuf, PHP, Ruby, Markdown and SQL. For each ecosystem it either says which toolchain of yours it uses, or downloads the pinned official binary, checks it against a SHA-256 built into rasp and prints where it lives. Tools rasp would otherwise download on first use are fetched now, so the first `rasp lint` does not wait on the network.",
        "Plain init does not write any file in your project. It does not create a `rasp.toml`.",
        { h3: "Agents: hooks, MCP and a skill" },
        "`--agents` writes each agent's own hook and MCP configuration so the agent runs [`rasp hook`](/docs/commands/hook/) after it edits a file, before it stops and when a session starts, and can call [`rasp mcp`](/docs/commands/mcp/) as a tool server. For Claude Code it also writes the rasp skill. Existing files are read and merged: rasp adds its own entries and keeps every other key, and it skips an entry that is already there. The [coding agents guide](/docs/agents/) lists every file it writes for each agent.",
        "Without a list, `--agents` sets up Claude Code plus every other agent whose marker already exists in the project: `.codex`, `.cursor`, `.gemini`, `.windsurf`, `.clinerules`, `.zed`, or `.github/copilot-instructions.md` for GitHub Copilot. Name agents to choose exactly which ones, or pass `all`.",
        { h3: "CI: a GitHub Actions workflow" },
        "`--ci github` writes `.github/workflows/rasp.yml`. The workflow runs on pull requests and on pushes to `main`, checks out the full history so `--changed` and `--affected` work, and runs `rasp run <pipeline>` with the `pulkitxm/rasp` action pinned to the version of rasp that wrote it. It also adds `.rasp/cache/` to `.gitignore` unless `.rasp` or `.rasp/cache` is already ignored. See [CI](/docs/ci/) for what the action does.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        {
          list: [
            "Once, when you add rasp to a project, to fetch tools and wire your agents.",
            "When you start using a new coding agent in the project. Rerun `rasp init --agents` and only the new agent is added.",
            "On a CI image or a new machine, to download every managed tool up front, before the network is restricted.",
            "When you want a working rasp workflow in CI without writing YAML.",
          ],
        },
        "You do not need it to use rasp. `rasp` checks a project with no setup at all, and managed tools download themselves the first time a command needs them.",
      ],
    },
    {
      title: "Options",
      blocks: [
        { h3: "Agents" },
        {
          options: [
            {
              flag: "--agents [<AGENT>...]",
              text: "Wire hooks, MCP and the rasp skill into coding agents. Takes `claude`, `codex`, `cursor`, `gemini`, `windsurf`, `cline`, `zed`, `copilot` or `all`, separated by commas or spaces. With no value, sets up Claude Code plus every agent whose config directory exists.",
            },
          ],
        },
        { h3: "CI" },
        {
          options: [
            {
              flag: "--ci <PROVIDER>",
              text: "Write a CI workflow that runs a rasp pipeline. `github` is the only provider.",
            },
            {
              flag: "--pipeline <PIPELINE>",
              text: "The pipeline the workflow runs. Needs `--ci`.",
              default: "`ci`",
            },
            {
              flag: "--reusable",
              text: "Call the reusable workflow `pulkitxm/rasp/.github/workflows/rasp.yml` instead of using the action in your own job. Needs `--ci`.",
            },
            {
              flag: "--force",
              text: "Replace `.github/workflows/rasp.yml` if it already exists. Without it, rasp refuses to overwrite the file.",
            },
          ],
        },
      ],
    },
    {
      title: "Environment variables",
      blocks: [
        "Plain init installs tools through the same managed tool cache as `rasp fmt` and `rasp lint`. These variables change where they come from:",
        {
          defs: [
            [
              "`RASP_TOOLS_DIR`",
              "Install managed tools here instead of `rasp/tools` in your user cache directory.",
            ],
            [
              "`RASP_OFFLINE`",
              "Never download. A tool that is not installed yet fails with an error that names it.",
            ],
            [
              "`RASP_SHFMT`, `RASP_SHELLCHECK`, `RASP_HADOLINT`, `RASP_ACTIONLINT` and the other `RASP_<TOOL>` variables",
              "Use this local binary instead of the managed one. rasp also tells you to set it when a tool has no official build for your platform.",
            ],
          ],
        },
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Plain init in a repository with a shell script, a SQL file and a README prints one line per tool:",
        {
          lang: "output",
          code: "sql: uses sqruff, compiled into rasp\nshell: shfmt 3.15.0 at ~/.cache/rasp/tools/shfmt-3.15.0/shfmt\nshell: shellcheck 0.12.0 at ~/.cache/rasp/tools/shellcheck-0.12.0/shellcheck\nmarkdown: lychee 0.24.2 at ~/.cache/rasp/tools/lychee-0.24.2/lychee",
        },
        "In a project with nothing that needs a tool it prints:",
        {
          code: "no ecosystem here needs an external tool; run `rasp init --agents` to wire coding agents or `rasp init --ci github` to add a CI workflow",
        },
        "When it finds a site and `rasp.toml` has no `[audit.web]` yet, plain init also suggests how to audit every page. It knows Astro, Next.js, Nuxt, SvelteKit, Hugo, Eleventy, Docusaurus, VitePress, Jekyll and folders that are already built. It only prints the lines and changes no file:",
        {
          code: 'Astro site in site: to audit every page with Lighthouse, add this to rasp.toml, build the site and run `rasp audit web`\n\n[audit.web]\ndir = "site/dist"',
        },
        "`--agents` prints one line per change. In a fresh repository with a `.cursor` directory:",
        {
          code: ".claude/settings.json: added PostToolUse hook `rasp hook claude post-tool`\n.claude/settings.json: added Stop hook `rasp hook claude stop`\n.claude/settings.json: added SessionStart hook `rasp hook claude session-start`\n.mcp.json: added mcpServers.rasp\n.claude/skills/rasp/SKILL.md: created\n.cursor/hooks.json: added afterFileEdit hook `rasp hook cursor post-tool`\n.cursor/hooks.json: added stop hook `rasp hook cursor stop`\n.cursor/hooks.json: added sessionStart hook `rasp hook cursor session-start`\n.cursor/mcp.json: added mcpServers.rasp",
        },
        "Run it again and nothing changes:",
        { code: "rasp agent integration already configured, nothing changed" },
        "`--ci github` prints what it wrote:",
        {
          code: ".github/workflows/rasp.yml: runs `rasp run ci` on pull requests and pushes to main\n.gitignore: added .rasp/cache/",
        },
        "The workflow it writes, for rasp " + version + ":",
        {
          title: ".github/workflows/rasp.yml",
          code:
            "name: rasp\n\non:\n  pull_request:\n  push:\n    branches: [main]\n\npermissions:\n  contents: read\n\njobs:\n  rasp:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v5\n        with:\n          fetch-depth: 0\n      - uses: pulkitxm/rasp@v" +
            version +
            "\n        with:\n          version: v" +
            version +
            "\n          pipeline: ci",
        },
        "With `--pipeline release --reusable` the job calls the reusable workflow instead:",
        {
          title: ".github/workflows/rasp.yml",
          code:
            "jobs:\n  rasp:\n    uses: pulkitxm/rasp/.github/workflows/rasp.yml@v" +
            version +
            "\n    with:\n      pipeline: release\n      version: v" +
            version,
        },
        "The exit code is `0` on success and `2` on an error: a config file that is not valid JSON or TOML, a workflow that already exists without `--force`, a failed download, or `--pipeline` or `--reusable` without `--ci`.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command: "rasp init",
              text: "Find the ecosystems in this repository and install the tools they need.",
            },
            {
              command: "rasp init --agents",
              text: "Wire Claude Code and every agent the project already has a config directory for.",
            },
            {
              command: "rasp init --agents codex,zed",
              text: "Wire only Codex and Zed.",
            },
            {
              command: "rasp init --agents=all",
              text: "Wire all eight supported agents.",
            },
            {
              command: "rasp init --ci github",
              text: "Add a workflow that runs the `ci` pipeline on pull requests and pushes to main.",
            },
            {
              command:
                "rasp init --ci github --pipeline release --reusable --force",
              text: "Replace the workflow with one that runs the `release` pipeline through the reusable workflow.",
            },
            {
              command: "rasp init --agents claude --ci github",
              text: "Set up Claude Code and CI in one step.",
            },
            {
              command: "RASP_TOOLS_DIR=/opt/rasp-tools rasp init",
              text: "Install the managed tools into a shared directory, for example when baking a CI image.",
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
            "`--agents` accepts JSON with comments and trailing commas in existing config files, but writes them back as plain JSON, so comments in those files are lost. Commit before you run it if you want to compare.",
            "A config file that cannot be parsed stops the run with `<path> is not valid JSON; fix it and rerun`, and nothing is written for that agent.",
            "Windsurf and Cline keep MCP servers in user level settings, so `--agents` cannot add `rasp mcp` for them. Add it in the agent's own MCP settings.",
            "The workflow pins the action to the rasp version that wrote it. After you upgrade rasp, rerun with `--force` or edit the two `v` tags by hand.",
            "Plain init needs network access the first time each tool is installed. A tool with no official build for your platform fails with a message that names the `RASP_<TOOL>` variable to point at a local binary.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/agents/", label: "Coding agents" },
    { href: "/docs/ci/", label: "CI" },
    { href: "/docs/languages/", label: "Languages" },
    { href: "/docs/pipelines/", label: "Pipelines" },
    { href: "/docs/commands/hook/", label: "rasp hook" },
    { href: "/docs/commands/mcp/", label: "rasp mcp" },
  ],
};

export default guide;
