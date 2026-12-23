import { availableParallelism } from "node:os";
import { parseArgs } from "node:util";
import type { FormFactor } from "./audit.ts";
import { isFormFactor } from "./audit.ts";
import type { Shard } from "./sites.ts";

export interface LighthouseOptions {
  formFactors: FormFactor[];
  production: boolean;
  sites: string[];
  routes: string[];
  concurrency: number;
  reportsDirectory: string;
  minimumScores: Record<string, number>;
  maximumMetrics: Record<string, number>;
  shard: Shard;
}

export function readOptions(): LighthouseOptions {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      "form-factor": { type: "string", default: "both" },
      prod: { type: "boolean", default: false },
      site: { type: "string", multiple: true, default: [] },
      concurrency: {
        type: "string",
        default: String(
          Math.min(5, Math.max(1, Math.floor(availableParallelism() / 2))),
        ),
      },
      output: { type: "string", default: "reports/lighthouse" },
      "min-score": { type: "string", default: "0" },
      "min-performance": { type: "string" },
      "max-lcp": { type: "string" },
      "max-tbt": { type: "string" },
      "max-cls": { type: "string" },
      shard: { type: "string", default: "1/1" },
    },
  });
  const requested =
    values["form-factor"] === "both"
      ? ["mobile", "desktop"]
      : [values["form-factor"]];
  const formFactors = requested.filter(isFormFactor);
  if (formFactors.length !== requested.length) {
    throw new Error("--form-factor must be mobile, desktop, or both");
  }
  const concurrency = Number(values.concurrency);
  if (!Number.isInteger(concurrency) || concurrency < 1) {
    throw new Error("--concurrency must be a positive integer");
  }
  const minimumScore = scoreOption("--min-score", values["min-score"]);
  const minimumScores = {
    performance: scoreOption(
      "--min-performance",
      values["min-performance"] ?? values["min-score"],
    ),
    accessibility: minimumScore,
    "best-practices": minimumScore,
    seo: minimumScore,
  };
  const maximumMetrics = Object.fromEntries(
    (
      [
        ["largest-contentful-paint", "max-lcp"],
        ["total-blocking-time", "max-tbt"],
        ["cumulative-layout-shift", "max-cls"],
      ] as const
    ).flatMap(([metric, name]) => {
      const value = values[name];
      if (value === undefined) return [];
      const maximum = Number(value);
      if (!(maximum > 0))
        throw new Error(`--${name} must be a positive number`);
      return [[metric, maximum]];
    }),
  );
  const [index = 0, count = 0] = values.shard.split("/").map(Number);
  if (!(
    Number.isInteger(index) &&
    Number.isInteger(count) &&
    index >= 1 &&
    index <= count
  ))
    throw new Error(`--shard takes k/n with 1 <= k <= n, not ${values.shard}`);
  return {
    minimumScores,
    maximumMetrics,
    shard: { index, count },
    formFactors,
    production: values.prod,
    sites: values.site,
    routes: positionals,
    concurrency,
    reportsDirectory: values.output,
  };
}

function scoreOption(name: string, value: string): number {
  const score = Number(value);
  if (!Number.isInteger(score) || score < 0 || score > 100) {
    throw new Error(`${name} must be an integer between 0 and 100`);
  }
  return score;
}
