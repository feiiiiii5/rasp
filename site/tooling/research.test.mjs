import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { byId, ciTime, summary, times } from "../src/data/benchmarks.ts";
import {
  ciMedianRatio,
  comparisonsShown,
  findings,
  fixes,
  headings,
  ranges,
  stabilityIssues,
  sweep,
} from "../src/data/research.ts";
import fixData from "../src/data/fixes.json";
import sweepData from "../src/data/sweep.json";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const page = read("../src/pages/research.astro");
const module = read("../src/data/research.ts");
const pinned = new Set(
  [...read("../../eval/repos.toml").matchAll(/^name = "([^"]+)"$/gm)].map(
    (match) => match[1],
  ),
);

describe("research page", () => {
  test("reads only the public data files", () => {
    const data = readdirSync(new URL("../src/data/", import.meta.url));
    expect(data).not.toContain("research.json");
    for (const source of [page, module])
      for (const imported of source.matchAll(/from "([^"]+)"/g))
        expect(imported[1]).not.toMatch(/research\.json|corpus/);
    expect(`${page}${module}`.toLowerCase()).not.toContain("corpus");
  });

  test("shows every public comparison with its median and quartiles", () => {
    expect(ranges.length).toBe(comparisonsShown);
    for (const row of ranges) {
      expect(row.median).toBe(byId(row.id).median);
      expect(row.p25).toBeLessThanOrEqual(row.median);
      expect(row.median).toBeLessThanOrEqual(row.p75);
    }
  });

  test("states the headings and findings with numbers from the data", () => {
    expect(headings.time).toContain(times(byId("prettier").median));
    expect(headings.time).toContain(times(byId("ruff-format").median));
    expect(headings.ci).toContain(`${ciMedianRatio.toFixed(2)}x`);
    expect(findings[0].text).toContain(
      `${Math.round(ciTime.totals.baseline_first_s)} s`,
    );
    expect(findings[1].text).toContain(times(byId("eslint").median));
    expect(findings[2].text).toContain(
      `${summary.ci.classic.median_cold_s.toFixed(1)} s`,
    );
    for (const finding of findings)
      expect(page).toContain(`id="${finding.href.slice(1)}"`);
  });

  test("types no figure into the page's own text", () => {
    const markup = page.split("---").slice(2).join("---");
    let text = markup;
    for (let previous = ""; previous !== text;) {
      previous = text;
      text = text.replace(/\{[^{}]*\}/g, " ");
    }
    text = text.replace(/<[^>]*>/g, " ").replace(/\b1x\b/g, " ");
    expect(text.match(/(?<![A-Za-z])\d[\d,.]*/g)).toBeNull();
    const strings = module.match(/"[^"\n]*"|`[^`]*`/g) ?? [];
    const prose = strings
      .map((value) => value.replace(/\$\{[^}]*\}/g, " "))
      .filter((value) => value.includes(" "));
    for (const value of prose) expect(value).not.toMatch(/(?<![A-Za-z#])\d/);
  });

  test("links every fix to its public pull request", () => {
    for (const fix of fixes) {
      expect(fix.prs.length).toBeGreaterThan(0);
      expect(fix.before.length).toBeGreaterThan(0);
      expect(fix.after.length).toBeGreaterThan(0);
    }
    expect(page).toContain("`${repo}/pull/${number}`");
  });

  test("sweeps only pinned public repositories", () => {
    for (const group of sweepData.groups) {
      for (const commands of Object.values(group.stability))
        for (const repos of Object.values(commands))
          for (const name of repos) expect(pinned).toContain(name);
      for (const name of Object.keys(group.unformattable))
        expect(pinned).toContain(name);
      expect(group.run.url).toBe(
        `https://github.com/pulkitxm/rasp/actions/runs/${group.run.id}`,
      );
    }
  });

  test("merges every group's failed checks without losing a repository", () => {
    expect(sweep.repos).toBe(
      sweepData.groups.reduce((sum, group) => sum + group.repos, 0),
    );
    for (const group of sweepData.groups)
      for (const [kind, commands] of Object.entries(group.stability))
        for (const [command, repos] of Object.entries(commands)) {
          const listed =
            kind === "no sweep result"
              ? sweep.unswept
              : sweep.stability.find(
                  (row) => row.kind === kind && row.command === command,
                )?.repos;
          for (const name of repos) expect(listed).toContain(name);
        }
    expect(headings.stability).toContain(`${sweep.clean} of ${sweep.repos}`);
    expect(page).toContain('id="stability"');
  });

  test("gives every stability issue a problem, a public repository and a state from fixes.json", () => {
    expect(stabilityIssues.length).toBe(fixData.stability.length);
    for (const entry of stabilityIssues) {
      expect(entry.problem.length).toBeGreaterThan(0);
      for (const name of entry.repos)
        expect(name).toMatch(/^[\w.-]+\/[\w.-]+$/);
      const source = fixData.stability.find((row) => row.issue === entry.issue);
      if (entry.state === "merged") expect(source.open).toBeUndefined();
      expect(entry.state === "open").toBe(entry.prs.length === 0);
    }
    expect(page).toContain("`${repo}/issues/${number}`");
  });
});
