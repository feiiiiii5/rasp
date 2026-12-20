import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import sharp from "sharp";
import {
  describeChange,
  describeShot,
  summary,
  visualDiff,
} from "./visual-diff.mjs";

const width = 400;

function page(height, { square, noise } = {}) {
  const data = Buffer.alloc(width * height * 3, 255);
  for (let y = 0; y < height; y += 1)
    for (let x = 0; x < width; x += 1) {
      const index = (y * width + x) * 3;
      const ink = y % 40 < 12 && x > 20 && x < 20 + ((y * 7) % 300) + 60;
      const value = ink ? 60 : 255;
      const jitter = noise ? ((x * 31 + y * 17) % 7) - 3 : 0;
      const inSquare =
        square &&
        x >= square.x &&
        x < square.x + square.size &&
        y >= square.y &&
        y < square.y + square.size;
      data[index] = inSquare ? 220 : Math.max(0, Math.min(255, value + jitter));
      data[index + 1] = inSquare
        ? 30
        : Math.max(0, Math.min(255, value + jitter));
      data[index + 2] = inSquare
        ? 30
        : Math.max(0, Math.min(255, value + jitter));
    }
  return data;
}

async function write(file, height, options) {
  mkdirSync(dirname(file), { recursive: true });
  await sharp(page(height, options), { raw: { width, height, channels: 3 } })
    .png()
    .toFile(file);
}

let root;
let result;

beforeAll(async () => {
  root = mkdtempSync(join(tmpdir(), "rasp-visual-diff-"));
  const base = join(root, "base");
  const head = join(root, "head");
  await write(join(base, "chromium/home-390-light.png"), 600);
  await write(join(head, "chromium/home-390-light.png"), 600);
  await write(join(base, "chromium/docs-390-light.png"), 600);
  await write(join(head, "chromium/docs-390-light.png"), 600, { noise: true });
  await write(join(base, "webkit/docs_commands_check-1440-dark.png"), 600);
  await write(join(head, "webkit/docs_commands_check-1440-dark.png"), 600, {
    square: { x: 100, y: 200, size: 40 },
  });
  await write(join(base, "firefox/docs_ci-390-light.png"), 600);
  await write(join(head, "firefox/docs_ci-390-light.png"), 700);
  await write(join(base, "chromium/docs_old-390-light.png"), 600);
  await write(join(head, "chromium/docs_new-390-light.png"), 600);
  result = await visualDiff({ base, head, out: join(root, "out") });
}, 60_000);

afterAll(() => rmSync(root, { recursive: true, force: true }));

describe("visual diff", () => {
  test("compares every screenshot on either side", () => {
    expect(result.compared).toBe(6);
  });

  test("leaves identical pages and faint colour noise out", () => {
    const paths = result.changes.map((change) => change.path);
    expect(paths).not.toContain("chromium/home-390-light.png");
    expect(paths).not.toContain("chromium/docs-390-light.png");
  });

  test("measures one changed region as a share of the page", () => {
    const change = result.changes.find(
      (entry) => entry.path === "webkit/docs_commands_check-1440-dark.png",
    );
    expect(change.kind).toBe("pixels");
    expect(change.changed).toBeGreaterThan(1500);
    expect(change.changed).toBeLessThanOrEqual(1600);
    expect(describeChange(change)).toBe("0.67% of pixels");
  });

  test("reports a page that got longer as a height change, not a full diff", () => {
    const change = result.changes.find(
      (entry) => entry.path === "firefox/docs_ci-390-light.png",
    );
    expect(change.kind).toBe("height");
    expect(change.share).toBe(0);
    expect(describeChange(change)).toBe(
      "height 600 to 700 px (+100), 0% of the shared height differs",
    );
  });

  test("reports pages that exist on one side only", () => {
    const kinds = Object.fromEntries(
      result.changes.map((change) => [change.path, change.kind]),
    );
    expect(kinds["chromium/docs_new-390-light.png"]).toBe("added");
    expect(kinds["chromium/docs_old-390-light.png"]).toBe("removed");
  });

  test("sorts by size of change", () => {
    expect(result.changes.map((change) => change.kind)).toEqual([
      "added",
      "removed",
      "height",
      "pixels",
    ]);
  });

  test("puts main, the pull request and the diff side by side for each changed pair", async () => {
    const file = join(root, "out/webkit/docs_commands_check-1440-dark.jpg");
    const meta = await sharp(file).metadata();
    expect(meta.width).toBe(width * 3 + 32);
    expect(meta.height).toBe(600);
    const taller = await sharp(
      join(root, "out/firefox/docs_ci-390-light.jpg"),
    ).metadata();
    expect(taller.height).toBe(700);
    expect(existsSync(join(root, "out/chromium/home-390-light.jpg"))).toBe(
      false,
    );
  });

  test("names the page, engine and view of each screenshot", () => {
    expect(describeShot("webkit/docs_commands_check-390-light.jpg")).toEqual({
      path: "webkit/docs_commands_check-390-light.jpg",
      engine: "webkit",
      page: "/docs/commands/check/",
      view: "390 light",
    });
    expect(describeShot("chromium/home-1440-dark.jpg").page).toBe("/");
    expect(describeShot("firefox/404.html-390-light.jpg").page).toBe(
      "/404.html",
    );
  });

  test("writes a summary that lists only the changed pages", () => {
    const text = summary(result);
    expect(text).toContain("4 of 6 screenshots differ from main");
    expect(text).toContain(
      "| /docs/commands/check/ | webkit | 1440 dark | 0.67% of pixels |",
    );
    expect(text).not.toContain("| / |");
    expect(summary({ compared: 3, changes: [] })).toContain(
      "All 3 screenshots match main.",
    );
  });
});
