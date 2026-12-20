import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
} from "node:fs";
import { availableParallelism } from "node:os";
import { dirname, join, sep } from "node:path";
import { parseArgs } from "node:util";
import pixelmatch from "pixelmatch";
import sharp from "sharp";

const imagePattern = /\.(jpe?g|png)$/i;
const gap = 16;

function listImages(root) {
  if (!root || !existsSync(root)) return new Map();
  return new Map(
    readdirSync(root, { recursive: true })
      .map(String)
      .filter((path) => imagePattern.test(path))
      .map((path) => [path.split(sep).join("/"), join(root, path)]),
  );
}

export function describeShot(path) {
  const parts = path.split("/");
  const file = parts.pop();
  const engine = parts.join("/") || "chromium";
  const match = file.match(/^(.*)-(\d+)-(dark|light)\.\w+$/);
  if (!match) return { path, engine, page: file, view: "" };
  const [, name, width, theme] = match;
  const page =
    name === "home"
      ? "/"
      : `/${name.replaceAll("_", "/")}${name.endsWith(".html") ? "" : "/"}`;
  return { path, engine, page, view: `${width} ${theme}` };
}

async function decode(file) {
  const { data, info } = await sharp(file)
    .ensureAlpha()
    .raw()
    .toBuffer({ resolveWithObject: true });
  return { data, width: info.width, height: info.height };
}

async function cropTop(image, width, height) {
  if (image.width === width && image.height === height) return image.data;
  if (image.width === width) return image.data.subarray(0, width * height * 4);
  return sharp(image.data, {
    raw: { width: image.width, height: image.height, channels: 4 },
  })
    .extract({ left: 0, top: 0, width, height })
    .raw()
    .toBuffer();
}

async function compare(baseFile, headFile, threshold) {
  const [baseBytes, headBytes] = [
    readFileSync(baseFile),
    readFileSync(headFile),
  ];
  if (baseBytes.equals(headBytes)) return null;
  const [base, head] = await Promise.all([
    decode(baseBytes),
    decode(headBytes),
  ]);
  const width = Math.min(base.width, head.width);
  const height = Math.min(base.height, head.height);
  const [a, b] = await Promise.all([
    cropTop(base, width, height),
    cropTop(head, width, height),
  ]);
  const diff = Buffer.alloc(width * height * 4);
  const changed = pixelmatch(a, b, diff, width, height, {
    threshold,
    includeAA: false,
    alpha: 0.15,
  });
  const resized = base.width !== head.width || base.height !== head.height;
  if (changed === 0 && !resized) return null;
  return {
    base,
    head,
    diff: { data: diff, width, height },
    changed,
    share: changed / (width * height),
    resized,
  };
}

async function sideBySide(file, images) {
  const width =
    images.reduce((sum, image) => sum + image.width, 0) +
    gap * (images.length - 1);
  const height = Math.max(...images.map((image) => image.height));
  let left = 0;
  const layers = images.map((image) => {
    const layer = {
      input: image.data,
      raw: { width: image.width, height: image.height, channels: 4 },
      left,
      top: 0,
    };
    left += image.width + gap;
    return layer;
  });
  mkdirSync(dirname(file), { recursive: true });
  await sharp({
    create: {
      width,
      height,
      channels: 4,
      background: { r: 255, g: 0, b: 255, alpha: 1 },
    },
    limitInputPixels: false,
  })
    .composite(layers)
    .jpeg({ quality: 70 })
    .toFile(file);
}

async function pool(items, size, work) {
  const results = [];
  let next = 0;
  const run = async () => {
    while (next < items.length) {
      const index = next;
      next += 1;
      results[index] = await work(items[index]);
    }
  };
  await Promise.all(Array.from({ length: size }, run));
  return results;
}

export async function visualDiff({ base, head, out, threshold = 0.1 }) {
  const baseImages = listImages(base);
  const headImages = listImages(head);
  const paths = [
    ...new Set([...baseImages.keys(), ...headImages.keys()]),
  ].sort();
  const entries = await pool(paths, availableParallelism(), async (path) => {
    const shot = describeShot(path);
    const baseFile = baseImages.get(path);
    const headFile = headImages.get(path);
    if (!baseFile) return { ...shot, kind: "added" };
    if (!headFile) return { ...shot, kind: "removed" };
    const result = await compare(baseFile, headFile, threshold);
    if (!result) return null;
    if (out)
      await sideBySide(join(out, path.replace(imagePattern, ".jpg")), [
        result.base,
        result.head,
        result.diff,
      ]);
    return {
      ...shot,
      kind: result.base.height !== result.head.height ? "height" : "pixels",
      share: result.share,
      changed: result.changed,
      baseHeight: result.base.height,
      headHeight: result.head.height,
      resized: result.resized,
    };
  });
  const changes = entries.filter(Boolean).toSorted(bySize);
  return { compared: paths.length, changes };
}

function size(change) {
  if (change.kind === "added" || change.kind === "removed") return 2;
  if (change.kind === "height")
    return (
      1 +
      Math.abs(change.headHeight - change.baseHeight) /
        Math.max(change.headHeight, change.baseHeight)
    );
  return change.share;
}

function bySize(a, b) {
  return size(b) - size(a) || a.path.localeCompare(b.path);
}

function percent(share) {
  if (share === 0) return "0%";
  if (share < 0.0001) return "<0.01%";
  return `${(share * 100).toFixed(2)}%`;
}

export function describeChange(change) {
  if (change.kind === "added") return "only in this pull request";
  if (change.kind === "removed") return "only on main";
  if (change.kind === "height") {
    const delta = change.headHeight - change.baseHeight;
    return `height ${change.baseHeight} to ${change.headHeight} px (${delta > 0 ? "+" : ""}${delta}), ${percent(change.share)} of the shared height differs`;
  }
  return `${percent(change.share)} of pixels`;
}

export function summary({ compared, changes }, { baseLabel = "main" } = {}) {
  const lines = ["## Visual diff against main", ""];
  if (compared === 0) {
    lines.push("No screenshots to compare.");
    return `${lines.join("\n")}\n`;
  }
  lines.push(
    changes.length === 0
      ? `All ${compared} screenshots match ${baseLabel}.`
      : `${changes.length} of ${compared} screenshots differ from ${baseLabel}. Main, this pull request and the diff sit side by side in the visual-diff artifact.`,
  );
  if (changes.length > 0) {
    lines.push(
      "",
      "| page | engine | view | change |",
      "| --- | --- | --- | --- |",
    );
    for (const change of changes)
      lines.push(
        `| ${change.page} | ${change.engine} | ${change.view} | ${describeChange(change)} |`,
      );
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const { values } = parseArgs({
    options: {
      base: { type: "string" },
      head: { type: "string" },
      out: { type: "string" },
      summary: { type: "string" },
      "base-label": { type: "string" },
      threshold: { type: "string" },
    },
  });
  try {
    const started = performance.now();
    const result = await visualDiff({
      base: values.base,
      head: values.head,
      out: values.out,
      threshold: values.threshold ? Number(values.threshold) : undefined,
    });
    const text = summary(result, { baseLabel: values["base-label"] });
    if (values.summary) appendFileSync(values.summary, text);
    process.stdout.write(
      `${text}\nvisual diff: ${result.changes.length} of ${result.compared} screenshots differ, ${((performance.now() - started) / 1000).toFixed(1)} s\n`,
    );
  } catch (error) {
    process.stdout.write(`visual diff could not run: ${error.message}\n`);
  }
}
