import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const site = fileURLToPath(new URL("..", import.meta.url));
const repo = resolve(site, "..");
const generated = resolve(site, "src/generated");
const publicDir = resolve(site, "public");

function findBinary() {
  const explicit = process.env.RASP_BIN;
  if (explicit) {
    const path = resolve(explicit);
    if (!existsSync(path)) {
      console.error(`RASP_BIN points at ${path}, which does not exist`);
      process.exit(1);
    }
    return path;
  }
  const found = [
    resolve(repo, "target/release/rasp"),
    resolve(repo, "target/debug/rasp"),
  ].find(existsSync);
  if (!found) {
    console.error(
      "No rasp binary found. Run `cargo build` in the repo root or set RASP_BIN.",
    );
    process.exit(1);
  }
  return found;
}

const binary = findBinary();
const text = (args, options = {}) =>
  execFileSync(binary, args, { encoding: "utf8", ...options });

const styles = {
  1: "b",
  2: "d",
  4: "u",
  31: "red",
  32: "green",
  33: "yellow",
  36: "cyan",
};

function ansiToSegments(output) {
  return output
    .replace(/\n+$/, "")
    .split("\n")
    .map((line) => {
      const segments = [];
      let active = [];
      for (const part of line.split(/(\x1b\[[0-9;]*m)/)) {
        const code = part.match(/^\x1b\[([0-9;]*)m$/);
        if (code) {
          for (const value of code[1].split(";").map(Number)) {
            if (value === 0) active = [];
            else if (styles[value]) active = [...active, styles[value]];
          }
        } else if (part) {
          segments.push({ text: part, classes: [...new Set(active)] });
        }
      }
      return segments;
    });
}

function recordDemo() {
  const dir = mkdtempSync(join(tmpdir(), "rasp-demo-"));
  const write = (path, content) => {
    mkdirSync(resolve(dir, path, ".."), { recursive: true });
    writeFileSync(resolve(dir, path), content);
  };
  write("README.md", "# shop\n\nA tiny storefront.\n");
  write(
    "src/greet.ts",
    // rasp-ignore-next-line debug-leftovers
    'export function greet(name: string) {\n  console.log("hi", name);\n  return `Hello, ${name}`;\n}\n',
  );
  write(
    "src/cart.py",
    "def total(items):\n    breakpoint()\n    return sum(items)   \n",
  );
  write("config/app.json", '{\n  "name": "shop",\n  "private": true,\n}\n');
  write(
    "Cargo.toml",
    '[package]\nname = "shop"\nversion = "0.1.0"\nedition = "2024"',
  );
  const env = { ...process.env, CLICOLOR_FORCE: "1", FORCE_COLOR: "1" };
  delete env.GITHUB_ACTIONS;
  const run = (args) => {
    const result = spawnSync(binary, args, { cwd: dir, env, encoding: "utf8" });
    return {
      command: ["rasp", ...args].join(" "),
      lines: ansiToSegments(result.stdout + result.stderr),
      exit: result.status,
    };
  };
  const steps = [run([]), run(["--fix"])];
  rmSync(dir, { recursive: true, force: true });
  return steps;
}

function mcpTools() {
  const input = [
    { jsonrpc: "2.0", id: 1, method: "initialize", params: {} },
    { jsonrpc: "2.0", id: 2, method: "tools/list" },
  ]
    .map((message) => JSON.stringify(message))
    .join("\n");
  const lines = text(["mcp"], { input })
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line));
  return lines
    .find((line) => line.id === 2)
    .result.tools.map(({ name, title, description, inputSchema }) => ({
      name,
      title,
      description,
      inputSchema,
    }));
}

function recordInit() {
  const dir = mkdtempSync(join(tmpdir(), "rasp-init-"));
  execFileSync("git", ["init", "-q"], { cwd: dir });
  const output = execFileSync(binary, ["init", "--agents"], {
    cwd: dir,
    encoding: "utf8",
  }).trim();
  const read = (path) =>
    existsSync(resolve(dir, path))
      ? readFileSync(resolve(dir, path), "utf8").trim()
      : null;
  const files = {
    output,
    settings: read(".claude/settings.json"),
    mcp: read(".mcp.json"),
    config: read("rasp.toml"),
  };
  rmSync(dir, { recursive: true, force: true });
  return files;
}

function listedCommands(help) {
  const lines = help.split("\n");
  const start = lines.findIndex((line) => line.trim() === "Commands:");
  if (start === -1) return [];
  const listed = [];
  for (const line of lines.slice(start + 1)) {
    if (/^\S/.test(line)) break;
    const match = line.match(/^  ([a-z][a-z0-9-]*)\s+(.*)$/);
    if (match) {
      listed.push({ name: match[1], summary: match[2].trim() });
    } else if (listed.length > 0 && line.trim()) {
      listed.at(-1).summary += ` ${line.trim()}`;
    }
  }
  return listed.filter((entry) => entry.name !== "help");
}

function describe(path, listedSummary) {
  const help = text([...path, "--help"]).trim();
  return {
    name: path.join(" "),
    summary: listedSummary ?? help.split("\n")[0],
    help,
    subcommands: listedCommands(help).map((entry) =>
      describe([...path, entry.name], entry.summary),
    ),
  };
}

const globalHelp = text(["--help"]).trim();
const rules = JSON.parse(text(["rules", "--json"])).map((rule) => ({
  ...rule,
  explain: text(["explain", rule.id]).trim(),
}));
const broken = rules.filter(
  (rule) =>
    typeof rule.id !== "string" ||
    typeof rule.summary !== "string" ||
    typeof rule.fixable !== "boolean",
);
if (broken.length > 0) {
  console.error(
    `rasp rules --json is missing fields the site needs for ${broken.length} rules`,
  );
  process.exit(1);
}

const reference = {
  version: text(["--version"]).trim().split(" ").pop(),
  help: globalHelp,
  commands: listedCommands(globalHelp).map((entry) =>
    describe([entry.name], entry.summary),
  ),
  rules,
  rulesTable: text(["rules"]).trim(),
  mcpTools: mcpTools(),
  demo: recordDemo(),
  init: recordInit(),
};

rmSync(generated, { recursive: true, force: true });
mkdirSync(generated, { recursive: true });
writeFileSync(
  resolve(generated, "reference.json"),
  JSON.stringify(reference, null, 2),
);
for (const name of ["install.sh", "install.ps1"]) {
  copyFileSync(resolve(repo, name), resolve(publicDir, name));
}
process.stdout.write(
  `reference for rasp ${reference.version}: ${rules.length} rules, ${reference.commands.length} commands, generated by ${binary}\n`,
);
