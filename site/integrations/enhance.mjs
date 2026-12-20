import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "node-html-parser";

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

export function enhance(html) {
  const root = parse(html, { comment: false });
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
      `<a class="anchor" href="#${id}" aria-label="Link to ${escape(text)}">#</a>`,
    );
    entries.push({ id, text, level: heading.tagName === "H2" ? 2 : 3 });
  }
  for (const code of article.querySelectorAll("code")) {
    const text = code.textContent;
    if (code.parentNode?.tagName !== "PRE" && !/\s/.test(text)) {
      code.classList.add(text.length <= 30 ? "token" : "long-token");
    }
  }
  for (const cell of article.querySelectorAll("td")) {
    if (cell.text.trim().length <= 18 && !cell.querySelector("br")) {
      cell.classList.add("short");
    }
  }
  for (const table of article.querySelectorAll("table")) {
    if (table.parentNode?.classList?.contains("table-wrap")) {
      continue;
    }
    table.replaceWith(`<div class="table-wrap">${table.toString()}</div>`);
  }
  for (const pre of article.querySelectorAll("pre")) {
    if (pre.parentNode?.classList?.contains("code-block")) {
      continue;
    }
    pre.replaceWith(
      `<div class="code-block">${pre.toString()}<button type="button" class="copy" data-copy-pre aria-label="Copy code to clipboard">Copy</button></div>`,
    );
  }
  const toc = root.querySelector("[data-toc]");
  if (toc) {
    if (entries.length >= 2) {
      toc.set_content(
        `<p>On this page</p><ul>${entries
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
  return root.toString();
}

export default function enhanceIntegration() {
  return {
    name: "rasp-enhance",
    hooks: {
      "astro:build:done": ({ dir }) => {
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
      },
    },
  };
}
