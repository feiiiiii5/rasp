const links = [
  { href: "/docs/", label: "Docs" },
  { href: "/docs/commands/", label: "Commands" },
  { href: "/docs/rules/", label: "Rules" },
  { href: "/docs/agents/", label: "Agents" },
  { href: "/benchmarks/", label: "Benchmarks" },
  { href: "/research/", label: "Research" },
];

export function siteLinks(path: string) {
  const active = links
    .filter((link) => path.startsWith(link.href))
    .toSorted((a, b) => b.href.length - a.href.length)[0];
  return links.map((link) => ({
    ...link,
    current:
      link !== active
        ? undefined
        : link.href === path
          ? ("page" as const)
          : ("true" as const),
  }));
}
