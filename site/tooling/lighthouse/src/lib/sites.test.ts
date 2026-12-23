import { expect, test } from "bun:test";
import { shardRoutes, validateRequestedRoutes } from "./sites.ts";

test("shards cover every route once", () => {
  const routes = ["/", "/a/", "/b/", "/c/", "/d/", "/a/"];
  const shards = [1, 2, 3].map((index) =>
    shardRoutes(routes, { index, count: 3 }),
  );
  expect(shards).toEqual([["/", "/c/"], ["/a/", "/d/"], ["/b/"]]);
  expect(shardRoutes(routes, { index: 1, count: 1 })).toHaveLength(5);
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
