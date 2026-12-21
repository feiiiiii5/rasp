import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { audit, engines, nestedInteractive } from "./audit.mjs";

const page = (body) =>
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>fixture</title><style>body{font:16px/1.5 sans-serif;margin:16px}</style></head><body><main>${body}</main></body></html>`;

const widgets = `<style>body{background:#fff;color:#111}[data-theme=dark] body{background:#111;color:#eee}[data-tab]{min-width:32px;min-height:32px}</style>
<header style="display:flex;gap:8px"><button type="button" data-search-open>Search docs</button><button type="button" data-theme-toggle>Theme</button>
<details class="nav-menu"><summary>Menu</summary><nav aria-label="Mobile"><a href="/clean/">Home</a></nav></details></header>
<dialog data-search aria-label="Search"><input aria-label="Query" data-query><div data-results></div></dialog>
<div data-install><div role="group" aria-label="Install method"><button type="button" data-tab="a" aria-pressed="true">a</button><button type="button" data-tab="b" aria-pressed="false">b</button><button type="button" data-tab="c" aria-pressed="false">c</button><select data-pick="d" aria-label="d install method"><option value="d1">d1</option><option value="d2">d2</option></select></div><code data-install-command>install a</code></div>`;

const widgetScript = (
  pickOnFocus,
  { lateBy = 0, results = true } = {},
) => `<script>
const html = document.documentElement;
${lateBy ? 'html.dataset.scripts = "loading";\nsetTimeout(() => {' : "{"}
html.dataset.theme = "light";
document.querySelector("[data-theme-toggle]")?.addEventListener("click", () => { html.dataset.theme = html.dataset.theme === "light" ? "dark" : "light"; });
const dialog = document.querySelector("dialog[data-search]");
document.querySelector("[data-search-open]")?.addEventListener("click", () => { dialog.showModal(); dialog.querySelector("input").focus(); });
${results ? `dialog?.querySelector("[data-query]")?.addEventListener("input", () => { dialog.querySelector("[data-results]").innerHTML = '<a href="/clean/">result</a>'; });` : ""}
document.addEventListener("keydown", (event) => {
  const menu = event.key === "Escape" && event.target.closest?.("details[open]:has(> nav)");
  if (menu) { menu.open = false; menu.querySelector("summary").focus(); }
});
const command = document.querySelector("[data-install-command]");
const choose = (group) => { command.textContent = "install " + group; for (const tab of document.querySelectorAll("[data-tab]")) tab.setAttribute("aria-pressed", String(tab.dataset.tab === group)); };
for (const tab of document.querySelectorAll("button[data-tab]")) tab.addEventListener("click", () => choose(tab.dataset.tab));
for (const select of document.querySelectorAll("select[data-pick]")) {
  select.addEventListener(${pickOnFocus ? '"focus"' : '"keydown"'}, () => choose(select.value));
  select.addEventListener("change", () => choose(select.value));
}
${lateBy ? `html.dataset.scripts = "ready";\n}, ${lateBy});` : "}"}
</script>`;

const fixtures = {
  clean: {
    kinds: [],
    body: `<h1 id="intro">Clean</h1>
<div style="border:1px solid #888;padding:12px"><p>A card with text</p></div>
<div style="border:1px solid #888;width:120px;height:60px"><img src="/dot.svg" width="40" height="40" alt="dot"></div>
<table><tr><th>Name</th><td>rasp audit web</td></tr></table>
<p><code>--short-flag</code></p>
<p><a href="/clean/#intro">this page</a> and <a href="/box/">another page</a></p>
<div class="table-wrap data-table" tabindex="0" role="region" aria-label="Timings" style="overflow-x:auto;background:linear-gradient(to left,#fff,transparent) right / 24px 100% no-repeat"><table style="width:900px"><tr><th style="position:sticky;left:0;background:#fff">Repo</th><th>Before</th><th>After</th></tr><tr><td>swr</td><td>63 ms</td><td>48 ms</td></tr></table></div>
<div style="position:relative;line-height:1.1;font-size:28px;width:200px"><p style="margin:0">A heading that wraps <code>onto</code> two lines</p><span style="position:absolute;left:0;top:0;opacity:0">Copy</span></div>
<div style="position:relative;overflow:hidden;height:24px"><p style="margin:0">Clipped line</p><p style="margin:0;position:absolute;top:30px">Hidden below the clip</p></div>
<details><summary>More</summary><div style="border:1px solid #888;width:200px;height:100px"></div></details>
${widgets}${widgetScript(false)}`,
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
    body: '<div class="table-wrap prose-table" tabindex="0" role="region" aria-label="Options" style="overflow-x:auto"><table><tr><th>Option</th><th>Handling</th></tr><tr><td><code style="white-space:nowrap">an-option-name-far-too-long-to-fit-a-phone-screen</code></td><td>mapped</td></tr></table></div>',
  },
  datatable: {
    kinds: ["table scrolls without cue"],
    body: '<div class="table-wrap data-table" tabindex="0" role="region" aria-label="Timings" style="overflow-x:auto"><table style="width:900px"><tr><th>Repo</th><th>Before</th><th>After</th></tr><tr><td>swr</td><td>63 ms</td><td>48 ms</td></tr></table></div>',
  },
  axe: {
    kinds: ["axe button-name"],
    body: '<button type="button"></button>',
  },
  ring: {
    kinds: ["focus not visible"],
    body: '<style>a:focus{outline:none}</style><a href="/clean/">no focus ring</a>',
  },
  hiddenfocus: {
    kinds: ["focus on hidden element"],
    body: '<a href="/clean/" style="position:absolute;left:-9999px">off screen</a><p>text</p>',
  },
  obscured: {
    kinds: ["focus obscured"],
    body: '<div style="position:fixed;top:0;left:0;right:0;height:120px;background:#ddd;color:#111;text-align:right">Bar</div><p style="margin-top:70px"><a href="/clean/">under the bar</a></p>',
  },
  wrapped: {
    kinds: [],
    body: '<p style="width:25ch;font:16px/24px monospace">Set it to a <a id="wrapped" href="/clean/">native rule name</a> here.</p><code id="dot" style="position:absolute;font:6px/6px monospace">x</code><script>const box = document.getElementById("wrapped").getBoundingClientRect(); const dot = document.getElementById("dot"); dot.style.left = `${box.left + box.width / 2 - 2 + scrollX}px`; dot.style.top = `${box.top + box.height / 2 - 3 + scrollY}px`;</script>',
  },
  theme: {
    kinds: ["keyboard theme toggle"],
    body: '<div data-theme-toggle onclick="document.body.style.background=\'#000\'">Theme</div><a href="/clean/">home</a>',
  },
  menu: {
    kinds: ["keyboard menu"],
    body: '<details><summary>Menu</summary><nav aria-label="Main"><a href="/clean/">Home</a></nav></details>',
  },
  search: {
    kinds: ["keyboard search"],
    body: '<button type="button" data-search-open onclick="this.nextElementSibling.showModal()">Search</button><dialog data-search aria-label="Search"><input aria-label="Query"></dialog>',
  },
  late: {
    kinds: [],
    body: `${widgets}${widgetScript(false, { lateBy: 1500 })}`,
  },
  noresults: {
    kinds: ["keyboard search"],
    body: `${widgets}${widgetScript(false, { results: false })}`,
  },
  install: {
    kinds: ["keyboard install"],
    body: `${widgets}${widgetScript(true)}`,
  },
  code: {
    kinds: ["code split"],
    body: '<p style="width:80px"><code style="word-break:break-all">abcdefghijklmnopqrstu</code></p>',
  },
};

const tested = engines.filter(
  ({ name }) =>
    !process.env.AUDIT_ENGINES ||
    process.env.AUDIT_ENGINES.split(",").includes(name),
);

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
  result = await audit({ dist, only: tested.map(({ name }) => name) });
}, 600_000);

afterAll(() => {
  if (dist) rmSync(dist, { recursive: true, force: true });
});

describe("audit", () => {
  test("shards split the pages without overlap and cover them all", async () => {
    const shards = await Promise.all(
      [1, 2, 3].map((index) =>
        audit({ dist, only: [], shard: { index, count: 3 } }),
      ),
    );
    const routes = shards.flatMap((shard) => shard.routes);
    expect(new Set(routes).size).toBe(routes.length);
    expect(routes.toSorted()).toEqual(result.routes.toSorted());
    expect(shards.map((shard) => shard.total)).toEqual(
      Array(3).fill(result.routes.length),
    );
  });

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

  test("a search with no results leaves the later keyboard checks working", () => {
    const kinds = result.faults
      .filter((fault) => fault.route === "/noresults/")
      .map((fault) => fault.kind);
    expect(kinds.length).toBeGreaterThan(0);
    expect(new Set(kinds)).toEqual(new Set(["keyboard search"]));
  });

  test("does not call a wrapped link obscured by what sits at its box centre", () => {
    expect(
      result.faults.filter((fault) => fault.route === "/wrapped/"),
    ).toEqual([]);
  });

  test("waits for page scripts that mark the page ready late", () => {
    expect(result.faults.filter((fault) => fault.route === "/late/")).toEqual(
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

  test("checks layout in every engine at every width and theme", () => {
    const seen = result.faults
      .filter((fault) => fault.kind === "empty box")
      .map((fault) => `${fault.engine} ${fault.width} ${fault.theme}`);
    expect(seen.toSorted()).toEqual(
      tested
        .flatMap(({ name, views }) =>
          views.map(({ width, theme }) => `${name} ${width} ${theme}`),
        )
        .toSorted(),
    );
  });

  for (const { name } of tested)
    test(`runs every keyboard check in ${name}`, () => {
      const kinds = new Set(
        result.faults
          .filter((fault) => fault.engine === name)
          .map((fault) => fault.kind),
      );
      for (const kind of [
        "focus not visible",
        "focus on hidden element",
        "focus obscured",
        "keyboard theme toggle",
        "keyboard menu",
        "keyboard search",
        "keyboard install",
      ])
        expect(kinds).toContain(kind);
    });

  test("prints one line per fault with page, width, theme, selector and text", () => {
    const line = result.faults.find(
      (fault) =>
        fault.kind === "short cell wraps" &&
        fault.engine === "chromium" &&
        fault.width === 390,
    )?.line;
    expect(line).toMatch(
      /^\/short\/ chromium 390 (dark|light) short cell wraps: main > table > tbody > tr > td "rasp audit web"$/,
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
