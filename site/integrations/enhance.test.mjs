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

  test("refuses a page with a link inside a link", () => {
    expect(() =>
      enhance(page('<p><a href="/a">outer <a href="/b">inner</a></a></p>')),
    ).toThrow("a link inside a link");
  });
});
