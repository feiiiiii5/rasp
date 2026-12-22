export type Option = { flag: string; text: string; default?: string };
export type Recipe = { command: string; text: string };
export type Block =
  | string
  | { h3: string }
  | { list: string[] }
  | { numbered: string[] }
  | { steps: string[] }
  | { code: string; lang?: string; title?: string }
  | { callout: string; warn?: boolean }
  | { table: { head: string[]; rows: string[][] } }
  | { defs: [string, string][] }
  | { options: Option[] }
  | { recipes: Recipe[] };
export type Section = { title: string; blocks: Block[] };
export type Link = { href: string; label: string };

export function escape(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function inline(text: string): string {
  let html = "";
  let last = 0;
  for (const match of text.matchAll(
    /`([^`]+)`|\[((?:`[^`]*`|[^\]])+)\]\(([^)\s]+)\)/g,
  )) {
    html += escape(text.slice(last, match.index));
    html +=
      match[1] !== undefined
        ? `<code>${escape(match[1])}</code>`
        : `<a href="${escape(match[3])}">${inline(match[2])}</a>`;
    last = (match.index ?? 0) + match[0].length;
  }
  return html + escape(text.slice(last));
}

const items = (values: string[]) =>
  values.map((value) => `<li>${inline(value)}</li>`).join("");

function option(item: Option): string {
  const fallback = item.default ? ` Default: ${inline(item.default)}.` : "";
  const flags = item.flag
    .split(/(, | \/ )/)
    .map((part, index) =>
      index % 2 ? escape(part) : `<code>${escape(part)}</code>`,
    )
    .join("");
  return `<dt>${flags}</dt><dd>${inline(item.text)}${fallback}</dd>`;
}

export function block(value: Block): string {
  if (typeof value === "string") return `<p>${inline(value)}</p>`;
  if ("h3" in value) return `<h3>${inline(value.h3)}</h3>`;
  if ("list" in value) return `<ul>${items(value.list)}</ul>`;
  if ("numbered" in value) return `<ol>${items(value.numbered)}</ol>`;
  if ("steps" in value) return `<ol class="steps">${items(value.steps)}</ol>`;
  if ("code" in value)
    return `<pre${value.lang ? ` data-lang="${escape(value.lang)}"` : ""}${value.title ? ` data-title="${escape(value.title)}"` : ""}><code>${escape(value.code)}</code></pre>`;
  if ("callout" in value)
    return `<div class="${value.warn ? "alert warning" : "alert"}" role="note" aria-label="${value.warn ? "Warning" : "Note"}"><p>${inline(value.callout)}</p></div>`;
  if ("table" in value) {
    const head = value.table.head
      .map((cell) => `<th>${inline(cell)}</th>`)
      .join("");
    const rows = value.table.rows
      .map(
        (row) =>
          `<tr>${row.map((cell) => `<td>${inline(cell)}</td>`).join("")}</tr>`,
      )
      .join("");
    return `<table><thead><tr>${head}</tr></thead><tbody>${rows}</tbody></table>`;
  }
  if ("defs" in value)
    return `<dl>${value.defs.map(([term, text]) => `<dt>${inline(term)}</dt><dd>${inline(text)}</dd>`).join("")}</dl>`;
  if ("options" in value)
    return `<dl>${value.options.map(option).join("")}</dl>`;
  return value.recipes
    .map(
      (recipe) =>
        `<p>${inline(recipe.text)}</p><pre data-lang="bash"><code>${escape(recipe.command)}</code></pre>`,
    )
    .join("");
}

export function blocks(values: Block[]): string {
  return values.map(block).join("");
}

export function slug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
}

export function plain(text: string): string {
  return text
    .replace(/\[((?:`[^`]*`|[^\]])+)\]\([^)\s]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "$1");
}
