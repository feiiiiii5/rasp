import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { findings, headings } from "../src/data/research.ts";
import {
  commands,
  kinds,
  leftOut,
  measured,
  pairs,
  scale,
  settled,
  summarized,
} from "../src/data/release-times.ts";
import { repos, results, totals, unread } from "../src/data/sweeps.ts";

const at = (path) => new URL(path, import.meta.url);
const read = (path) => readFileSync(at(path), "utf8");
const page = read("../src/pages/research.astro");
const compared = measured.flatMap((row) => row.compared);

describe("times of the release", () => {
  test("shows every comparison or says why there is none", () => {
    expect(pairs.length + leftOut.length).toBe(compared.length);
    expect(kinds[0].points + kinds[1].points).toBe(
      pairs.length + kinds[0].stopped + kinds[1].stopped,
    );
    for (const row of leftOut) {
      expect(row.why).toMatch(/\w/);
      if (/^rasp was stopped/.test(row.why))
        expect(row.tool_s).toBeGreaterThan(0);
    }
  });

  test("names the slowest and the fastest case, not only the median", () => {
    for (const kind of kinds) {
      const own = kind.lines.flatMap((line) => line.points);
      expect(kind.worst.speedup).toBe(
        Math.min(...own.map((point) => point.speedup)),
      );
      expect(kind.best.speedup).toBe(
        Math.max(...own.map((point) => point.speedup)),
      );
      expect(kind.slower).toBe(
        own.filter((point) => point.speedup < 1).length + kind.stopped,
      );
    }
  });

  test("counts a comparison that rasp did not finish in time as slower", () => {
    const unfinished = leftOut.filter((row) =>
      /^rasp was stopped/.test(row.why),
    );
    expect(unfinished.length).toBeGreaterThan(0);
    expect(kinds[0].stopped + kinds[1].stopped).toBe(unfinished.length);
  });

  test("keeps every dot inside the chart", () => {
    for (const pair of pairs) {
      const position = scale.position(pair.speedup);
      expect(position).toBeGreaterThanOrEqual(0);
      expect(position).toBeLessThanOrEqual(100);
    }
  });

  test("counts a stopped run as slower than every finished one", () => {
    const row = summarized("lint", [
      { repo: "a", first: { s: 1 } },
      { repo: "b", first: { s: 2 }, second: { s: 1 } },
      { repo: "c", first: { over_s: 60 } },
    ]);
    expect([row.first, row.second, row.stopped]).toEqual([2, 1, 1]);
    expect(row.worst).toEqual({ repo: "b", s: 2 });
  });

  test("has a median for each command", () => {
    for (const row of commands) {
      expect(row.first).toBeGreaterThan(0);
      expect(row.worst.s).toBeGreaterThanOrEqual(row.first);
    }
  });
});

describe("language sweeps", () => {
  const parts = readdirSync(at("../public/research/"));

  test("publishes the rows of every sweep in its own part", () => {
    expect(parts.toSorted()).toEqual(
      results.map((row) => `${row.id}.json`).toSorted(),
    );
    const loaded = parts.map((name) =>
      JSON.parse(read(`../public/research/${name}`)),
    );
    expect(loaded.reduce((sum, part) => sum + part.rows.length, 0)).toBe(
      totals.runs,
    );
    const names = new Set(
      loaded.flatMap((part) => part.rows.map((row) => row[0].toLowerCase())),
    );
    expect(names.size).toBe(repos);
    for (const name of unread) expect(names).not.toContain(name.toLowerCase());
    expect(page).toContain("sweeps.unread");
    expect(totals.runs).toBeGreaterThanOrEqual(repos);
  });

  test("gives the script the columns it asks for", () => {
    const script = read("../src/scripts/repositories.ts");
    const wanted = [
      ...script.match(/const wanted = \[([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g),
    ].map((match) => match[1]);
    const component = read("../src/components/RepositorySearch.astro");
    const headers = component.match(/const headings = \[([\s\S]*?)\n\];/)[1];
    expect(headers.match(/\["/g).length).toBe(wanted.length);
    for (const name of parts) {
      const { columns, rows: own } = JSON.parse(
        read(`../public/research/${name}`),
      );
      for (const column of [...wanted, "commit"])
        expect(columns).toContain(column);
      for (const row of own) expect(row.length).toBe(columns.length);
    }
  });

  test("keeps every part small", () => {
    for (const name of parts)
      expect(statSync(at(`../public/research/${name}`)).size).toBeLessThan(
        200_000,
      );
  });

  test("counts a crash that a sweep names only as a cause", () => {
    const crashed = results.filter((row) => row.crash).map((row) => row.id);
    expect(crashed).toEqual(expect.arrayContaining(["cfamily", "python"]));
  });

  test("states both in the headings and findings", () => {
    expect(headings.code).toContain(
      totals.second.repos.toLocaleString("en-US"),
    );
    const links = findings.map((finding) => finding.href);
    expect(links).toContain("#code");
    expect(links).toContain("#time-languages");
    for (const id of ["code", "code-release", "repositories", "time-commands"])
      expect(page).toContain(`id="${id}"`);
  });
});
