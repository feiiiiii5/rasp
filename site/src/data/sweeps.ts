import data from "./public-sweeps.json";

type Tally = { recorded: number; repos: number; files: number } | null;
type Sweep = {
  sweep: string;
  title: string;
  source: string;
  repos: number;
  unread: string[];
  files: number;
  clean: number;
  second: Tally;
  refused: Tally;
  differ: Tally;
  limit: number;
  crash: number;
};

const sweeps = data.sweeps as Sweep[];
const total = (pick: (sweep: Sweep) => number) =>
  sweeps.reduce((sum, sweep) => sum + pick(sweep), 0);

export const { repos } = data;
export const unread = sweeps.flatMap((sweep) => sweep.unread);

export const results = sweeps.map((sweep) => ({
  ...sweep,
  id: sweep.sweep,
  source: `https://github.com/pulkitxm/rasp/tree/${sweep.source}/eval/sweeps/${sweep.sweep}`,
}));

export const totals = {
  runs: total((sweep) => sweep.repos),
  files: total((sweep) => sweep.files),
  second: {
    recorded: total((sweep) => sweep.second?.recorded ?? 0),
    repos: total((sweep) => sweep.second?.repos ?? 0),
    files: total((sweep) => sweep.second?.files ?? 0),
  },
};
