import { compareVersions } from "./doctor-packs.mjs";

const selfDocs = "https://rasp.pulkit.page/docs/doctor/rules/";
const oxlintPlugins = { "react-hooks": "react", "react-perf": "react_perf" };

export function oxlintDocs(id) {
  const [plugin, rule] = id.split("/", 2);
  if (!rule) return undefined;
  const folder = (oxlintPlugins[plugin] ?? plugin).replaceAll("-", "_");
  return `https://oxc.rs/docs/guide/usage/linter/rules/${folder}/${rule}.html`;
}

export function ruleSlug(id) {
  return id
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

export function latest(packs) {
  const newest = new Map();
  for (const pack of packs) {
    const current = newest.get(pack.name);
    if (!current || compareVersions(pack.version, current.version) > 0) {
      newest.set(pack.name, pack);
    }
  }
  return [...newest.values()]
    .sort((a, b) => a.name.localeCompare(b.name))
    .map((pack) => JSON.parse(pack.body));
}

function setting(value) {
  if (typeof value === "string") return { level: value };
  if (Array.isArray(value)) return { level: value[0], options: value[1] };
  const { level, ...options } = value;
  return {
    level,
    options: Object.keys(options).length ? options : undefined,
  };
}

const swiftSeverity = { warning: "warn", error: "error" };

function* overridden(overrides, engine) {
  for (const override of overrides ?? []) {
    for (const [id, value] of Object.entries(override.rules ?? {})) {
      yield { id, engine, scope: override.files, ...setting(value) };
    }
  }
}

function* entries(pack) {
  for (const [id, value] of Object.entries(pack.oxlint?.rules ?? {})) {
    yield { id, engine: "oxlint", ...setting(value) };
  }
  yield* overridden(pack.oxlint?.overrides, "oxlint");
  for (const [id, value] of Object.entries(pack.native ?? {})) {
    yield { id, engine: "rasp", ...setting(value) };
  }
  yield* overridden(pack.overrides, "rasp");
  for (const [kind, level] of Object.entries(pack.deadcode ?? {})) {
    yield { id: `deadcode/${kind}`, engine: "deadcode", level };
  }
  const levels = pack.ruff?.levels ?? {};
  for (const code of new Set([
    ...(pack.ruff?.select ?? []),
    ...Object.keys(levels),
  ])) {
    yield { id: `ruff/${code}`, engine: "ruff", level: levels[code] };
  }
  const swift = pack.swiftlint ?? {};
  for (const id of new Set([
    ...(swift.opt_in_rules ?? []),
    ...Object.keys(swift.rules ?? {}),
  ])) {
    yield {
      id: `swiftlint/${id}`,
      engine: "swiftlint",
      options: swift.rules?.[id],
    };
  }
  for (const [id, rule] of Object.entries(swift.custom_rules ?? {})) {
    yield {
      id: `swiftlint/${id}`,
      engine: "swiftlint",
      level: swiftSeverity[rule.severity],
      message: rule.message,
    };
  }
  for (const rule of pack.custom ?? []) {
    yield {
      id: rule.id,
      engine: "regex",
      level: rule.level,
      message: rule.message,
      files: rule.files,
    };
  }
  for (const rule of pack.patterns ?? []) {
    yield {
      id: rule.id,
      engine: "pattern",
      level: rule.level,
      message: rule.message,
      hint: rule.hint,
      category: rule.category,
      files: rule.files,
    };
  }
}

export function catalogue(packs) {
  const rules = new Map();
  for (const pack of packs) {
    for (const entry of entries(pack)) {
      const meta = pack.meta?.[entry.id] ?? {};
      const rule = rules.get(entry.id) ?? {
        id: entry.id,
        slug: ruleSlug(entry.id),
        engine: entry.engine,
        settings: [],
      };
      rule.category ??= meta.category ?? entry.category;
      rule.hint ??= meta.hint ?? entry.hint;
      rule.message ??= entry.message;
      rule.files ??= entry.files;
      if (meta.docs && !meta.docs.startsWith(selfDocs)) rule.docs ??= meta.docs;
      if (entry.engine === "oxlint") rule.docs ??= oxlintDocs(entry.id);
      rule.settings.push({
        pack: pack.name,
        version: pack.version,
        level: entry.level ?? "on",
        options: entry.options,
        files: entry.scope,
      });
      rules.set(entry.id, rule);
    }
  }
  const sorted = [...rules.values()].sort((a, b) => a.id.localeCompare(b.id));
  const slugs = new Map();
  for (const rule of sorted) {
    const clash = slugs.get(rule.slug);
    if (clash) {
      throw new Error(
        `rules ${clash} and ${rule.id} would share the page ${rule.slug}`,
      );
    }
    slugs.set(rule.slug, rule.id);
  }
  return {
    packs: packs.map((pack) => ({
      name: pack.name,
      version: pack.version,
      description: pack.description,
    })),
    rules: sorted,
  };
}

export function byCategory(rules) {
  const groups = new Map();
  for (const rule of rules) {
    const key = rule.category ?? "uncategorized";
    groups.set(key, [...(groups.get(key) ?? []), rule]);
  }
  return [...groups.entries()]
    .sort(([a], [b]) =>
      a === "uncategorized"
        ? 1
        : b === "uncategorized"
          ? -1
          : a.localeCompare(b),
    )
    .map(([category, list]) => ({ category, rules: list }));
}
