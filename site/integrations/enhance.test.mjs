import { beforeAll, describe, expect, test } from "bun:test";
import { parse } from "node-html-parser";
import { enhance } from "./enhance.mjs";
import { loadHighlighter } from "./highlight.mjs";

beforeAll(loadHighlighter);

const page = (body) =>
  `<html><body><nav data-toc></nav><article class="prose">${body}</article></body></html>`;

describe("enhance", () => {
  test("adds an anchor and a table of contents entry to prose headings", () => {
    const root = parse(enhance(page("<h2>Install</h2><h3>From npm</h3>")));
    expect(root.querySelector("h2").id).toBe("install");
    expect(root.querySelector("h2 a.anchor").getAttribute("href")).toBe(
      "#install",
    );
    expect(
      root.querySelectorAll("[data-toc] li").map((li) => li.textContent),
    ).toEqual(["Install", "From npm"]);
  });

  test("leaves headings inside card links without anchors or toc entries", () => {
    const html = enhance(
      page(
        '<h2>Next steps</h2><h2>More</h2><div class="cards"><a class="card" href="/docs/rules/"><h3>Rules</h3><p>What each rule flags.</p></a></div>',
      ),
    );
    const root = parse(html);
    expect(root.querySelector("a a")).toBeNull();
    expect(root.querySelector(".card h3").id).toBe("");
    expect(
      root.querySelector(".card").childNodes.map((node) => node.rawTagName),
    ).toEqual(["h3", "p"]);
    expect(
      root.querySelectorAll("[data-toc] li").map((li) => li.textContent),
    ).toEqual(["Next steps", "More"]);
  });

  test("keeps single-token inline code on one line", () => {
    const html = enhance(
      page(
        "<p><code>--include-entry-exports</code> or <code>rasp check --fix</code></p><pre><code>rasp</code></pre>",
      ),
    );
    expect(html).toContain(
      '<code class="token">--include-entry-exports</code>',
    );
    expect(html).toContain("<code>rasp check --fix</code>");
    expect(parse(html).querySelector("pre code.token")).toBeNull();
  });

  test("marks single-token code longer than 30 characters separately", () => {
    const html = enhance(
      page("<p><code>[package.metadata.cargo-machete]</code></p>"),
    );
    expect(html).toContain(
      '<code class="long-token">[package.metadata.cargo-machete]</code>',
    );
  });

  test("marks table cells of 18 characters or less as short", () => {
    const root = parse(
      enhance(
        page(
          "<table><tr><td>rasp audit web</td><td>a sentence that is long enough to wrap</td><td>a<br>b</td></tr></table>",
        ),
      ),
    );
    const cells = root.querySelectorAll("td");
    expect(cells.map((cell) => cell.classList.contains("short"))).toEqual([
      true,
      false,
      false,
    ]);
  });

  test("wraps each table in a scroll container", () => {
    const root = parse(enhance(page("<table><tr><td>a</td></tr></table>")));
    expect(root.querySelector(".table-wrap > table")).not.toBeNull();
  });

  test("labels prose table cells with their column headers", () => {
    const root = parse(
      enhance(
        page(
          "<table><thead><tr><th>Option</th><th>Handling</th></tr></thead><tbody><tr><td><code>semi</code></td><td>mapped to semi</td></tr></tbody></table>",
        ),
      ),
    );
    expect(
      root.querySelector(".table-wrap").classList.contains("prose-table"),
    ).toBe(true);
    const cells = root.querySelectorAll("td");
    expect(cells[0].classList.contains("row-head")).toBe(true);
    expect(cells.map((cell) => cell.getAttribute("data-label"))).toEqual([
      "Option",
      "Handling",
    ]);
  });

  test("keeps the labels in step with cells that span rows", () => {
    const root = parse(
      enhance(
        page(
          '<table><tr><th>Repo</th><th>Command</th><th>Note</th></tr><tr><td rowspan="2">swr</td><td>check</td><td>fast</td></tr><tr><td>spell</td><td>slow</td></tr></table>',
        ),
      ),
    );
    const second = root.querySelectorAll("tr")[2].querySelectorAll("td");
    expect(second.map((cell) => cell.getAttribute("data-label"))).toEqual([
      "Command",
      "Note",
    ]);
    expect(second[0].classList.contains("row-head")).toBe(false);
  });

  test("treats a table of measurements as data", () => {
    const root = parse(
      enhance(
        page(
          "<table><tr><th>Repo</th><th>Before</th><th>After</th></tr><tr><td>swr</td><td>63 ± 32 ms</td><td>1.79 s</td></tr></table>",
        ),
      ),
    );
    expect(
      root.querySelector(".table-wrap").classList.contains("data-table"),
    ).toBe(true);
    expect(root.querySelector("td.row-head").text).toBe("swr");
  });

  test("makes a data table a keyboard-reachable region named after its section", () => {
    const root = parse(
      enhance(
        page(
          "<h2>Timings</h2><table><tr><th>Repo</th><th>Before</th></tr><tr><td>swr</td><td>63 ms</td></tr></table>",
        ),
      ),
    );
    const wrap = root.querySelector(".table-wrap");
    expect(wrap.getAttribute("tabindex")).toBe("0");
    expect(wrap.getAttribute("role")).toBe("region");
    expect(wrap.getAttribute("aria-label")).toBe("Timings table");
  });

  test("lets a data table scroll when a script fills it later", () => {
    const root = parse(
      enhance(
        page(
          '<table data-kind="data"><thead><tr><th>Name</th><th>Files</th></tr></thead><tbody></tbody></table>',
        ),
      ),
    );
    const { classList } = root.querySelector(".table-wrap");
    for (const name of ["data-table", "wide", "tall"])
      expect(classList.contains(name)).toBe(true);
  });

  test("stacks a prose table at every width when it cannot fit the desktop column", () => {
    const token = (name) =>
      `<code>${name}.hookSpecificOutput.additionalContext</code>`;
    const root = parse(
      enhance(
        page(
          `<table><tr><th>Agent</th><th>post-tool</th><th>stop</th></tr><tr><td>codex</td><td>${token("a")}</td><td>${token("b")}</td></tr></table>`,
        ),
      ),
    );
    expect(
      root.querySelector(".table-wrap").classList.contains("stack-table"),
    ).toBe(true);
    const narrow = parse(
      enhance(
        page(
          "<table><tr><th>Key</th><th>Meaning</th></tr><tr><td>semi</td><td>Print semicolons</td></tr></table>",
        ),
      ),
    );
    expect(
      narrow.querySelector(".table-wrap").classList.contains("stack-table"),
    ).toBe(false);
  });

  test("refuses a page with a link inside a link", () => {
    expect(() =>
      enhance(page('<p><a href="/a">outer <a href="/b">inner</a></a></p>')),
    ).toThrow("a link inside a link");
  });
});
