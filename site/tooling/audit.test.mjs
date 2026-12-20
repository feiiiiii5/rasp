import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { audit, nestedInteractive, views } from "./audit.mjs";

const page = (body) =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>fixture</title><style>body{font:16px/1.5 sans-serif;margin:16px}</style></head><body><main>${body}</main></body></html>`;

const fixtures = {
  clean: {
    kinds: [],
    body: `<h1 id="intro">Clean</h1>
<div style="border:1px solid #888;padding:12px"><p>A card with text</p></div>
<div style="border:1px solid #888;width:120px;height:60px"><img src="/dot.svg" width="40" height="40" alt="dot"></div>
<table><tr><th>Name</th><td>rasp audit web</td></tr></table>
<p><code>--short-flag</code></p>
<p><a href="/clean/#intro">this page</a> and <a href="/box/">another page</a></p>
<div class="table-wrap data-table" style="overflow-x:auto;background:linear-gradient(to left,#fff,transparent) right / 24px 100% no-repeat"><table style="width:900px"><tr><th style="position:sticky;left:0;background:#fff">Repo</th><th>Before</th><th>After</th></tr><tr><td>swr</td><td>63 ms</td><td>48 ms</td></tr></table></div>
<div style="position:relative;line-height:1.1;font-size:28px;width:200px"><p style="margin:0">A heading that wraps <code>onto</code> two lines</p><span style="position:absolute;left:0;top:0;opacity:0">Copy</span></div>
<div style="position:relative;overflow:hidden;height:24px"><p style="margin:0">Clipped line</p><p style="margin:0;position:absolute;top:30px">Hidden below the clip</p></div>
<details><summary>More</summary><div style="border:1px solid #888;width:200px;height:100px"></div></details>`,
  },
  box: {
    kinds: ["empty box"],
    body: '<div style="border:1px solid #888;width:200px;height:100px"></div>',
  },
  scroll: {
    kinds: ["sideways scroll"],
    body: '<p style="width:2000px">wide</p>',
  },
  nested: {
    kinds: ["nested link"],
    body: '<a href="/clean/">outer <a href="/clean/">inner</a></a>',
  },
  link: {
    kinds: ["broken link"],
    body: '<a href="/missing/">gone</a>',
  },
  anchor: {
    kinds: ["broken anchor"],
    body: '<a href="#nowhere">here</a> and <a href="/clean/#nowhere">there</a>',
  },
  image: {
    kinds: ["broken image", "console error"],
    body: '<img src="/missing.png" width="40" height="40" alt="missing">',
  },
  console: {
    kinds: ["console error"],
    body: '<p>text</p><script>console.error("boom")</script>',
  },
  blank: {
    kinds: ["blank cell"],
    body: "<table><tr><th>Name</th><td></td></tr></table>",
  },
  short: {
    kinds: ["short cell wraps"],
    body: '<table style="width:60px"><tr><td>rasp audit web</td></tr></table>',
  },
  overlap: {
    kinds: ["text overlaps text"],
    body: '<figure style="position:relative;margin:0"><pre style="margin:0;padding:8px">svc/main.go:4:13: error</pre><span style="position:absolute;top:6px;left:40px;font:11px sans-serif">Output</span></figure>',
  },
  widetable: {
    kinds: ["table cut off"],
    body: '<div class="table-wrap prose-table" style="overflow-x:auto"><table><tr><th>Option</th><th>Handling</th></tr><tr><td><code style="white-space:nowrap">an-option-name-far-too-long-to-fit-a-phone-screen</code></td><td>mapped</td></tr></table></div>',
  },
  datatable: {
    kinds: ["table scrolls without cue"],
    body: '<div class="table-wrap data-table" style="overflow-x:auto"><table style="width:900px"><tr><th>Repo</th><th>Before</th><th>After</th></tr><tr><td>swr</td><td>63 ms</td><td>48 ms</td></tr></table></div>',
  },
  code: {
    kinds: ["code split"],
    body: '<p style="width:80px"><code style="word-break:break-all">abcdefghijklmnopqrstu</code></p>',
  },
};

let dist;
let result;

beforeAll(async () => {
  dist = mkdtempSync(join(tmpdir(), "rasp-audit-"));
  writeFileSync(
    join(dist, "dot.svg"),
    '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><circle cx="20" cy="20" r="20"/></svg>',
  );
  for (const [name, { body }] of Object.entries(fixtures)) {
    mkdirSync(join(dist, name));
    writeFileSync(join(dist, name, "index.html"), page(body));
  }
  result = await audit({ dist });
}, 120_000);

afterAll(() => {
  if (dist) rmSync(dist, { recursive: true, force: true });
});

describe("audit", () => {
  test("visits every page", () => {
    expect(result.routes.toSorted()).toEqual(
      Object.keys(fixtures)
        .map((name) => `/${name}/`)
        .toSorted(),
    );
  });

  test("passes the clean page", () => {
    expect(result.faults.filter((fault) => fault.route === "/clean/")).toEqual(
      [],
    );
  });

  for (const [name, { kinds }] of Object.entries(fixtures)) {
    if (kinds.length === 0) continue;
    test(`fails the ${kinds[0]} page`, () => {
      const found = result.faults.filter(
        (fault) => fault.route === `/${name}/`,
      );
      expect(found.map((fault) => fault.kind)).toContain(kinds[0]);
      expect(found.every((fault) => kinds.includes(fault.kind))).toBe(true);
    });
  }

  test("flags a table only at the width where it overflows", () => {
    const widths = result.faults
      .filter((fault) => fault.kind.startsWith("table"))
      .map((fault) => fault.width);
    expect(widths.length).toBeGreaterThan(0);
    expect(widths.every((width) => width === 390)).toBe(true);
  });

  test("checks layout at every width and theme", () => {
    const seen = result.faults
      .filter((fault) => fault.kind === "empty box")
      .map((fault) => `${fault.width} ${fault.theme}`);
    expect(seen.toSorted()).toEqual(
      views.map(({ width, theme }) => `${width} ${theme}`).toSorted(),
    );
  });

  test("prints one line per fault with page, width, theme, selector and text", () => {
    const line = result.faults.find(
      (fault) => fault.kind === "short cell wraps" && fault.width === 390,
    )?.line;
    expect(line).toMatch(
      /^\/short\/ 390 (dark|light) short cell wraps: main > table > tbody > tr > td "rasp audit web"$/,
    );
  });
});

describe("nestedInteractive", () => {
  test("finds a link inside a link and a link inside a button", () => {
    expect(
      nestedInteractive(
        '<a href="/a">x <a href="/b">y</a></a><button>z <a href="/c">w</a></button>',
      ).map((found) => found.selector),
    ).toEqual(['a[href="/a"] a', "button a"]);
  });

  test("ignores sibling links and markup inside scripts and comments", () => {
    expect(
      nestedInteractive(
        '<a href="/a">x</a><a href="/b">y</a><script>"<a><a>"</script><!-- <a><a> -->',
      ),
    ).toEqual([]);
  });
});
