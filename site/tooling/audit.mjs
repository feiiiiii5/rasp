import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
} from "node:fs";
import { createRequire } from "node:module";
import { join, relative, resolve, sep } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { Launcher } from "chrome-launcher";
import { chromium, firefox, webkit } from "playwright-core";
import { preview } from "vite";

export const views = [1440, 390].flatMap((width) =>
  ["dark", "light"].map((theme) => ({ width, theme })),
);

const sampleViews = views.filter(
  ({ width, theme }) =>
    (width === 390 && theme === "light") ||
    (width === 1440 && theme === "dark"),
);

export const engines = [
  { name: "chromium", browserType: chromium, views, axe: true },
  { name: "webkit", browserType: webkit, views: sampleViews, axe: false },
  { name: "firefox", browserType: firefox, views: sampleViews, axe: false },
];

const longTokenWidth = 600;
const longTokenLength = 30;
const overlapMargin = 2;
const wcagTags = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const axeSource = readFileSync(
  createRequire(import.meta.url).resolve("axe-core/axe.min.js"),
  "utf8",
);
const tabLimit = 800;
const loadingLimit = 60000;
const quietAfterLoading = 3000;
const shotLimit = 32000;

function htmlFiles(root) {
  return readdirSync(root, { withFileTypes: true }).flatMap((entry) => {
    const path = join(root, entry.name);
    if (entry.isDirectory())
      return entry.name === "_astro" ? [] : htmlFiles(path);
    return entry.name.endsWith(".html") && !isRedirect(path) ? [path] : [];
  });
}

function isRedirect(file) {
  return /<meta\s+http-equiv="refresh"/i.test(readFileSync(file, "utf8"));
}

function routeOf(dist, file) {
  const path = `/${relative(dist, file).split(sep).join("/")}`;
  return path.endsWith("/index.html")
    ? path.slice(0, -"index.html".length)
    : path;
}

function fileOf(dist, pathname) {
  let path;
  try {
    path = decodeURIComponent(pathname);
  } catch {
    return undefined;
  }
  const target = join(dist, path);
  if (!target.startsWith(dist)) return undefined;
  const candidates = path.endsWith("/")
    ? [join(target, "index.html")]
    : [target, join(target, "index.html")];
  return candidates.find(
    (candidate) => existsSync(candidate) && statSync(candidate).isFile(),
  );
}

function strippedSource(html) {
  return html
    .replaceAll(/<!--[\s\S]*?-->/g, "")
    .replaceAll(/<(script|style|template)\b[\s\S]*?<\/\1\s*>/gi, "");
}

export function nestedInteractive(html) {
  const found = [];
  const open = [];
  for (const match of strippedSource(html).matchAll(
    /<(\/?)(a|button)\b([^>]*)>/gi,
  )) {
    const [tag, closing, name, attributes] = match;
    const lower = name.toLowerCase();
    if (closing) {
      const index = open.findLastIndex((entry) => entry.name === lower);
      if (index !== -1) open.splice(index);
      continue;
    }
    if (open.length > 0) {
      const outer = open.at(-1);
      found.push({
        selector: `${outer.name}${outer.label} ${lower}`,
        text: tag.slice(0, 80),
      });
    }
    const href = attributes.match(/\bhref="([^"]*)"/)?.[1];
    const className = attributes
      .match(/\bclass="([^"]*)"/)?.[1]
      ?.trim()
      .split(/\s+/)[0];
    open.push({
      name: lower,
      label: href ? `[href="${href}"]` : className ? `.${className}` : "",
    });
  }
  return found;
}

function inspect({ codeLimit, overlapMargin }) {
  const faults = [];
  const add = (kind, element, text) =>
    faults.push({
      kind,
      selector: selectorOf(element),
      text: clean(text ?? element.innerText ?? ""),
    });
  function clean(text) {
    const flat = text.replaceAll(/\s+/g, " ").trim();
    return flat.length > 80 ? `${flat.slice(0, 77)}...` : flat;
  }
  function selectorOf(element) {
    const parts = [];
    for (
      let node = element;
      node && node !== document.body && parts.length < 6;
      node = node.parentElement
    ) {
      if (node.id) {
        parts.unshift(`#${CSS.escape(node.id)}`);
        break;
      }
      let part = node.tagName.toLowerCase();
      const classes = [...node.classList]
        .filter((name) => !name.startsWith("astro-"))
        .slice(0, 2);
      if (classes.length > 0)
        part += `.${classes.map((name) => CSS.escape(name)).join(".")}`;
      const siblings = node.parentElement
        ? [...node.parentElement.children].filter(
            (sibling) => sibling.tagName === node.tagName,
          )
        : [];
      if (siblings.length > 1)
        part += `:nth-of-type(${siblings.indexOf(node) + 1})`;
      parts.unshift(part);
    }
    return parts.join(" > ");
  }
  function shown(element) {
    return element.checkVisibility({
      opacityProperty: true,
      visibilityProperty: true,
      contentVisibilityAuto: true,
    });
  }
  function transparent(color) {
    return (
      color === "transparent" ||
      /^rgba\(.*,\s*0\)$/.test(color) ||
      /\/\s*0\)$/.test(color)
    );
  }
  function hasArea(rect) {
    return rect.width > 0 && rect.height > 0;
  }
  function hasContent(element) {
    for (const media of element.querySelectorAll(
      "img, svg, video, canvas, iframe, input, textarea, select",
    )) {
      if (shown(media) && hasArea(media.getBoundingClientRect())) return true;
    }
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const parent = node.parentElement;
      if (
        !node.data.trim() ||
        !parent ||
        !shown(parent) ||
        transparent(getComputedStyle(parent).color)
      )
        continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      if ([...range.getClientRects()].some(hasArea)) return true;
    }
    for (const node of [element, ...element.querySelectorAll("*")]) {
      if (!shown(node)) continue;
      for (const pseudo of ["::before", "::after"]) {
        const { content } = getComputedStyle(node, pseudo);
        if (content && !["none", "normal", '""'].includes(content)) return true;
      }
    }
    return false;
  }
  function lineCount(node) {
    const range = document.createRange();
    range.selectNodeContents(node);
    const centers = [...range.getClientRects()]
      .filter((rect) => rect.width > 1)
      .map((rect) => rect.top + rect.height / 2)
      .sort((a, b) => a - b);
    return centers.filter(
      (center, index) => index === 0 || center - centers[index - 1] > 6,
    ).length;
  }

  const unboxed = new Set([
    "HTML",
    "BODY",
    "MAIN",
    "HEADER",
    "FOOTER",
    "INPUT",
    "TEXTAREA",
    "SELECT",
    "HR",
    "IMG",
    "VIDEO",
    "CANVAS",
    "IFRAME",
    "TABLE",
    "THEAD",
    "TBODY",
    "TFOOT",
    "TR",
    "TD",
    "TH",
  ]);
  const empty = [];
  for (const element of document.querySelectorAll("body *")) {
    if (
      unboxed.has(element.tagName) ||
      element.closest("svg, details:not([open]) > :not(summary)") ||
      !shown(element)
    )
      continue;
    if (empty.some((outer) => outer.contains(element))) continue;
    const rect = element.getBoundingClientRect();
    if (rect.width < 24 || rect.height < 24 || rect.width * rect.height < 1500)
      continue;
    const style = getComputedStyle(element);
    const bordered = ["Top", "Right", "Bottom", "Left"].some(
      (side) =>
        parseFloat(style[`border${side}Width`]) > 0 &&
        style[`border${side}Style`] !== "none" &&
        !transparent(style[`border${side}Color`]),
    );
    if (!bordered && transparent(style.backgroundColor)) continue;
    if (!hasContent(element)) {
      empty.push(element);
      add(
        "empty box",
        element,
        `${Math.round(rect.width)}x${Math.round(rect.height)}`,
      );
    }
  }

  const overflow = document.documentElement.scrollWidth - window.innerWidth;
  if (overflow > 1) {
    const clipped = (element) => {
      for (
        let node = element.parentElement;
        node && node !== document.body;
        node = node.parentElement
      ) {
        if (getComputedStyle(node).overflowX !== "visible") return true;
      }
      return false;
    };
    const wide = [...document.querySelectorAll("body *")].filter(
      (element) =>
        element.getBoundingClientRect().right > window.innerWidth + 1 &&
        getComputedStyle(element).position !== "fixed" &&
        !clipped(element),
    );
    const outermost = wide.filter(
      (element) => !wide.includes(element.parentElement),
    );
    for (const element of outermost.slice(0, 3))
      add(
        "sideways scroll",
        element,
        `${overflow}px: ${element.innerText ?? ""}`,
      );
    if (outermost.length === 0)
      add("sideways scroll", document.body, `${overflow}px`);
  }

  for (const element of document.querySelectorAll(
    "a a, a button, button a, button button",
  ))
    add("nested link", element);

  for (const image of document.images) {
    if (image.naturalWidth === 0 && shown(image))
      add("broken image", image, image.getAttribute("src") ?? "");
  }

  for (const cell of document.querySelectorAll("td, th")) {
    if (!shown(cell)) continue;
    if (!hasContent(cell)) {
      add("blank cell", cell, "");
      continue;
    }
    const text = cell.innerText.trim();
    if (text.length <= 18 && !text.includes("\n") && lineCount(cell) > 1)
      add("short cell wraps", cell, text);
  }

  for (const table of document.querySelectorAll("table")) {
    const wrap = table.closest(".table-wrap") ?? table.parentElement;
    if (!shown(table) || table.scrollWidth - wrap.clientWidth <= 1) continue;
    const hidden = `${table.scrollWidth - wrap.clientWidth}px hidden`;
    if (!wrap.classList.contains("data-table")) {
      add("table cut off", table, hidden);
      continue;
    }
    const firstCell = table.querySelector("th, td");
    const cue =
      getComputedStyle(wrap).backgroundImage.includes("gradient") &&
      firstCell &&
      getComputedStyle(firstCell).position === "sticky";
    if (!cue) add("table scrolls without cue", table, hidden);
  }

  for (const code of document.querySelectorAll("code")) {
    if (code.closest("pre") || !shown(code)) continue;
    const text = code.textContent.trim();
    if (!text || /\s/.test(text) || text.length > codeLimit) continue;
    if (lineCount(code) > 1) add("code split", code, text);
  }

  const clips = new Map();
  function clipOf(element) {
    if (!element || element === document.documentElement) return undefined;
    if (clips.has(element)) return clips.get(element);
    const style = getComputedStyle(element);
    let clip = clipOf(element.parentElement);
    if (
      clip !== null &&
      (style.clipPath !== "none" || (style.clip && style.clip !== "auto"))
    )
      clip = null;
    else if (
      clip !== null &&
      (style.overflowX !== "visible" || style.overflowY !== "visible")
    )
      clip = intersect(clip, element.getBoundingClientRect());
    clips.set(element, clip);
    return clip;
  }
  function intersect(a, b) {
    if (!a)
      return { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
    const left = Math.max(a.left, b.left);
    const top = Math.max(a.top, b.top);
    const right = Math.min(a.right, b.right);
    const bottom = Math.min(a.bottom, b.bottom);
    return right > left && bottom > top ? { left, top, right, bottom } : null;
  }
  const textBoxes = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (!node.data.trim() || !shown(node.parentElement)) continue;
    const clip = clipOf(node.parentElement);
    if (clip === null) continue;
    const lineHeight = Number.parseFloat(
      getComputedStyle(node.parentElement).lineHeight,
    );
    const range = document.createRange();
    range.selectNodeContents(node);
    for (const rect of range.getClientRects()) {
      const leading = Number.isFinite(lineHeight)
        ? Math.max(0, (rect.height - lineHeight) / 2)
        : 0;
      const box = intersect(clip, {
        left: rect.left,
        right: rect.right,
        top: rect.top + leading,
        bottom: rect.bottom - leading,
      });
      if (box) textBoxes.push({ ...box, node });
    }
  }
  textBoxes.sort((a, b) => a.top - b.top);
  const overlapping = new Set();
  for (const [index, box] of textBoxes.entries()) {
    for (const other of textBoxes.slice(index + 1)) {
      if (other.top >= box.bottom - overlapMargin) break;
      if (other.node === box.node) continue;
      const across =
        Math.min(box.right, other.right) - Math.max(box.left, other.left);
      const down =
        Math.min(box.bottom, other.bottom) - Math.max(box.top, other.top);
      if (across <= overlapMargin || down <= overlapMargin) continue;
      const element = other.node.parentElement;
      if (overlapping.has(element)) continue;
      overlapping.add(element);
      add(
        "text overlaps text",
        element,
        `${clean(other.node.data)} over ${clean(box.node.data)}`,
      );
    }
  }

  const links = [...document.querySelectorAll("a[href]")].map((anchor) => ({
    href: anchor.href,
    raw: anchor.getAttribute("href"),
    selector: selectorOf(anchor),
    text: clean(anchor.innerText ?? ""),
  }));
  const ids = [...document.querySelectorAll("[id], a[name]")].map(
    (element) => element.id || element.getAttribute("name"),
  );
  return { faults, links, ids };
}

async function axeFaults(page) {
  await page.addScriptTag({ content: axeSource });
  const violations = await page.evaluate(async (tags) => {
    const { violations } = await window.axe.run(document, {
      runOnly: { type: "tag", values: tags },
      resultTypes: ["violations"],
    });
    return violations.map(({ id, nodes }) => ({
      id,
      nodes: nodes.map((node) => ({
        target: node.target.join(" "),
        html: node.html,
      })),
    }));
  }, wcagTags);
  return violations.flatMap(({ id, nodes }) =>
    nodes.map((node) => ({
      kind: `axe ${id}`,
      selector: node.target,
      text: node.html.replaceAll(/\s+/g, " ").slice(0, 80),
    })),
  );
}

function focusState(again) {
  const element = document.activeElement;
  if (!element || element === document.body) return { done: true };
  if (!again) {
    if (window.auditVisited.has(element)) return { done: true };
    window.auditVisited.add(element);
  }
  const describe = (node) => {
    const parts = [];
    for (
      let current = node;
      current && current !== document.body && parts.length < 4;
      current = current.parentElement
    ) {
      if (current.id) {
        parts.unshift(`#${CSS.escape(current.id)}`);
        break;
      }
      const classes = [...current.classList].slice(0, 2);
      parts.unshift(
        current.tagName.toLowerCase() +
          (classes.length
            ? `.${classes.map((name) => CSS.escape(name)).join(".")}`
            : ""),
      );
    }
    return parts.join(" > ");
  };
  const text = (element.getAttribute("aria-label") ?? element.textContent ?? "")
    .replaceAll(/\s+/g, " ")
    .trim()
    .slice(0, 60);
  const faults = [];
  const rect = element.getBoundingClientRect();
  let hidden =
    rect.width === 0 || rect.height === 0
      ? "zero size"
      : element.checkVisibility({
            opacityProperty: true,
            visibilityProperty: true,
          })
        ? ""
        : "transparent or invisible";
  for (
    let ancestor = element.parentElement;
    !hidden && ancestor;
    ancestor = ancestor.parentElement
  ) {
    const style = getComputedStyle(ancestor);
    if (style.overflowX === "visible" && style.overflowY === "visible")
      continue;
    const box = ancestor.getBoundingClientRect();
    if (
      rect.right <= box.left ||
      rect.left >= box.right ||
      rect.bottom <= box.top ||
      rect.top >= box.bottom
    )
      hidden = "clipped by an ancestor";
  }
  if (
    !hidden &&
    (rect.bottom <= 0 ||
      rect.top >= innerHeight ||
      rect.right <= 0 ||
      rect.left >= innerWidth)
  )
    hidden = "outside the viewport";
  const covering = (() => {
    if (hidden) return null;
    const lines = [...element.getClientRects()].filter(
      (line) => line.width > 0 && line.height > 0,
    );
    let first = null;
    for (const line of lines.length ? lines : [rect]) {
      const x = Math.min(
        Math.max(line.left + line.width / 2, 0),
        innerWidth - 1,
      );
      const y = Math.min(
        Math.max(line.top + line.height / 2, 0),
        innerHeight - 1,
      );
      const top = document.elementFromPoint(x, y);
      if (
        !top ||
        top === element ||
        element.contains(top) ||
        top.contains(element)
      )
        return null;
      first ??= top;
    }
    return first;
  })();
  if ((hidden || covering) && !again) return { retry: true };
  if (hidden) {
    faults.push({
      kind: "focus on hidden element",
      selector: describe(element),
      text: `${hidden}: ${text}`,
    });
    return { faults };
  }
  const before = window.auditUnfocused.get(element);
  const style = getComputedStyle(element);
  const outline =
    style.outlineStyle !== "none" &&
    Number.parseFloat(style.outlineWidth) > 0 &&
    !/rgba\([^)]*,\s*0\)|transparent/.test(style.outlineColor);
  const ring =
    style.boxShadow !== "none" && style.boxShadow !== before?.boxShadow;
  const changed =
    (outline &&
      (!before ||
        before.outline !==
          `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`)) ||
    ring;
  if (!changed)
    faults.push({
      kind: "focus not visible",
      selector: describe(element),
      text,
    });
  if (covering)
    faults.push({
      kind: "focus obscured",
      selector: describe(element),
      text: `under ${describe(covering)}: ${text}`,
    });
  return { faults };
}

function focusStart() {
  const start = document.createElement("span");
  start.tabIndex = -1;
  document.body.prepend(start);
  start.focus({ preventScroll: true });
  start.remove();
  window.scrollTo(0, 0);
}

function pressTab(page) {
  const safari =
    page.context().browser()?.browserType().name() === "webkit" &&
    process.platform === "darwin";
  return page.keyboard.press(safari ? "Alt+Tab" : "Tab");
}

async function tabFaults(page) {
  await page.addStyleTag({
    content:
      "*, *::before, *::after { transition: none !important; animation: none !important; }",
  });
  await page.evaluate(() => {
    window.auditVisited = new Set();
    window.auditUnfocused = new Map();
    for (const element of document.querySelectorAll("*")) {
      if (element.tabIndex < 0) continue;
      const style = getComputedStyle(element);
      window.auditUnfocused.set(element, {
        outline: `${style.outlineStyle} ${style.outlineWidth} ${style.outlineColor}`,
        boxShadow: style.boxShadow,
      });
    }
  });
  await page.evaluate(focusStart);
  const faults = [];
  for (let step = 0; step < tabLimit; step += 1) {
    await pressTab(page);
    let state = await page.evaluate(focusState, false);
    if (state.retry) {
      await page.waitForTimeout(100);
      state = await page.evaluate(focusState, true);
    }
    if (state.done) break;
    faults.push(...state.faults);
  }
  return faults;
}

async function tabTo(page, selector) {
  await page.evaluate(focusStart);
  for (let step = 0; step < tabLimit; step += 1) {
    await pressTab(page);
    const state = await page.evaluate(
      (target) => ({
        found: document.activeElement?.matches(target) ?? false,
        end:
          !document.activeElement || document.activeElement === document.body,
      }),
      selector,
    );
    if (state.found) return true;
    if (state.end && step > 0) return false;
  }
  return false;
}

const networkOf = new WeakMap();

function trackNetwork(page) {
  const network = { inflight: 0, last: Date.now() };
  const start = () => {
    network.inflight += 1;
    network.last = Date.now();
  };
  const end = () => {
    network.inflight -= 1;
    network.last = Date.now();
  };
  page.on("request", start);
  page.on("requestfinished", end);
  page.on("requestfailed", end);
  networkOf.set(page, network);
}

async function waitWhileLoading(page, check) {
  const network = networkOf.get(page);
  const start = Date.now();
  while (Date.now() - start < loadingLimit) {
    if (await page.evaluate(check)) return true;
    const quiet =
      network.inflight === 0 &&
      Date.now() - Math.max(network.last, start) >= quietAfterLoading;
    if (quiet) return false;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return false;
}

async function scriptsReady(page) {
  try {
    await page.waitForFunction(
      () => document.documentElement.dataset.scripts !== "loading",
      undefined,
      { timeout: loadingLimit },
    );
    return true;
  } catch {
    return false;
  }
}

function closeOpenDialogs() {
  for (const dialog of document.querySelectorAll("dialog[open]"))
    dialog.close();
}

async function waitFor(page, check, argument) {
  try {
    await page.waitForFunction(check, argument, { timeout: 3000 });
    return true;
  } catch {
    return false;
  }
}

async function themeFaults(page) {
  if (!(await page.$("[data-theme-toggle]"))) return [];
  const fault = (text) => [
    { kind: "keyboard theme toggle", selector: "[data-theme-toggle]", text },
  ];
  if (!(await tabTo(page, "[data-theme-toggle]")))
    return fault("not reachable with Tab");
  const theme = () =>
    page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const before = await theme();
  await page.keyboard.press("Enter");
  const afterEnter = await theme();
  if (afterEnter === before) return fault("Enter does not change the theme");
  await page.keyboard.press("Space");
  if ((await theme()) !== before)
    return fault("Space does not change the theme back");
  return [];
}

async function searchFaults(page) {
  if (
    !(await page.$("[data-search-open]")) ||
    !(await page.$("dialog[data-search]"))
  )
    return [];
  const fault = (text) => [
    { kind: "keyboard search", selector: "[data-search-open]", text },
  ];
  if (!(await tabTo(page, "[data-search-open]")))
    return fault("not reachable with Tab");
  await page.keyboard.press("Enter");
  if (!(await waitFor(page, searchInputFocused)))
    return fault("Enter does not open the search with focus in its input");
  await page.keyboard.type("rasp");
  const results = await waitWhileLoading(page, () =>
    document.querySelector("dialog[data-search]")?.querySelector("a[href]"),
  );
  if (!results) return fault("typing a query shows no results");
  if (!(await waitFor(page, searchInputFocused)))
    return fault("showing results moves focus out of the search input");
  const closing = await page.evaluateHandle(() => ({
    closed: new Promise((resolve) =>
      document
        .querySelector("dialog[data-search]")
        .addEventListener("close", () => resolve(true), { once: true }),
    ),
  }));
  await page.keyboard.press("Escape");
  const closed = await page.evaluate(
    ({ closed }) =>
      Promise.race([
        closed,
        new Promise((resolve) => setTimeout(() => resolve(false), 3000)),
      ]),
    closing,
  );
  await closing.dispose();
  if (!closed) return fault("Escape does not close the search");
  const focus = await page.evaluate(() => {
    const active = document.activeElement;
    return active?.matches("[data-search-open]")
      ? ""
      : active && active !== document.body
        ? active.tagName.toLowerCase()
        : "the page";
  });
  if (focus)
    return fault(
      `Escape does not return focus to the search button (focus is on ${focus})`,
    );
  return [];
}

function searchInputFocused() {
  const dialog = document.querySelector("dialog[data-search]");
  return (
    dialog?.open &&
    document.activeElement?.matches("input") &&
    dialog.contains(document.activeElement)
  );
}

async function menuFaults(page) {
  const menus = await page.$$eval("details:has(> nav)", (all) =>
    all.map((menu, index) => ({
      index,
      name: `details${[...menu.classList].map((name) => `.${name}`).join("")}`,
      shown: menu.querySelector(":scope > summary")?.checkVisibility() ?? false,
    })),
  );
  const faults = [];
  for (const { index, name, shown } of menus) {
    if (!shown) continue;
    await page.evaluate((position) => {
      for (const [at, menu] of document
        .querySelectorAll("details:has(> nav)")
        .entries())
        menu.toggleAttribute("data-audit-menu", at === position);
    }, index);
    const target = "details[data-audit-menu] > summary";
    const fault = (text) =>
      faults.push({ kind: "keyboard menu", selector: name, text });
    const isOpen = () =>
      page.evaluate(
        () => document.querySelector("details[data-audit-menu]").open,
      );
    if (!(await tabTo(page, target))) {
      fault("not reachable with Tab");
      continue;
    }
    await page.keyboard.press("Enter");
    if (!(await isOpen())) {
      fault("Enter does not open the menu");
      continue;
    }
    await pressTab(page);
    const inside = await page.evaluate(() => {
      const menu = document.querySelector("details[data-audit-menu]");
      const active = document.activeElement;
      return menu.contains(active) && active.checkVisibility();
    });
    if (!inside) fault("Tab does not move into the open menu");
    await page.keyboard.press("Escape");
    const closed = await page.evaluate(
      (selector) =>
        !document.querySelector("details[data-audit-menu]").open &&
        document.activeElement?.matches(selector),
      target,
    );
    if (!closed) {
      fault("Escape does not close the menu and return focus to its button");
      continue;
    }
    await page.keyboard.press("Space");
    if (!(await isOpen())) fault("Space does not open the menu");
    await page.keyboard.press("Escape");
  }
  return faults;
}

async function installFaults(page) {
  if (!(await page.$("[data-install]"))) return [];
  const faults = [];
  const fault = (text) =>
    faults.push({ kind: "keyboard install", selector: "[data-install]", text });
  const command = () =>
    page.$eval(
      "[data-install] [data-install-command]",
      (code) => code.textContent,
    );
  for (const key of ["Enter", "Space"]) {
    const marked = await page.evaluate(() => {
      for (const tab of document.querySelectorAll(
        "[data-install] [data-target]",
      ))
        tab.removeAttribute("data-target");
      const idle = document.querySelector(
        '[data-install] button[aria-pressed="false"]',
      );
      idle?.setAttribute("data-target", "");
      return Boolean(idle);
    });
    if (!marked) break;
    if (!(await tabTo(page, "[data-install] [data-target]"))) {
      fault("an install method is not reachable with Tab");
      return faults;
    }
    const before = await command();
    await page.keyboard.press(key);
    const pressed = await page.$eval("[data-install] [data-target]", (tab) =>
      tab.getAttribute("aria-pressed"),
    );
    if (pressed !== "true" || (await command()) === before)
      fault(`${key} does not choose an install method`);
  }
  const marked = await page.evaluate(() => {
    const select = document.querySelector("[data-install] select[data-pick]");
    select?.setAttribute("data-target", "");
    return Boolean(select);
  });
  if (marked) {
    const before = await command();
    if (!(await tabTo(page, "[data-install] select[data-target]")))
      fault("an install picker is not reachable with Tab");
    else if ((await command()) !== before)
      fault("focusing an install picker changes the command");
    else {
      await page.keyboard.press("ArrowDown");
      if ((await command()) === before)
        fault("arrow keys on an install picker do not change the command");
    }
  }
  return faults;
}

async function settle(page) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(
      [...document.images].map((image) => {
        image.loading = "eager";
        return image.decode().catch(() => undefined);
      }),
    );
  });
}

function shotName(route, { width, theme }) {
  const name =
    route.replaceAll(/^\/|\/$/g, "").replaceAll(/[^\w.-]+/g, "_") || "home";
  return `${name}-${width}-${theme}.jpg`;
}

async function auditView({
  engine,
  browser,
  view,
  routes,
  origin,
  shots,
  record,
  collect,
}) {
  const context = await browser.newContext({
    viewport: { width: view.width, height: view.width < 600 ? 844 : 900 },
    deviceScaleFactor: 1,
    colorScheme: view.theme,
  });
  await context.addInitScript((theme) => {
    if (theme === "light") localStorage.setItem("rasp-theme", "light");
    else localStorage.removeItem("rasp-theme");
  }, view.theme);
  for (const route of routes) {
    const page = await context.newPage();
    const errors = new Set();
    page.on("pageerror", (error) => errors.add(error.message));
    page.on("console", (message) => {
      if (
        message.type() === "error" &&
        !message.text().startsWith("Failed to load resource")
      )
        errors.add(message.text());
    });
    page.on("response", (response) => {
      if (response.status() >= 400)
        errors.add(
          `${response.status()} ${response.url().replace(origin, "")}`,
        );
    });
    page.on("requestfailed", (request) =>
      errors.add(
        `${request.failure()?.errorText ?? "failed"} ${request.url().replace(origin, "")}`,
      ),
    );
    trackNetwork(page);
    await page.goto(`${origin}${route}`, { waitUntil: "load" });
    await settle(page);
    const ready = await scriptsReady(page);
    if (!ready)
      record(route, {
        kind: "page scripts",
        selector: "html[data-scripts]",
        text: "the page scripts never marked the page ready",
      });
    const result = await page.evaluate(inspect, {
      codeLimit: view.width >= longTokenWidth ? Infinity : longTokenLength,
      overlapMargin,
    });
    for (const fault of result.faults) record(route, fault);
    if (engine.axe)
      for (const fault of await axeFaults(page)) record(route, fault);
    for (const error of errors)
      record(route, {
        kind: "console error",
        selector: "page",
        text: error.slice(0, 160),
      });
    collect?.(route, result);
    if (shots) {
      const height = await page.evaluate(
        () => document.documentElement.scrollHeight,
      );
      await page.screenshot({
        path: join(shots, shotName(route, view)),
        fullPage: true,
        type: "jpeg",
        quality: 70,
        style: "[data-timing] { visibility: hidden; }",
        ...(engine.name !== "chromium" && height > shotLimit
          ? {
              clip: { x: 0, y: 0, width: view.width, height: shotLimit },
            }
          : {}),
      });
    }
    for (const check of ready
      ? [tabFaults, menuFaults, searchFaults, themeFaults, installFaults]
      : []) {
      await page.evaluate(closeOpenDialogs);
      for (const fault of await check(page)) record(route, fault);
    }
    await page.close();
  }
  await context.close();
}

export async function audit({
  dist,
  screenshots,
  executablePath,
  only = engines.map((engine) => engine.name),
  shard = { index: 1, count: 1 },
}) {
  const root = resolve(dist);
  const all = htmlFiles(root).sort();
  const files = all.filter(
    (_, position) => position % shard.count === shard.index - 1,
  );
  const routes = files.map((file) => routeOf(root, file));
  const faults = [];
  const record = (route, view, fault, engine) =>
    faults.push({
      route,
      engine: engine ?? "all",
      width: view ? view.width : "all",
      theme: view ? view.theme : "all",
      ...fault,
    });

  for (const [index, file] of files.entries()) {
    for (const nested of nestedInteractive(readFileSync(file, "utf8")))
      record(routes[index], undefined, { kind: "nested link", ...nested });
  }

  if (screenshots) mkdirSync(screenshots, { recursive: true });
  const server = await preview({
    configFile: false,
    appType: "mpa",
    logLevel: "silent",
    root,
    build: { outDir: "." },
    preview: { host: "127.0.0.1", port: 0 },
  });
  const origin = new URL(server.resolvedUrls?.local[0] ?? "").origin;
  const pagesById = new Map();
  const linksByRoute = new Map();
  try {
    for (const engine of engines.filter(({ name }) => only.includes(name))) {
      const browser = await engine.browserType.launch(
        engine.name === "chromium"
          ? { executablePath: executablePath ?? Launcher.getInstallations()[0] }
          : engine.name === "firefox"
            ? { firefoxUserPrefs: { "accessibility.tabfocus": 7 } }
            : {},
      );
      const shots = screenshots && join(screenshots, engine.name);
      if (shots) mkdirSync(shots, { recursive: true });
      try {
        await Promise.all(
          engine.views.map((view) =>
            auditView({
              engine,
              browser,
              view,
              routes,
              origin,
              shots,
              record: (route, fault) => record(route, view, fault, engine.name),
              collect:
                linksByRoute.size === 0 && view === engine.views[0]
                  ? (route, result) => {
                      pagesById.set(
                        fileOf(root, new URL(`${origin}${route}`).pathname),
                        new Set(result.ids),
                      );
                      linksByRoute.set(route, result.links);
                    }
                  : undefined,
            }),
          ),
        );
      } finally {
        await browser.close();
      }
    }
  } finally {
    await server.close();
  }

  for (const [route, links] of linksByRoute) {
    for (const link of links) {
      const url = new URL(link.href);
      if (url.origin !== origin) continue;
      const file = fileOf(root, url.pathname);
      if (!file) {
        record(route, undefined, {
          kind: "broken link",
          selector: link.selector,
          text: `${link.raw} ${link.text}`.trim(),
        });
        continue;
      }
      const id = decodeURIComponent(url.hash.slice(1));
      const ids = pagesById.get(file);
      if (id && id !== "top" && ids && !ids.has(id))
        record(route, undefined, {
          kind: "broken anchor",
          selector: link.selector,
          text: `${link.raw} ${link.text}`.trim(),
        });
    }
  }

  const unique = new Map();
  for (const fault of faults) {
    const line = `${fault.route} ${fault.engine} ${fault.width} ${fault.theme} ${fault.kind}: ${fault.selector}${fault.text ? ` "${fault.text}"` : ""}`;
    unique.set(line, { ...fault, line });
  }
  return {
    routes,
    total: all.length,
    faults: [...unique.values()].sort((a, b) => a.line.localeCompare(b.line)),
  };
}

if (import.meta.main) {
  const site = fileURLToPath(new URL("..", import.meta.url));
  const { values } = parseArgs({
    options: {
      dist: { type: "string", default: join(site, "dist") },
      screenshots: { type: "string" },
      engine: { type: "string", multiple: true },
      shard: { type: "string", default: "1/1" },
    },
  });
  const only = values.engine ?? engines.map((engine) => engine.name);
  const [index, count] = values.shard.split("/").map(Number);
  if (!(Number.isInteger(count) && count >= 1 && index >= 1 && index <= count))
    throw new Error(`--shard takes k/n with 1 <= k <= n, not ${values.shard}`);
  const { routes, total, faults } = await audit({
    dist: values.dist,
    screenshots: values.screenshots,
    only,
    shard: { index, count },
  });
  const lines = faults.map((fault) => fault.line);
  const kinds = Object.entries(
    Object.groupBy(faults, (fault) => fault.kind),
  ).map(([kind, list]) => `${list.length} ${kind}`);
  lines.push(
    `audit: ${routes.length} pages${count > 1 ? ` (shard ${index}/${count} of ${total})` : ""} in ${engines
      .filter(({ name }) => only.includes(name))
      .map(({ name, views: shown }) => `${name} at ${shown.length} views`)
      .join(
        ", ",
      )}, ${faults.length} faults${kinds.length ? ` (${kinds.join(", ")})` : ""}`,
  );
  process.stdout.write(`${lines.join("\n")}\n`);
  process.exitCode = faults.length > 0 ? 1 : 0;
}
