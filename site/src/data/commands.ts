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
  rules: {
    intro: "Lists every built-in rule with its level in the recommended and strict presets and whether it autofixes.",
    examples: "rasp rules\nrasp rules --json",
  },
  explain: {
    intro: "Explains one rule: what it flags, its levels in each preset, whether it autofixes and how to configure or suppress it.",
    examples: "rasp explain no-em-dash\nrasp explain secrets",
  },
  schema: {
    intro: "Prints the JSON Schema for rasp.toml.",
    examples: "rasp schema",
  },
  init: {
    intro: "Sets up rasp in the current project. With --agents it merges Claude Code hooks into .claude/settings.json and adds rasp to .mcp.json, keeping existing keys. It is safe to rerun.",
    examples: "rasp init --agents",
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
