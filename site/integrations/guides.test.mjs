import { beforeAll, describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { parse } from "node-html-parser";
import { blocks } from "../src/data/markup.ts";
import { enhance } from "./enhance.mjs";
import { loadHighlighter } from "./highlight.mjs";

beforeAll(loadHighlighter);

const guidesDir = new URL("../src/data/guides/", import.meta.url);
const examplesDir = new URL("../../tests/fixtures/docs/", import.meta.url);

const reference = JSON.parse(
  readFileSync(
    new URL("../src/generated/reference.json", import.meta.url),
    "utf8",
  ),
);
const subcommands = new Map(
  reference.commands.map((command) => [
    command.name,
    new Set(
      (command.subcommands ?? []).map((sub) =>
        (typeof sub === "string" ? sub : sub.name).split(" ").at(-1),
      ),
    ),
  ]),
);

const typed = new Set([
  "rasp",
  "git",
  "npm",
  "npx",
  "pnpm",
  "yarn",
  "bun",
  "bunx",
  "cargo",
  "brew",
  "pipx",
  "uvx",
  "uv",
  "pip",
  "curl",
  "irm",
  "docker",
  "gh",
  "node",
  "python",
  "python3",
  "cd",
  "mkdir",
  "cat",
  "echo",
  "printf",
  "export",
  "ls",
  "cp",
  "mv",
  "rm",
  "touch",
  "chmod",
  "sh",
  "bash",
  "jq",
  "claude",
  "codex",
  "hyperfine",
  "time",
  "du",
  "source",
]);

const cargoCommands = new Set(["build", "install", "binstall", "run", "test"]);

function typedCommand(line) {
  const command = line
    .trim()
    .replace(/^! /, "")
    .replace(/^(?:[A-Z][A-Z0-9_]*=\S*\s+)+/, "");
  if (/\s{2,}/.test(command)) return false;
  const words = command.split(" ");
  const [first, second, third] = words;
  if (!typed.has(first)) return false;
  if (first === "cargo") return cargoCommands.has(second);
  if (first !== "rasp" || second === undefined || second.startsWith("-"))
    return true;
  const children = subcommands.get(second);
  if (children)
    return (
      children.size === 0 ||
      third === undefined ||
      third.startsWith("-") ||
      /^(?:\d?>>?|\||&&|;)/.test(third) ||
      children.has(third)
    );
  return words.slice(1).every((word) => /^[\w./*@~-]+$/.test(word));
}

const guides = readdirSync(guidesDir)
  .filter((name) => name.endsWith(".ts"))
  .sort();

const examples = new Set(
  readdirSync(examplesDir).map((name) =>
    readFileSync(new URL(`${name}/output.txt`, examplesDir), "utf8").replace(
      /\n+$/,
      "",
    ),
  ),
);

const page = (body) =>
  `<html><body><nav data-toc></nav><article class="prose">${body}</article></body></html>`;

async function rendered(name) {
  const guide = (await import(new URL(name, guidesDir).href)).default;
  return guide.sections.map((section) => ({
    section: section.title,
    root: parse(enhance(page(blocks(section.blocks))), {
      blockTextElements: { script: true, style: true },
    }),
    codes: section.blocks
      .filter((block) => typeof block === "object" && "code" in block)
      .map((block) => block.code.replace(/\n+$/, "")),
  }));
}

const commandLines = (pre) =>
  pre
    .querySelectorAll(".line.cmd")
    .filter((line) => line.querySelector(".prompt"))
    .map((line) => line.text.replace(/^\$ /, ""));

describe("command guides", () => {
  for (const name of guides) {
    test(`${name}: every line drawn as a command is one a user types`, async () => {
      const wrong = [];
      for (const { section, root } of await rendered(name)) {
        for (const pre of root.querySelectorAll("pre.term")) {
          for (const line of commandLines(pre)) {
            if (!typedCommand(line)) wrong.push(`${section}: ${line}`);
          }
        }
      }
      expect(wrong).toEqual([]);
    });

    test(`${name}: example output renders as Output or a session`, async () => {
      const wrong = [];
      for (const { section, root, codes } of await rendered(name)) {
        const outputs = codes.filter((code) => examples.has(code));
        for (const code of outputs) {
          const session = code
            .split("\n")
            .some((line) => line.startsWith("$ "));
          const pre = root
            .querySelectorAll("pre")
            .find((candidate) =>
              candidate.text.includes(code.split("\n").at(-1).trim()),
            );
          const kind = pre?.classList.contains("term")
            ? "term"
            : pre?.classList.contains("plain")
              ? "plain"
              : "missing";
          if (kind !== (session ? "term" : "plain"))
            wrong.push(`${section}: ${code.split("\n")[0]} rendered ${kind}`);
        }
      }
      expect(wrong).toEqual([]);
    });
  }
});
