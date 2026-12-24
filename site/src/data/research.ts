import {
  byId,
  ciTime,
  comparisons,
  environment,
  median,
  seconds,
  summary,
  times,
  type Comparison,
} from "./benchmarks";
import fixData from "./fixes.json";
import { kinds, measured, rasp, settled } from "./release-times";
import { repos as sweepRepos, results as sweepResults, totals } from "./sweeps";
import sweepData from "./sweep.json";

export type Range = {
  id: string;
  tool: string;
  command: string;
  n: number;
  median: number;
  p25: number;
  p75: number;
};

function quantile(values: number[], q: number) {
  const sorted = values.toSorted((a, b) => a - b);
  const position = (sorted.length - 1) * q;
  const low = Math.floor(position);
  const high = Math.ceil(position);
  return sorted[low] + (sorted[high] - sorted[low]) * (position - low);
}

const toRange = (row: Comparison): Range => {
  const speedups = row.points.map((point) => point.speedup);
  return {
    id: row.id,
    tool: row.tool,
    command: row.command,
    n: row.points.length,
    median: row.median,
    p25: quantile(speedups, 0.25),
    p75: quantile(speedups, 0.75),
  };
};

export const comparisonsShown = comparisons.length;

export const ranges: Range[] = comparisons
  .map(toRange)
  .toSorted((a, b) => b.median - a.median);

export const nodeAndPython = ["prettier", "eslint", "black", "flake8"].map(
  byId,
);
export const rustNative = ["biome", "oxlint", "ruff-format", "ruff-check"].map(
  byId,
);

export const publicCi = summary.ci;
export const ciRuns = ciTime;
export const configFiles = summary.config_files;
export const wholeRepository = summary.whole_repository;

export const ciMedianRatio = median(
  ciTime.repos.map((row) => row.baseline_first_s / row.rasp_first_s),
);

export type Fix = {
  prs: number[];
  open?: boolean;
  before: string;
  after: string;
};

export const fixes: Fix[] = fixData.fixes;
export const highlights: { label: string; text: string }[] = fixData.highlights;

type Counts = Record<string, number>;

export type StabilityRow = { kind: string; command: string; repos: string[] };

export type StabilityIssue = {
  issue: number;
  kind: string;
  problem: string;
  repos: string[];
  prs: number[];
  state: "merged" | "in review" | "open";
};

const groups = sweepData.groups;
const total = (pick: (group: (typeof groups)[number]) => number) =>
  groups.reduce((sum, group) => sum + pick(group), 0);

const added = (maps: Counts[]) => {
  const sums: Counts = {};
  for (const map of maps)
    for (const [key, count] of Object.entries(map))
      sums[key] = (sums[key] ?? 0) + count;
  return Object.entries(sums)
    .map(([name, count]) => ({ name, count }))
    .toSorted((a, b) => b.count - a.count || a.name.localeCompare(b.name));
};

const stabilityRows = (): StabilityRow[] => {
  const merged = new Map<string, StabilityRow>();
  for (const group of groups)
    for (const [kind, commands] of Object.entries(
      group.stability as Record<string, Record<string, string[]>>,
    ))
      for (const [command, repos] of Object.entries(commands)) {
        const key = JSON.stringify([kind, command]);
        const row = merged.get(key) ?? { kind, command, repos: [] };
        row.repos = [...new Set([...row.repos, ...repos])].toSorted();
        merged.set(key, row);
      }
  return [...merged.values()].toSorted(
    (a, b) =>
      a.kind.localeCompare(b.kind) || a.command.localeCompare(b.command),
  );
};

const unswept = stabilityRows()
  .filter((row) => row.kind === "no sweep result")
  .flatMap((row) => row.repos);

export const sweep = {
  groups: groups.map((group) => ({
    group: group.group,
    repos: group.repos,
    run: group.run,
  })),
  repos: total((group) => group.repos),
  clean: total((group) => group.clean_repos),
  swept: total((group) => group.repos) - new Set(unswept).size,
  stability: stabilityRows().filter((row) => row.kind !== "no sweep result"),
  unswept: [...new Set(unswept)].toSorted(),
  unformattable: {
    repos: total((group) => Object.keys(group.unformattable).length),
    files: total((group) =>
      Object.values(group.unformattable as Counts).reduce((a, b) => a + b, 0),
    ),
  },
  configs: added(groups.map((group) => group.inventory.configs)),
  hookManagers: added(groups.map((group) => group.inventory.hook_managers)),
  ciTools: added(groups.map((group) => group.inventory.ci_tools)),
  ci: {
    repos: total((group) => group.inventory.with_ci),
    steps: total((group) => group.inventory.ci_steps),
    quality: total((group) => group.inventory.ci_quality_steps),
    setup: total((group) => group.inventory.ci_setup_steps),
    install: total((group) => group.inventory.ci_install_steps),
  },
};

export const stabilityIssues: StabilityIssue[] = fixData.stability.map(
  (entry) => ({
    issue: entry.issue,
    kind: entry.kind,
    problem: entry.problem,
    repos: entry.repos,
    prs: entry.prs,
    state:
      entry.prs.length === 0
        ? "open"
        : "open" in entry && entry.open
          ? "in review"
          : "merged",
  }),
);

const fixedIssues = stabilityIssues.filter(
  (issue) => issue.state === "merged",
).length;

const ratio = (value: number) => `${value.toFixed(2)}x`;
const spread = (values: number[]) =>
  [Math.min(...values), Math.max(...values)].map(times);

const [nodeLow, nodeHigh] = spread(nodeAndPython.map((row) => row.median));
const [rustLow, rustHigh] = spread(rustNative.map((row) => row.median));

const [inside, outside] = kinds;
const count = (value: number) => value.toLocaleString("en-US");

export const headings = {
  code: `In the sweeps a second rasp fmt changed files in ${count(totals.second.repos)} of ${count(totals.second.recorded)} runs; with rasp ${rasp} it did in ${settled.unstable.length || "none"} of ${settled.repos} repositories`,
  time: `${environment.rasp} is ${nodeLow} to ${nodeHigh} faster than four Node and Python tools and ${rustLow} to ${rustHigh} as fast as four Rust tools`,
  languages: `By language and size: rasp ${rasp} was slower than the official tool in ${inside.slower + outside.slower} of ${inside.points + outside.points} comparisons`,
  ci: `The usual lint and format job took ${ratio(ciMedianRatio)} as long as rasp in real GitHub Actions runs`,
  config: "A config nothing runs drifts, so keep rasp.toml small and enforced",
  testing: "Running rasp on real repositories found bugs no synthetic test had",
  stability: `${sweep.clean} of ${sweep.repos} popular public repositories passed every stability check, and ${fixedIssues} of the ${stabilityIssues.length} issues testing found are fixed`,
};

export const findings = [
  {
    href: "#ci",
    text: `Real CI jobs: ${Math.round(ciTime.totals.baseline_first_s)} s of the usual lint and format jobs against ${Math.round(ciTime.totals.rasp_first_s)} s with rasp on ${ciTime.repos.length} public repositories, the usual job taking ${ratio(ciMedianRatio)} as long at the median.`,
  },
  {
    href: "#time",
    text: `On the same files, rasp fmt is ${times(byId("prettier").median)} faster than prettier and rasp lint ${times(byId("eslint").median)} faster than ESLint, measured with ${environment.rasp}.`,
  },
  {
    href: "#ci-simulated",
    text: `A simulated quality job, installing the tools and running format check, lint and spell check, takes a median ${seconds(summary.ci.classic.median_cold_s)} with the classic tools and ${seconds(summary.ci.rasp.median_cold_s)} with rasp, cold.`,
  },
  {
    href: "#time-languages",
    text: `On ${measured.length} more repositories, small, medium and large, rasp ${rasp} was slower than the official tool in ${inside.slower} of ${inside.points} comparisons where the formatter or linter is compiled in, and in ${outside.slower} of ${outside.points} where rasp starts the official tool.`,
  },
  {
    href: "#code",
    text: `${sweepResults.length} sweeps over ${count(sweepRepos)} public repositories count, for each repository, the files that a second rasp fmt changed, that rasp refused and that differ from the official tool, where the sweep recorded it.`,
  },
  {
    href: "#stability",
    text: `On ${sweep.repos} of the most-starred public repositories, rasp was checked for crashes, timeouts, memory, repeatable output and stable formatting: ${sweep.clean} passed every check, and ${fixedIssues} of the ${stabilityIssues.length} issues testing found are fixed.`,
  },
];
