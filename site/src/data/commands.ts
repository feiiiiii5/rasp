export const commandGuides: Record<string, { intro: string; examples: string }> = {
  check: {
    intro: "Runs every enabled rule over the project. It is the default command, so `rasp` and `rasp check` are the same.",
    examples: "rasp\nrasp --fix\nrasp --changed main --format github\nrasp --staged --deny-warnings\nrasp --format sarif > rasp.sarif",
  },
  fmt: {
    intro: "Formats every supported file in place with Prettier-compatible engines, reading rasp.toml, Prettier, Biome and EditorConfig settings.",
    examples: "rasp fmt\nrasp fmt --check\nrasp fmt --diff src\nrasp fmt --list-different\nrasp fmt --range 10-20 src/app.ts\ncat a.ts | rasp fmt --stdin-filepath a.ts\nrasp fmt --config .prettierrc.json --log-level warn",
  },
  grep: {
    intro: "Searches file contents with a regular expression using ripgrep's engine and the same file walker as checks, so ignore files apply.",
    examples: 'rasp grep "fn main"\nrasp grep -i todo src\nrasp grep -F "a.b" -g "*.ts"\nrasp grep -l unsafe --json',
  },
  files: {
    intro: "Finds files and directories by name with a regular expression or a glob, like fd.",
    examples: 'rasp files config\nrasp files -g "*.toml"\nrasp files -t d test\nrasp files --hidden --json',
  },
  loc: {
    intro: "Counts files, lines, code, comments and blanks per language, like tokei, using the same comment lexer as the rules.",
    examples: "rasp loc\nrasp loc src\nrasp loc --json",
  },
  hooks: {
    intro: "Runs git hooks from [hooks.<name>] tables in rasp.toml, replacing husky, lefthook, pre-commit and simple-git-hooks. Pre-commit hooks see only staged content, and files fixed by rasp fmt or rasp lint --fix are staged again.",
    examples: "rasp hooks install\nrasp hooks list\nrasp hooks run pre-commit\nrasp hooks run --all-files pre-commit\nrasp hooks migrate --dry-run\nrasp hooks migrate --remove-sources\nRASP_SKIP_HOOKS=1 git commit -m \"wip\"",
  },
  workspaces: {
    intro: "Lists the packages of a pnpm, npm, yarn, bun, Cargo, go.work, uv, Turborepo or Nx monorepo with their dependencies, or the packages affected by a change.",
    examples: "rasp workspaces\nrasp workspaces --json\nrasp workspaces --affected=origin/main\nrasp check --affected=origin/main\nrasp fmt --check --affected",
  },
  deadcode: {
    intro: "Finds unused files, exports, types, enum members and dependencies in JavaScript and TypeScript like knip, dead Python code like vulture with deptry-style dependency checks, and unused Rust dependencies like cargo-machete.",
    examples: "rasp deadcode\nrasp deadcode --lang js --reporter json\nrasp deadcode --production --strict\nrasp deadcode --fix --allow-remove-files\nrasp deadcode --lang python --min-confidence 80\nrasp deadcode --lang python --make-whitelist > whitelist.py\nrasp deadcode --lang rust --fix",
  },
  new: {
    intro: "Creates a package from a ts, py or rust template and registers it in pnpm-workspace.yaml, package.json workspaces, Cargo.toml or the uv workspace.",
    examples: "rasp new package ui\nrasp new package @acme/ui --template ts\nrasp new package parser --template rust --dir crates/parser\nrasp new package data-tools --template py",
  },
  i18n: {
    intro: "Checks every locale against the source locale, extracts hardcoded strings from components, splits large catalogs into namespaces and hands missing translations to a coding agent, validating its reply before writing.",
    examples: "rasp i18n check\nrasp i18n check --format github --deny-warnings\nrasp i18n extract --write\nrasp i18n split messages/en.json --all-locales\nrasp i18n merge messages/en\nrasp i18n translate\nrasp i18n translate --agent claude --locale fr --yes\nrasp i18n translate --print-prompt > prompt.md",
  },
  audit: {
    intro: "Runs real Lighthouse against URLs or a built static directory that rasp serves itself, on mobile and desktop, takes the median of several runs, and checks category scores, Core Web Vitals and resource sizes against budgets and a saved baseline. An offline static audit of the HTML and assets runs alongside it.",
    examples: "rasp audit web site/dist\nrasp audit web https://example.com --runs 5\nrasp audit web --static-only dist\nrasp audit web dist --page / --page /docs/ --form-factor mobile\nrasp audit web dist --update-baseline\nrasp audit web --format markdown --report-dir .rasp/audit",
  },
  rules: {
    intro: "Lists every built-in rule with its level in the recommended and strict presets and whether it autofixes.",
    examples: "rasp rules\nrasp rules --json",
  },
  explain: {
    intro: "Explains one rule: what it flags, its levels in each preset, whether it autofixes and how to configure or suppress it.",
    examples: "rasp explain no-em-dash\nrasp explain secrets",
  },
  schema: {
    intro: "Prints the JSON Schema for rasp.toml. `rasp schema validate` checks JSON, YAML and TOML files against JSON Schema from $schema, [schema] mappings, typed rules in rasp.toml or the SchemaStore catalog.",
    examples: "rasp schema\nrasp schema validate\nrasp schema validate config/ --format github\nrasp schema validate data.json --schema schemas/data.json\nrasp schema validate --offline",
  },
  env: {
    intro: "Checks .env and .env.* files against a typed schema from rasp.toml or .env.schema, reports missing required variables and keeps .env.example in sync. Values are never printed.",
    examples: "rasp env check\nrasp env check .env.production\nrasp env check --process --format github\nrasp env check --deny-warnings",
  },
  run: {
    intro: "Runs a task or pipeline from rasp.toml: dependencies first, independent tasks in parallel, and tasks whose inputs have not changed restored from the cache. With no target it runs the ci pipeline.",
    examples: "rasp run\nrasp run release\nrasp run build#web\nrasp run --affected=origin/main -j 4\nrasp run --report junit=rasp.xml --report gitlab=gl-code-quality.json\nrasp run lint --force",
  },
  plan: {
    intro: "Prints the task graph a run would execute, level by level, with what would run and what is cached. Nothing is run.",
    examples: "rasp plan\nrasp plan release --json\nrasp plan build --affected=origin/main",
  },
  tasks: {
    intro: "Lists the pipelines and tasks from rasp.toml together with the built-in steps.",
    examples: "rasp tasks",
  },
  cache: {
    intro: "Manages the task cache under .rasp/cache.",
    examples: "rasp cache clean",
  },
  init: {
    intro: "Sets up rasp in the current project. With --agents it merges Claude Code hooks into .claude/settings.json and adds rasp to .mcp.json, keeping existing keys. With --ci github it writes a workflow that runs a rasp pipeline with the rasp GitHub Action, or the reusable workflow with --reusable.",
    examples: "rasp init --agents\nrasp init --ci github\nrasp init --ci github --pipeline release --reusable",
  },
  mcp: {
    intro: "Runs a Model Context Protocol server over stdio so coding agents can call rasp as tools.",
    examples: "rasp mcp",
  },
  hook: {
    intro: "Runs as a coding agent hook, reading the hook payload as JSON on stdin and answering in the format the agent expects.",
    examples: "rasp hook claude post-tool\nrasp hook claude stop\nrasp hook claude session-start",
  },
};
