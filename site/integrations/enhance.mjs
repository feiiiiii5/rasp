import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "node-html-parser";
import * as pagefind from "pagefind";
import { colorRules, detect, loadHighlighter, render } from "./highlight.mjs";

function htmlFiles(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      return htmlFiles(path);
    }
    return entry.name.endsWith(".html") ? [path] : [];
  });
}

function slugify(text) {
  return (
    text
      .toLowerCase()
      .normalize("NFKD")
      .replace(/[^\w\s-]/g, "")
      .trim()
      .replace(/[\s_]+/g, "-")
      .replace(/-+/g, "-") || "section"
  );
}

function escape(text) {
  return text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

const measurement =
  /^[~<>+-]?\s*[\d.,]+(\s*±\s*[\d.,]+)?\s*(ms|s|µs|KB|MB|GB|KiB|MiB|x|%)?$/;
const unmeasured = /^(|n\/a|none|-)$/;
const desktopColumn = 608;
const reportColumn = 960;
const tallTable = 20;
const longestTerm = 23;

function columnsOf(rows) {
  const labels = [];
  const columns = [];
  const spans = [];
  for (const row of rows) {
    let column = 0;
    for (const cell of row.querySelectorAll("th, td")) {
      while (spans[column] > 0) {
        spans[column] -= 1;
        column += 1;
      }
      if (cell.tagName === "TH") {
        labels[column] = cell;
      } else {
        columns[column] ??= [];
        columns[column].push(cell);
        if (labels[column])
          cell.setAttribute("data-label", labels[column].text.trim());
      }
      const span = Number(cell.getAttribute("rowspan") ?? 1);
      if (span > 1) spans[column] = span - 1;
      column += 1;
    }
    for (let rest = column; rest < spans.length; rest += 1)
      if (spans[rest] > 0) spans[rest] -= 1;
  }
  return { labels, columns };
}

function describeTable(table, room) {
  const rows = table.querySelectorAll("tr");
  const { labels, columns } = columnsOf(rows);
  let values = 0;
  let measured = 0;
  for (const [index, cells = []] of columns.entries()) {
    if (index === 0) {
      for (const cell of cells) cell.classList.add("row-head");
      continue;
    }
    const texts = cells.map((cell) => cell.text.trim());
    const numbers = texts.filter((text) => measurement.test(text)).length;
    values += texts.length;
    measured += numbers;
    if (
      numbers > 0 &&
      texts.every((text) => measurement.test(text) || unmeasured.test(text))
    )
      for (const cell of [labels[index], ...cells]) cell?.classList.add("num");
  }
  const kind = table.getAttribute("data-kind");
  if (kind === "data" || (!kind && values > 0 && measured * 2 >= values)) {
    const classes = ["data-table"];
    const filledLater = !table.querySelector("td");
    if (filledLater || textWidth(columns) > room) classes.push("wide");
    if (filledLater || rows.length > tallTable) classes.push("tall");
    return classes;
  }
  const classes = ["prose-table"];
  if (narrowest(rows) > room) classes.push("stack-table");
  if (columns.length === 2) classes.push("pair");
  return classes;
}

function textWidth(columns) {
  return columns.reduce(
    (sum, cells = []) =>
      sum +
      Math.max(...cells.map((cell) => cell.text.trim().length)) * 7.6 +
      20,
    0,
  );
}

function sectionOf(node) {
  for (
    let sibling = node.previousElementSibling;
    sibling;
    sibling = sibling.previousElementSibling
  ) {
    if (/^H[2-4]$/.test(sibling.tagName))
      return (
        sibling.querySelector(".anchor")
          ? sibling.childNodes
              .filter((child) => child.classList?.contains("anchor") !== true)
              .map((child) => child.text)
              .join("")
          : sibling.text
      ).trim();
  }
  return node.parentNode?.tagName ? sectionOf(node.parentNode) : "Data";
}

function unbreakable(cell) {
  let widest = 0;
  for (const code of cell.querySelectorAll("code")) {
    const pieces =
      code.classList.contains("token") || code.classList.contains("long-token")
        ? [code.text]
        : code.text.split(/\s+/);
    for (const piece of pieces) {
      widest = Math.max(widest, piece.length * 7.6 + 12);
    }
  }
  const prose = cell.text.replace(/\S*[^\s\w]\S*/g, " ");
  for (const word of prose.split(/\s+/)) {
    widest = Math.max(widest, word.length * 7.2);
  }
  return widest + 16;
}

function narrowest(rows) {
  const columns = [];
  for (const row of rows) {
    row.querySelectorAll("td, th").forEach((cell, column) => {
      columns[column] = Math.max(columns[column] ?? 0, unbreakable(cell));
    });
  }
  return columns.reduce((sum, width) => sum + width, 0);
}

export function enhance(html) {
  const root = parse(html, {
    comment: false,
    blockTextElements: { script: true, noscript: true, style: true },
  });
  const article = root.querySelector("article.prose");
  if (!article) {
    return html;
  }
  const used = new Set(
    root.querySelectorAll("[id]").map((element) => element.id),
  );
  const entries = [];
  for (const heading of article.querySelectorAll("h2, h3")) {
    if (heading.closest("a")) {
      continue;
    }
    const text = heading.textContent.trim();
    let id = heading.id;
    if (!id) {
      const base = slugify(text);
      id = base;
      for (let n = 2; used.has(id); n += 1) {
        id = `${base}-${n}`;
      }
      used.add(id);
      heading.setAttribute("id", id);
    }
    heading.insertAdjacentHTML(
      "beforeend",
      `<a class="anchor" data-pagefind-ignore href="#${id}" aria-label="Link to ${escape(text)}">#</a>`,
    );
    entries.push({ id, text, level: heading.tagName === "H2" ? 2 : 3 });
  }
  for (const code of article.querySelectorAll("code")) {
    const text = code.textContent;
    if (code.parentNode?.tagName !== "PRE" && !/\s/.test(text)) {
      code.classList.add(text.length <= 30 ? "token" : "long-token");
    }
  }
  for (const cell of article.querySelectorAll("th, td")) {
    if (cell.text.trim().length <= 22 && !cell.querySelector("br, pre")) {
      cell.classList.add("short");
    }
  }
  const room = article.classList.contains("report")
    ? reportColumn
    : desktopColumn;
  for (const table of article.querySelectorAll("table")) {
    const classes = describeTable(table, room);
    const caption = table.querySelector("caption")?.text.trim();
    const region = classes.includes("data-table")
      ? ` tabindex="0" role="region" aria-label="${escape(caption ?? sectionOf(table))} table"`
      : "";
    table.replaceWith(
      `<div class="table-wrap ${classes.join(" ")}"${region}>${table.toString()}</div>`,
    );
  }
  for (const list of article.querySelectorAll("dl")) {
    const longest = Math.max(
      0,
      ...list
        .querySelectorAll("dt code")
        .flatMap((code) => code.text.split(/\s+/))
        .map((word) => word.length),
    );
    if (longest > longestTerm) list.classList.add("stacked");
  }
  const textOf = (pre) =>
    (pre.querySelector("code") ?? pre).text.replace(/\n+$/, "");
  const bare = (pre) =>
    !pre.getAttribute("data-lang") && !pre.getAttribute("data-title");
  for (const pre of article.querySelectorAll("pre")) {
    if (pre.closest(".code-block") || !pre.parentNode) {
      continue;
    }
    let text = textOf(pre);
    let lang = pre.getAttribute("data-lang");
    const next = pre.nextElementSibling;
    if (
      bare(pre) &&
      next?.tagName === "PRE" &&
      bare(next) &&
      detect(text) === "bash" &&
      detect(textOf(next)) === "output"
    ) {
      const commands = text
        .split("\n")
        .map((line, index, all) =>
          /\\$/.test(all[index - 1] ?? "") ? line : `$ ${line}`,
        );
      text = `${commands.join("\n")}\n${textOf(next)}`;
      lang = "console";
      next.remove();
    }
    pre.replaceWith(render(text, lang, pre.getAttribute("data-title")));
  }
  const toc = root.querySelector("[data-toc]");
  if (toc) {
    if (entries.length >= 2) {
      toc.set_content(
        `<p aria-hidden="true">On this page</p><ul>${entries
          .map(
            (entry) =>
              `<li class="l${entry.level}"><a href="#${entry.id}">${escape(entry.text)}</a></li>`,
          )
          .join("")}</ul>`,
      );
    } else {
      toc.remove();
    }
  }
  const nested = root.querySelector("a a");
  if (nested) {
    throw new Error(
      `a link inside a link breaks the page: ${nested.parentNode.toString().slice(0, 160)}`,
    );
  }
  const rules = colorRules(article.toString());
  if (rules)
    root
      .querySelector("head")
      ?.insertAdjacentHTML("beforeend", `<style>${rules}</style>`);
  return root.toString();
}

export default function enhanceIntegration() {
  return {
    name: "rasp-enhance",
    hooks: {
      "astro:build:done": async ({ dir }) => {
        await loadHighlighter();
        for (const file of htmlFiles(fileURLToPath(dir))) {
          const html = readFileSync(file, "utf8");
          let next;
          try {
            next = enhance(html);
          } catch (error) {
            throw new Error(`${file}: ${error.message}`);
          }
          if (next !== html) {
            writeFileSync(file, next);
          }
        }
        const { index } = await pagefind.createIndex({});
        await index.addDirectory({ path: fileURLToPath(dir) });
        await index.writeFiles({
          outputPath: join(fileURLToPath(dir), "pagefind"),
        });
        await pagefind.close();
      },
    },
  };
}
