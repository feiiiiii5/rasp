import history from "./benchmark-history.json";
import data from "./eval.json";

type Timing = {
  median_s: number | null;
  repeat_s: number | null;
  rss_mb: number | null;
  status: string;
};

type Repo = {
  name: string;
  url: string;
  commit: string;
  category: string;
  code_lines: number;
  configs: number;
  commands: Record<string, Record<string, Timing>>;
  ci: Record<
    string,
    { tools: string[]; run_s: number; cold_s: number; cached_s: number } | null
  >;
};

export type Point = {
  repo: string;
  category: string;
  speedup: number;
  raspSeconds: number;
  toolSeconds: number;
  raspStatus: string;
};

export type Comparison = {
  id: string;
  task: string;
  tool: string;
  command: string;
  scope: string | null;
  points: Point[];
  median: number;
  faster: number;
  slower: number;
  failedTool: number;
  failedRasp: number;
  medianExtraSeconds: number;
};

const repos = data.repos as Repo[];
export const environment = data.environment;
export const summary = data.summary;
export const runs = history;

const pythonScope = "on the same Python files";

const meta: Record<
  string,
  { id: string; tool: string; command: string; scope?: string }
> = {
  "fmt:prettier": { id: "prettier", tool: "prettier", command: "rasp fmt" },
  "fmt-prettier:prettier": {
    id: "prettier",
    tool: "prettier",
    command: "rasp fmt",
    scope: "on the files prettier checks",
  },
  "lint:eslint": { id: "eslint", tool: "ESLint", command: "rasp lint" },
  "lint-eslint:eslint": {
    id: "eslint",
    tool: "ESLint",
    command: "rasp lint",
    scope: "on the files ESLint lints",
  },
  "fmt-python:black": {
    id: "black",
    tool: "Black",
    command: "rasp fmt",
    scope: pythonScope,
  },
  "lint-python:flake8": {
    id: "flake8",
    tool: "Flake8",
    command: "rasp lint",
    scope: pythonScope,
  },
  "fmt:biome": { id: "biome", tool: "Biome", command: "rasp fmt" },
  "fmt-biome:biome": {
    id: "biome",
    tool: "Biome",
    command: "rasp fmt",
    scope: "on the files Biome formats",
  },
  "fmt-python:ruff format": {
    id: "ruff-format",
    tool: "ruff format",
    command: "rasp fmt",
    scope: pythonScope,
  },
  "lint-python:ruff check": {
    id: "ruff-check",
    tool: "ruff check",
    command: "rasp lint",
    scope: pythonScope,
  },
  "lint:oxlint": { id: "oxlint", tool: "oxlint", command: "rasp lint" },
  "lint-oxlint:oxlint": {
    id: "oxlint",
    tool: "oxlint",
    command: "rasp lint",
    scope: "on the files oxlint lints",
  },
  "grep:rg": { id: "ripgrep", tool: "ripgrep", command: "rasp grep" },
  "files:fd": { id: "fd", tool: "fd", command: "rasp files" },
  "spell:typos": { id: "typos", tool: "typos", command: "rasp spell" },
  "loc:tokei": { id: "tokei", tool: "tokei", command: "rasp loc" },
};

const scoped: Record<string, string> = {
  "fmt:prettier": "fmt-prettier",
  "fmt:biome": "fmt-biome",
  "lint:eslint": "lint-eslint",
  "lint:oxlint": "lint-oxlint",
  "fmt:ruff format": "fmt-python",
  "fmt:black": "fmt-python",
  "lint:ruff check": "lint-python",
  "lint:flake8": "lint-python",
};

export function median(values: number[]) {
  if (values.length === 0) return Number.NaN;
  const sorted = values.toSorted((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

function compare() {
  const buckets = new Map<
    string,
    { points: Point[]; failedTool: number; failedRasp: number }
  >();
  for (const repo of repos)
    for (const [task, tools] of Object.entries(repo.commands)) {
      const rasp = tools.rasp;
      for (const [tool, entry] of Object.entries(tools)) {
        if (tool === "rasp") continue;
        const scope = scoped[`${task}:${tool}`];
        if (scope && scope in repo.commands) continue;
        const key = `${task}:${tool}`;
        const bucket = buckets.get(key) ?? {
          points: [],
          failedTool: 0,
          failedRasp: 0,
        };
        buckets.set(key, bucket);
        if (entry.median_s == null) bucket.failedTool += 1;
        else if (rasp?.median_s == null) bucket.failedRasp += 1;
        else
          bucket.points.push({
            repo: repo.name,
            category: repo.category,
            speedup: entry.median_s / rasp.median_s,
            raspSeconds: rasp.median_s,
            toolSeconds: entry.median_s,
            raspStatus: rasp.status,
          });
      }
    }
  return Object.entries(meta).flatMap(([key, info]) => {
    const bucket = buckets.get(key);
    if (!bucket || bucket.points.length === 0) return [];
    const [task] = key.split(":");
    const points = bucket.points.toSorted((a, b) => a.speedup - b.speedup);
    return [
      {
        id: info.id,
        task,
        tool: info.tool,
        command: info.command,
        scope: info.scope ?? null,
        points,
        median: median(points.map((point) => point.speedup)),
        faster: points.filter((point) => point.speedup >= 1).length,
        slower: points.filter((point) => point.speedup < 1).length,
        failedTool: bucket.failedTool,
        failedRasp: bucket.failedRasp,
        medianExtraSeconds: median(
          points.map((point) => point.raspSeconds - point.toolSeconds),
        ),
      },
    ];
  });
}

export const comparisons: Comparison[] = compare();

export const replacesThreshold = 2;
export const replaces = comparisons.filter(
  (row) => row.median >= replacesThreshold,
);
export const even = comparisons.filter((row) => row.median < replacesThreshold);

export function byId(id: string) {
  const row = comparisons.find((entry) => entry.id === id);
  if (!row) throw new Error(`no comparison ${id} in eval.json`);
  return row;
}

export function times(value: number) {
  if (value >= 1) return `${value.toFixed(1)}x`;
  if (value >= 0.1) return `${value.toFixed(2)}x`;
  return `${value.toPrecision(1)}x`;
}

export function seconds(value: number) {
  if (value < 1) return `${Math.round(value * 1000)} ms`;
  return `${value.toFixed(1)} s`;
}

export function megabytes(bytes: number) {
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

export function list(items: string[]) {
  if (items.length < 3) return items.join(" and ");
  return `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`;
}

const prettier = byId("prettier");
const black = byId("black");
const eslint = byId("eslint");
const flake8 = byId("flake8");
const ci = summary.ci;
const toolchain = summary.toolchain;

export const claims = [
  {
    id: "claim-fmt",
    evidence: "#prettier",
    text: `rasp fmt is a median ${times(prettier.median)} faster than prettier and ${times(black.median)} faster than Black.`,
  },
  {
    id: "claim-lint",
    evidence: "#eslint",
    text: `rasp lint is a median ${times(eslint.median)} faster than ESLint and ${times(flake8.median)} faster than Flake8.`,
  },
  {
    id: "claim-size",
    evidence: "#toolchain",
    text: `One ${megabytes(toolchain.rasp_bytes)} binary replaces ${megabytes(toolchain.replaced_bytes)} across ${toolchain.replaced_tools.length} tools.`,
  },
  {
    id: "claim-ci",
    evidence: "#ci",
    text: `The simulated CI goes from ${seconds(ci.classic.median_cold_s)} to ${seconds(ci.rasp.median_cold_s)} (median, cold).`,
  },
  {
    id: "claim-even",
    evidence: "#even",
    text: `Against ${list(even.map((row) => row.tool))}, rasp is about even or slower: between ${times(Math.min(...even.map((row) => row.median)))} and ${times(Math.max(...even.map((row) => row.median)))} at the median.`,
  },
];

export const headline = [claims[0].text, claims[1].text];

export const versions = Object.entries(environment.versions).map(
  ([name, version]) => ({ name, version }),
);

export const cpuModels = Object.entries(environment.cpu_models).map(
  ([model, count]) => ({ model, count }),
);

export const categories = [
  ...new Set(repos.map((repo) => repo.category)),
].sort();

export const table = repos
  .map((repo) => {
    const ratio = (task: string, tool: string) => {
      const rasp = repo.commands[task]?.rasp?.median_s;
      const other = repo.commands[task]?.[tool]?.median_s;
      return rasp && other ? other / rasp : null;
    };
    const pick = (task: string, tool: string) => {
      const scope = scoped[`${task}:${tool}`];
      return scope && scope in repo.commands
        ? ratio(scope, tool)
        : ratio(task, tool);
    };
    return {
      name: repo.name,
      url: repo.url,
      category: repo.category,
      codeLines: repo.code_lines,
      check: repo.commands.check?.rasp?.median_s ?? null,
      prettier: pick("fmt", "prettier"),
      eslint: pick("lint", "eslint"),
      black: ratio("fmt-python", "black"),
      flake8: ratio("lint-python", "flake8"),
      ci:
        repo.ci.classic && repo.ci.rasp
          ? [repo.ci.classic.cold_s, repo.ci.rasp.cold_s]
          : null,
    };
  })
  .sort((a, b) => a.name.localeCompare(b.name));

export const scale = (() => {
  const all = comparisons.flatMap((row) => row.points.map((p) => p.speedup));
  const low = Math.floor(Math.log10(Math.min(...all)));
  const high = Math.ceil(Math.log10(Math.max(...all)));
  return {
    low,
    high,
    position: (value: number) =>
      ((Math.log10(value) - low) / (high - low)) * 100,
    ticks: Array.from(
      { length: high - low + 1 },
      (_, index) => 10 ** (low + index),
    ),
  };
})();

export function tick(value: number) {
  return value >= 1 ? `${value}x` : `${Number(value.toPrecision(1))}x`;
}
