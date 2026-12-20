export const pageTitles: Record<string, string> = {
  "/docs/": "Getting started with rasp",
  "/docs/overview/": "What is rasp? One binary that keeps a repository clean",
  "/docs/configuration/": "rasp.toml configuration reference",
  "/docs/maintaining-config/":
    "Keep rasp.toml small and correct as your project grows",
  "/docs/raspignore/": ".raspignore: keep files out of every rasp command",
  "/docs/languages/": "Supported languages, formatters and linters",
  "/docs/hooks/": "Git hooks from rasp.toml, replacing husky and lefthook",
  "/docs/pipelines/": "Pipelines: cached, parallel tasks with rasp run",
  "/docs/ci/": "Run rasp in CI with GitHub Actions or GitLab",
  "/docs/monorepos/": "Monorepos: workspaces and affected-only checks",
  "/docs/deadcode/":
    "Find dead code in JavaScript, TypeScript, Python and Rust",
  "/docs/doctor/":
    "Project health: score a codebase with rasp doctor and rule packs",
  "/docs/agents/": "Coding agents: rasp hooks and MCP tools",
  "/docs/i18n/": "Translations: check, extract and translate locale files",
  "/docs/audit/": "Web audits: Lighthouse budgets and regressions in CI",
  "/docs/env/": "Validate .env files against a typed schema",
  "/docs/schemas/": "Validate JSON, YAML and TOML against JSON Schema",
  "/docs/performance/":
    "Performance: the parallel walk, result cache and task cache",
  "/docs/roadmap/": "rasp roadmap: shipped and coming next",
  "/docs/commands/": "All rasp commands",
  "/docs/rules/": "All rasp rules and their levels",
};

export const commandTitles: Record<string, string> = {
  check: "native checks for secrets, conflicts and whitespace",
  rules: "list every rule and its levels",
  explain: "explain what a rule flags",
  fmt: "format every language, Prettier and ruff compatible",
  lint: "lint every language with ruff, oxlint and more",
  spell: "find misspellings in code and docs",
  schema: "validate JSON, YAML and TOML files",
  env: "validate .env files against a schema",
  mcp: "an MCP server for coding agents",
  hook: "hooks for coding agents",
  init: "set up tools, CI and coding agents",
  grep: "search file contents with ripgrep built in",
  files: "find files by name, like fd",
  loc: "count lines of code, like tokei",
  hooks: "git hooks from rasp.toml",
  workspaces: "monorepo packages and their graph",
  i18n: "check and translate locale files",
  audit: "Lighthouse budgets and regressions",
  new: "create a workspace package",
  run: "cached, parallel tasks and pipelines",
  plan: "preview a task graph before running it",
  tasks: "list tasks and pipelines",
  deadcode: "unused files, exports and dependencies",
  doctor: "a health score with strict rule packs",
  cache: "inspect and clear the caches",
};

export const commandDescriptions: Record<string, string> = {
  files:
    "rasp files finds files and directories by name. It is a port of fd built into rasp, with every fd flag and the same results.",
  cache:
    "rasp cache shows and clears the task cache that rasp run keeps and the per-file result cache that lets check, spell and fmt skip unchanged files.",
  hook: "rasp hook is the command a coding agent runs as a hook. It checks what the agent just changed and answers in the format that agent reads.",
  mcp: "rasp mcp runs a Model Context Protocol server over stdio, so coding agents and editors can check files, apply safe fixes and explain rules as tools.",
};

export function summarize(text: string, limit = 160): string {
  const sentences = text.trim().split(/(?<=[.!?])\s+(?=[A-Z`])/);
  let summary = sentences[0];
  if (summary.length > limit && summary.includes(": ")) {
    return `${summary.slice(0, summary.indexOf(": "))}.`;
  }
  for (const sentence of sentences.slice(1)) {
    const longer = `${summary} ${sentence}`;
    if (longer.length > limit && (summary.length >= 100 || longer.length > 200))
      break;
    summary = longer;
  }
  return summary;
}
