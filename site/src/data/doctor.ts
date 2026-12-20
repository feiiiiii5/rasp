import { resolve } from "node:path";
import { catalogue, latest } from "../../scripts/doctor-catalogue.mjs";
import { readPacks } from "../../scripts/doctor-packs.mjs";

const packsDir = resolve(
  process.cwd(),
  process.env.DOCTOR_PACKS_DIR ?? "../data/doctor/packs",
);

export const doctor = catalogue(latest(readPacks(packsDir)));

export const categoryLabels: Record<string, string> = {
  security: "Security",
  correctness: "Correctness",
  "state-effects": "State and effects",
  accessibility: "Accessibility",
  performance: "Performance",
  architecture: "Architecture",
  maintainability: "Maintainability",
  "dead-code": "Dead code",
  uncategorized: "Other",
};

export const engineLabels: Record<string, string> = {
  oxlint: "oxlint rule",
  rasp: "rasp rule",
  deadcode: "dead code",
  ruff: "ruff rule",
  swiftlint: "SwiftLint rule",
  regex: "regex rule",
  pattern: "pattern rule",
};
