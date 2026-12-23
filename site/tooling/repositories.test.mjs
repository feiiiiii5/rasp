import { afterAll, beforeAll, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { Launcher } from "chrome-launcher";
import { chromium } from "playwright-core";

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const component = readFileSync(
  at("../src/components/RepositorySearch.astro"),
  "utf8",
);
const headings = [
  ...component
    .match(/const headings = \[([\s\S]*?)\n\];/)[1]
    .matchAll(/\["([^"]+)", "(text|number)"\]/g),
].map((match) => match.slice(1));
const columns =
  "repo commit files,fmt --check,lint,spell,second,refused,differ,stopped,clean"
    .split(",")
    .flatMap((name, index) => (index === 0 ? name.split(" ") : name));
const row = (name, files, cells) => [name, "c0ffee", files, ...cells];
const parts = {
  python: [
    row("a/clean", 9, [0.1, 0.2, 0.3, 0, null, 0, "", 1]),
    row("b/stopped", 1200, [0.1, null, 0.3, 4, 5, 6, "lint", 0]),
    ...Array.from({ length: 58 }, (_, index) =>
      row(`c/${index + 10}`, index + 10, [1, 1, 1, 0, 0, 0, "", 1]),
    ),
  ],
};
const styles = ["global", "prose"]
  .map((name) => readFileSync(at(`../src/styles/${name}.css`), "utf8"))
  .join("\n");
const page = `<!doctype html><title>fixture</title><style>${styles}</style><div class="prose"><div data-repositories>
<form><select><option value="python">Python</option><option value="gone">Gone</option></select><input><button>Show</button></form>
<p role="status"></p><div class="found" hidden><div class="table-wrap data-table wide tall"><table><thead><tr>${headings
  .map(
    ([label, kind], index) =>
      `<th class="${kind === "number" ? "num" : ""}"><button type="button" data-column="${index}" data-kind="${kind}">${label}</button></th>`,
  )
  .join("")}</tr></thead><tbody></tbody></table></div></div>
<button class="button more" type="button" hidden>Show more</button></div></div><script src="/script.js"></script>`;

let server;
let browser;
let tab;
const asked = [];

beforeAll(async () => {
  const built = await Bun.build({
    entrypoints: [at("../src/scripts/repositories.ts")],
  });
  const script = await built.outputs[0].text();
  server = Bun.serve({
    port: 0,
    fetch(request) {
      const { pathname } = new URL(request.url);
      if (pathname === "/")
        return new Response(page, { headers: { "content-type": "text/html" } });
      if (pathname === "/script.js") return new Response(script);
      const name = pathname.match(/^\/research\/(.+)\.json$/)?.[1];
      if (!name) return new Response("", { status: 404 });
      asked.push(name);
      return parts[name]
        ? Response.json({ columns, rows: parts[name] })
        : new Response("", { status: 404 });
    },
  });
  browser = await chromium.launch({
    executablePath: Launcher.getInstallations()[0],
  });
  tab = await browser.newPage();
  await tab.goto(server.url.href);
});

afterAll(async () => {
  await browser?.close();
  await server?.stop(true);
});

const status = (text) =>
  tab.waitForFunction(
    (wanted) =>
      document.querySelector("[role=status]").textContent.includes(wanted),
    text,
  );
const cells = (name) =>
  tab.evaluate(
    (wanted) =>
      [...document.querySelectorAll("tbody tr")]
        .map((line) => [...line.cells].map((cell) => cell.textContent))
        .find((line) => line[0] === wanted),
    name,
  );
const names = () =>
  tab.evaluate(() =>
    [...document.querySelectorAll("tbody a")].map((link) => link.textContent),
  );

test("loads rows only when somebody asks, and only once", async () => {
  await tab.waitForLoadState("networkidle");
  expect(asked).toEqual([]);
  expect(await tab.isHidden(".more")).toBe(true);
  await tab.click("form button");
  await status("50 of 60");
  await tab.fill("input", "B/ST");
  await status("1 of 1");
  await tab.fill("input", "");
  await status("50 of 60");
  await tab.fill("input", "https://github.com/A/Clean/");
  await status("1 of 1");
  expect(await names()).toEqual(["a/clean"]);
  expect(asked).toEqual(["python"]);
});

test("says stopped, not recorded and none, and never shows them as zero", async () => {
  await tab.fill("input", "");
  await status("50 of 60");
  expect(await cells("b/stopped")).toEqual(
    ["b/stopped", "1,200", "0.1", "stopped", "0.3", "4", "5", "6"].concat(
      "lint",
      "no",
    ),
  );
  expect((await cells("a/clean")).slice(5)).toEqual([
    "0",
    "not recorded",
    "0",
    "none",
    "yes",
  ]);
});

test("sorts numbers as numbers, the largest first, and says so", async () => {
  await tab.click('[data-column="1"]');
  await status("50 of 60");
  expect((await names()).slice(0, 2)).toEqual(["b/stopped", "c/67"]);
  expect(await tab.getAttribute("th:nth-child(2)", "aria-sort")).toBe(
    "descending",
  );
  await tab.click('[data-column="1"]');
  expect((await names())[0]).toBe("a/clean");
});

test("shows the whole header above the rows when the table scrolls", async () => {
  const covered = await tab.evaluate(() => {
    const wrap = document.querySelector(".table-wrap");
    wrap.scrollTo(0, 200);
    return [...document.querySelectorAll("thead th")]
      .map((header) => header.getBoundingClientRect())
      .filter(({ left, right }) => right <= wrap.clientWidth && left >= 0)
      .filter(
        ({ left, top }) =>
          !document.elementFromPoint(left + 12, top + 14)?.closest("thead"),
      ).length;
  });
  expect(covered).toBe(0);
});

test("leaves room for the numbers beside a long name on a phone", async () => {
  await tab.setViewportSize({ width: 390, height: 844 });
  const widths = await tab.evaluate(() => {
    const cell = document.querySelector("tbody td");
    cell.querySelector("a").textContent = `owner/${"long-name-".repeat(9)}`;
    return [
      cell.offsetWidth,
      document.querySelector(".table-wrap").clientWidth,
    ];
  });
  await tab.setViewportSize({ width: 1280, height: 720 });
  expect(widths[0]).toBeLessThan(widths[1] * 0.6);
  expect(widths[0]).toBeGreaterThan(widths[1] * 0.35);
});

test("keeps the keyboard focus in the table after the last rows", async () => {
  await tab.focus(".more");
  await tab.keyboard.press("Enter");
  await status("60 of 60");
  expect(await tab.isHidden(".more")).toBe(true);
  expect(
    await tab.evaluate(
      () => document.activeElement.closest("tr")?.sectionRowIndex,
    ),
  ).toBe(50);
});

test("says when a sweep cannot be loaded or has no such repository", async () => {
  await tab.fill("input", "nothing");
  await status("No repository");
  await tab.selectOption("select", "gone");
  await status("could not be loaded: the server answered 404");
  expect(await tab.isHidden(".found")).toBe(true);
});

test("brings the whole form into view on a phone when its first field does", async () => {
  const style = component.match(/<style>([\s\S]*?)<\/style>/)[1];
  const phone = await browser.newPage({
    viewport: { width: 390, height: 844 },
  });
  await phone.setContent(
    `<style>${style}</style><div style="height:2000px"></div><div class="search"><form><label>Sweep<select></select></label><label>Repository<input></label><button>Show</button></form></div><div style="height:2000px"></div>`,
  );
  const bottom = await phone.evaluate(() => {
    document.querySelector("select").scrollIntoView({ block: "nearest" });
    return document.querySelector("button").getBoundingClientRect().bottom;
  });
  await phone.close();
  expect(bottom).toBeGreaterThan(0);
  expect(bottom).toBeLessThanOrEqual(844);
});
