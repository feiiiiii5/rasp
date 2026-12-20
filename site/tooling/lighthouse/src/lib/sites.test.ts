import { expect, test } from "bun:test";
import {
  ruleSample,
  templateRoutes,
  validateRequestedRoutes,
} from "./sites.ts";

const rules = [
  { slug: "a", engine: "oxlint", settings: [{ pack: "rasp/strict" }] },
  { slug: "b", engine: "oxlint", settings: [{ pack: "rasp/strict" }] },
  { slug: "c", engine: "ruff", settings: [{ pack: "rasp/strict" }] },
  { slug: "d", engine: "oxlint", settings: [{ pack: "rasp/react" }] },
  { slug: "e", engine: "swiftlint", settings: [{ pack: "rasp/swift" }] },
  { slug: "f", engine: "swiftlint", settings: [{ pack: "rasp/swift" }] },
];

test("the rule sample takes the first rule, one per pack and one per engine", () => {
  expect(ruleSample(rules)).toEqual([
    "/docs/doctor/rules/a/",
    "/docs/doctor/rules/d/",
    "/docs/doctor/rules/e/",
    "/docs/doctor/rules/c/",
  ]);
});

test("template routes keep every other page and the rules index", () => {
  const routes = [
    "/",
    "/docs/rules/no-em-dash/",
    "/docs/doctor/",
    "/docs/doctor/rules/",
    ...rules.map((rule) => `/docs/doctor/rules/${rule.slug}/`),
  ];
  expect(templateRoutes(routes, rules)).toEqual([
    "/",
    "/docs/rules/no-em-dash/",
    "/docs/doctor/",
    "/docs/doctor/rules/",
    "/docs/doctor/rules/a/",
    "/docs/doctor/rules/c/",
    "/docs/doctor/rules/d/",
    "/docs/doctor/rules/e/",
  ]);
});

test("mixed valid and missing routes fail with every missing route", () => {
  expect(() =>
    validateRequestedRoutes(
      ["/existing/", "/missing/", "/another-missing/", "/missing/"],
      ["/", "/existing/"],
    ),
  ).toThrow("Requested routes were not found: /missing/, /another-missing/");
});

test("requested routes can belong to different selected sites", () => {
  const selectedSites = [
    { routes: ["/", "/exp/example/"] },
    { routes: ["/", "/example-post/"] },
  ];
  expect(() =>
    validateRequestedRoutes(
      ["/exp/example/", "/example-post/"],
      selectedSites.flatMap((site) => site.routes),
    ),
  ).not.toThrow();
});

test("all-route audits need no explicit route validation", () => {
  expect(() => validateRequestedRoutes([], ["/", "/example/"])).not.toThrow();
});
