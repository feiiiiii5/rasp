import { commandGroups, commandGuides } from "../data/commands";
import { reference } from "../data/site";

export type NavItem = { href: string; label: string; section?: string };
export type NavGroup = { title: string; items: NavItem[] };

export const docsNav: NavGroup[] = [
  {
    title: "Start",
    items: [
      { href: "/docs/overview/", label: "What is rasp" },
      { href: "/docs/", label: "Getting started" },
      { href: "/docs/switching/", label: "Switch to rasp" },
      { href: "/docs/configuration/", label: "Configuration" },
      { href: "/docs/maintaining-config/", label: "Keeping config healthy" },
      { href: "/docs/raspignore/", label: ".raspignore" },
      { href: "/docs/languages/", label: "Languages" },
    ],
  },
  {
    title: "Guides",
    items: [
      { href: "/docs/hooks/", label: "Git hooks" },
      { href: "/docs/pipelines/", label: "Pipelines" },
      { href: "/docs/ci/", label: "CI" },
      { href: "/docs/monorepos/", label: "Monorepos" },
      { href: "/docs/deadcode/", label: "Dead code" },
      { href: "/docs/doctor/", label: "Project health" },
      { href: "/docs/agents/", label: "Coding agents" },
      { href: "/docs/i18n/", label: "Translations" },
      { href: "/docs/audit/", label: "Web audits" },
      { href: "/docs/env/", label: "Env validation" },
      { href: "/docs/schemas/", label: "Schema validation" },
      { href: "/docs/performance/", label: "Performance" },
      { href: "/research/", label: "Research" },
      { href: "/docs/roadmap/", label: "Roadmap" },
    ],
  },
  {
    title: "Commands",
    items: [
      { href: "/docs/commands/", label: "All commands" },
      ...[...commandGroups.map((group) => group.title), undefined].flatMap(
        (section) =>
          reference.commands
            .filter((command) => commandGuides[command.name]?.group === section)
            .map((command) => ({
              href: `/docs/commands/${command.name}/`,
              label: `rasp ${command.name}`,
              section: section ?? "Other",
            })),
      ),
    ],
  },
  {
    title: "Rules",
    items: [
      { href: "/docs/rules/", label: "All rules" },
      ...reference.rules.map((rule) => ({
        href: `/docs/rules/${rule.id}/`,
        label: rule.id,
      })),
    ],
  },
];
