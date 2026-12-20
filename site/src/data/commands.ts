import type { Link, Section } from "./markup";

export type CommandGroup =
  | "Check and fix"
  | "Search and count"
  | "Validate"
  | "Hooks and monorepos"
  | "Pipelines"
  | "Performance"
  | "Translations and audits"
  | "Agents"
  | "Setup";

export type CommandGuide = {
  group: CommandGroup;
  lead: string;
  sections: Section[];
  related: Link[];
};

export const commandGroups: { title: CommandGroup; text: string }[] = [
  {
    title: "Check and fix",
    text: "Run the native rules, format, lint, spell check and find dead code in every language.",
  },
  {
    title: "Search and count",
    text: "Search contents, find files and count code with ripgrep, fd and tokei behavior, honoring .gitignore and .raspignore.",
  },
  {
    title: "Validate",
    text: "Check env files and JSON, YAML and TOML data against typed schemas.",
  },
  {
    title: "Hooks and monorepos",
    text: "Run git hooks from rasp.toml and work with monorepo packages.",
  },
  {
    title: "Pipelines",
    text: "Run cached, parallel tasks and pipelines locally and in CI.",
  },
  {
    title: "Performance",
    text: "Inspect and clear the task cache and the per-file result cache.",
  },
  {
    title: "Translations and audits",
    text: "Keep locale files complete and hold built sites to performance budgets.",
  },
  { title: "Agents", text: "Give coding agents rasp as hooks and MCP tools." },
  { title: "Setup", text: "Set rasp up in a project and look up its rules." },
];

const modules = import.meta.glob<{ default: CommandGuide }>("./guides/*.ts", {
  eager: true,
});

export const commandGuides: Record<string, CommandGuide> = Object.fromEntries(
  Object.entries(modules).map(([path, module]) => [
    path.replace(/^.*\/(.+)\.ts$/, "$1"),
    module.default,
  ]),
);
