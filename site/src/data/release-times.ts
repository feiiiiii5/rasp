import { median, scaleOf } from "./benchmarks";
import data from "./release-times.json";

type Mode = {
  s?: number;
  over_s?: number;
};
type Modes = {
  first?: Mode;
  second?: Mode;
  changed?: Mode;
  tool_first?: Mode;
};
type Compared = {
  task: string;
  tool: string;
  rasp: Modes;
  other: Modes;
  left_out: string | null;
};
type Repo = {
  group: string;
  size: string;
  repo: string;
  commit: string;
  files: number;
  whole: Record<string, Modes & { tool?: string }>;
  compared: Compared[];
  fmt:
    | {
        rewritten: number;
        second: number;
        refused: number;
      }
    | { over_s: number }
    | null;
};

const repos = data.repos as Repo[];
export const { machine, versions, date, rasp, sizes, limit_s: limit } = data;
export const measured = repos;
export const groups = new Set(repos.map((row) => row.group)).size;

const compiledIn = new Set([
  "JavaScript and TypeScript",
  "CSS, SCSS and Less",
  "Markdown",
  "Python",
  "Go",
]);

export type Pair = {
  group: string;
  size: string;
  repo: string;
  commit: string;
  files: number;
  task: string;
  tool: string;
  tool_s: number;
  tool_second_s: number | null;
  rasp_s: number;
  rasp_second_s: number | null;
  rasp_changed_s: number | null;
  speedup: number;
};

const every = repos.flatMap((row) =>
  row.compared.map((found) => ({ row, found })),
);

export const leftOut = every
  .filter(({ found }) => found.left_out)
  .map(({ row, found }) => ({
    repo: row.repo,
    task: found.task,
    tool: found.tool,
    why: found.left_out!,
    tool_s: found.rasp.first?.over_s ? (found.other.first?.s ?? null) : null,
  }));

export const pairs: Pair[] = every
  .filter(({ found }) => !found.left_out)
  .map(({ row, found }) => ({
    group: row.group,
    size: row.size,
    repo: row.repo,
    commit: row.commit,
    files: row.files,
    task: found.task,
    tool: found.tool,
    tool_s: found.other.first!.s!,
    tool_second_s: found.other.second?.s ?? null,
    rasp_s: found.rasp.first!.s!,
    rasp_second_s: found.rasp.second?.s ?? null,
    rasp_changed_s: found.rasp.changed?.s ?? null,
    speedup: found.other.first!.s! / found.rasp.first!.s!,
  }));

const keys = [
  ...new Map(
    every.map(({ row, found }) => [
      JSON.stringify([row.group, found.task, found.tool]),
      { group: row.group, task: found.task, tool: found.tool },
    ]),
  ).values(),
];

const lost = every.filter(
  ({ found }) =>
    found.rasp.first?.over_s !== undefined &&
    found.other.first?.s !== undefined &&
    found.other.first.s < found.rasp.first.over_s,
);

const lines = keys
  .map((key) => {
    const points = pairs.filter(
      (pair) =>
        pair.group === key.group &&
        pair.task === key.task &&
        pair.tool === key.tool,
    );
    return { ...key, compiledIn: compiledIn.has(key.group), points };
  })
  .filter((line) => line.points.length > 0)
  .map((line) => ({
    ...line,
    median: median(line.points.map((point) => point.speedup)),
  }));

export const scale = scaleOf(pairs.map((pair) => pair.speedup));

export const kinds = [true, false].map((inside) => {
  const own = lines.filter((line) => line.compiledIn === inside);
  const points = own.flatMap((line) => line.points);
  const stopped = lost.filter(
    ({ row }) => compiledIn.has(row.group) === inside,
  ).length;
  return {
    compiledIn: inside,
    stopped,
    lines: own.toSorted((a, b) => b.median - a.median),
    points: points.length + stopped,
    slower: points.filter((point) => point.speedup < 1).length + stopped,
    median: median(points.map((point) => point.speedup)),
    worst: points.toSorted((a, b) => a.speedup - b.speedup)[0],
    best: points.toSorted((a, b) => b.speedup - a.speedup)[0],
  };
});

const present = (values: (number | undefined)[]) =>
  values.filter((value): value is number => value !== undefined);

type Whole = Modes & { repo: string; tool?: string };

export function summarized(name: string, rows: Whole[]) {
  const finished = rows.filter((row) => row.first?.s !== undefined);
  const cached = finished.filter((row) => row.second?.s !== undefined);
  const worst = finished.toSorted((a, b) => b.first!.s! - a.first!.s!)[0];
  const tools = finished.filter((row) => row.tool_first?.s !== undefined);
  return {
    name,
    repos: finished.length,
    stopped: rows.length - finished.length,
    first: median(rows.map((row) => row.first?.s ?? Infinity)),
    second: median(present(cached.map((row) => row.second?.s))),
    changed: median(present(cached.map((row) => row.changed?.s))),
    worst: { repo: worst.repo, s: worst.first!.s! },
    tool: rows[0].tool ?? null,
    speedup: tools.length
      ? median(tools.map((row) => row.tool_first!.s! / row.first!.s!))
      : null,
    slower: tools.filter((row) => row.tool_first!.s! < row.first!.s!).length,
  };
}

export const commands = Object.keys(repos[0].whole).map((name) =>
  summarized(
    name,
    repos.map((row) => ({ repo: row.repo, ...row.whole[name] })),
  ),
);

const formatted = repos.flatMap((row) =>
  row.fmt && "rewritten" in row.fmt ? [{ repo: row.repo, ...row.fmt }] : [],
);
export const settled = {
  repos: formatted.length,
  stopped: repos.filter((row) => row.fmt && "over_s" in row.fmt).length,
  rewritten: formatted.reduce((sum, row) => sum + row.rewritten, 0),
  second: formatted.reduce((sum, row) => sum + row.second, 0),
  unstable: formatted.filter((row) => row.second > 0),
  refused: formatted.reduce((sum, row) => sum + row.refused, 0),
};
