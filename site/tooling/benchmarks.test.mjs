import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  ciTime,
  claims,
  comparisons,
  environment,
  even,
  headline,
  median,
  replaces,
  runs,
  summary,
  times,
  versions,
} from "../src/data/benchmarks.ts";

const toolNames = {
  prettier: "prettier",
  eslint: "eslint",
  black: "black",
  flake8: "flake8",
  biome: "biome",
  "ruff-format": "ruff format",
  "ruff-check": "ruff check",
  oxlint: "oxlint",
  ripgrep: "rg",
  fd: "fd",
  typos: "typos",
  tokei: "tokei",
};

describe("benchmarks data", () => {
  test("derives every comparison the run summarised, with the same numbers", () => {
    const summarised = summary.comparisons.filter((row) => row.repos > 0);
    expect(comparisons.length).toBe(summarised.length);
    for (const row of comparisons) {
      const expected = summarised.find(
        (entry) => entry.task === row.task && entry.tool === toolNames[row.id],
      );
      expect(expected).toBeDefined();
      expect(row.points.length).toBe(expected.repos);
      expect(row.median).toBeCloseTo(expected.median_speedup, 10);
      expect(row.slower).toBe(expected.rasp_slower.length);
      expect(row.failedTool).toBe(expected.failed_tool);
      expect(row.failedRasp).toBe(expected.failed_rasp);
    }
  });

  test("CI time totals and ratios follow from the per-repository rows", () => {
    for (const key of [
      "baseline_first_s",
      "rasp_first_s",
      "baseline_second_s",
      "rasp_second_s",
    ]) {
      const total = ciTime.repos.reduce((sum, row) => sum + row[key], 0);
      expect(total).toBeCloseTo(ciTime.totals[key], 6);
    }
    for (const run of ["first", "second"]) {
      const ratios = ciTime.repos.map(
        (row) => row[`baseline_${run}_s`] / row[`rasp_${run}_s`],
      );
      expect(median(ratios)).toBeCloseTo(ciTime.median_ratio[run], 2);
    }
  });

  test("puts every comparison in exactly one group", () => {
    expect(replaces.length + even.length).toBe(comparisons.length);
    expect(replaces.every((row) => row.median >= 2)).toBe(true);
  });

  test("states the claims with numbers from the run", () => {
    const prettier = comparisons.find((row) => row.id === "prettier");
    expect(claims[0].text).toContain(times(prettier.median));
    expect(claims.map((claim) => claim.evidence)).toEqual([
      "#prettier",
      "#eslint",
      "#toolchain",
      "#ci",
      "#even",
    ]);
  });

  test("keeps the README headline in the page's own words", () => {
    const readme = readFileSync(
      new URL("../../README.md", import.meta.url),
      "utf8",
    );
    for (const sentence of headline) expect(readme).toContain(sentence);
    expect(readme).toContain("https://rasp.pulkit.page/benchmarks/");
  });

  test("lists the run behind the data in the run history", () => {
    expect(runs.map((run) => run.id)).toContain(environment.run.id);
    const current = runs.find((run) => run.id === environment.run.id);
    expect(current.rasp).toBe(environment.rasp);
    expect(current.date).toBe(environment.run.date);
  });

  test("names a version for every timed tool", () => {
    const names = versions.map((row) => row.name);
    for (const tool of [
      "prettier",
      "@biomejs/biome",
      "eslint",
      "oxlint",
      "ruff",
      "black",
      "flake8",
      "rg",
      "fd",
      "typos",
      "tokei",
    ])
      expect(names).toContain(tool);
  });

  test("takes the median like Python's statistics.median", () => {
    expect(median([3, 1, 2])).toBe(2);
    expect(median([4, 1, 3, 2])).toBe(2.5);
  });
});
