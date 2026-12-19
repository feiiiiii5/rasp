#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const PRETTIER = "3.10.3";
const BIOME = "2.6.11";
const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, index, all) => {
    if (arg.startsWith("--"))
      pairs.push([
        arg.slice(2),
        all[index + 1]?.startsWith("--") ? "true" : (all[index + 1] ?? "true"),
      ]);
    return pairs;
  }, []),
);
const work = resolve(args.work ?? join(repo, "target", "fmt-parity"));
const prettierSrc = resolve(args["prettier-src"] ?? join(work, "prettier"));
const rasp = resolve(args.rasp ?? join(repo, "target", "release", "rasp"));
const candidate =
  args.candidate ??
  `${JSON.stringify(rasp)} fmt --log-level=silent {flags} {dir}`;
const out = args.out;
const limit = Number(args.limit ?? Infinity);

const languages = {
  javascript: { dirs: ["js", "jsx"], exts: ["js", "jsx", "mjs", "cjs"] },
  typescript: { dirs: ["typescript"], exts: ["ts", "tsx", "mts", "cts"] },
  css: { dirs: ["css"], exts: ["css"] },
  scss: { dirs: ["scss"], exts: ["scss"] },
  less: { dirs: ["less"], exts: ["less"] },
  json: { dirs: ["json"], exts: ["json"] },
  markdown: { dirs: ["markdown"], exts: ["md"] },
  yaml: { dirs: ["yaml"], exts: ["yml", "yaml"] },
  html: { dirs: ["html"], exts: ["html"] },
  vue: { dirs: ["vue"], exts: ["vue"] },
  graphql: { dirs: ["graphql"], exts: ["graphql", "gql"] },
};
const biomeLanguages = new Set(["javascript", "typescript", "json", "css"]);

function walk(dir, found = []) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (name === "__snapshots__" || name === "node_modules") continue;
    if (statSync(path).isDirectory()) walk(path, found);
    else found.push(path);
  }
  return found;
}

function ensureTools() {
  const tools = join(work, "tools");
  if (!existsSync(join(tools, "node_modules", "prettier"))) {
    mkdirSync(tools, { recursive: true });
    writeFileSync(join(tools, "package.json"), "{}");
    execFileSync(
      "npm",
      [
        "install",
        "--silent",
        `prettier@${PRETTIER}`,
        `@biomejs/biome@${BIOME}`,
      ],
      { cwd: tools, stdio: "inherit" },
    );
  }
  if (!existsSync(join(prettierSrc, "tests", "format"))) {
    execFileSync(
      "git",
      [
        "clone",
        "--quiet",
        "--depth",
        "1",
        "--branch",
        PRETTIER,
        "https://github.com/prettier/prettier.git",
        prettierSrc,
      ],
      { stdio: "inherit" },
    );
  }
  return tools;
}

function corpus() {
  const files = [];
  for (const [language, { dirs, exts }] of Object.entries(languages)) {
    let count = 0;
    for (const dir of dirs) {
      const root = join(prettierSrc, "tests", "format", dir);
      for (const path of walk(root)) {
        const ext = path.split(".").pop();
        if (
          !exts.includes(ext) ||
          /format\.test\.js$|jsfmt\.spec\.js$/.test(path)
        )
          continue;
        const text = readFileSync(path, "utf8");
        if (/@flow|flow-typed|\/flow\//.test(path + text.slice(0, 200)))
          continue;
        if (count++ >= limit) break;
        files.push({
          language,
          source: "prettier",
          rel: join(language, dir, relative(root, path)),
          text,
        });
      }
    }
  }
  const fixtures = join(repo, "tests", "fixtures", "fmt-parity");
  if (existsSync(fixtures)) {
    for (const path of walk(fixtures)) {
      const ext = path.split(".").pop();
      const language = Object.entries(languages).find(([, spec]) =>
        spec.exts.includes(ext),
      )?.[0];
      if (language)
        files.push({
          language,
          source: "fixtures",
          rel: join(language, "fixtures", relative(fixtures, path)),
          text: readFileSync(path, "utf8"),
        });
    }
  }
  return files;
}

function runCandidate(dir, flags) {
  const command = candidate
    .replace("{flags}", flags)
    .replace("{dir}", JSON.stringify(dir));
  const started = process.hrtime.bigint();
  spawnSync(command, { shell: true, stdio: "ignore" });
  return Number(process.hrtime.bigint() - started) / 1e6;
}

function materialize(dir, files, pick) {
  rmSync(dir, { recursive: true, force: true });
  for (const file of files) {
    const path = join(dir, file.rel);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, pick(file));
  }
}

function score(files, expectedOf, dir) {
  const table = {};
  const mismatches = [];
  for (const file of files) {
    const expected = expectedOf(file);
    if (expected === undefined) continue;
    const row = (table[file.language] ??= { files: 0, matched: 0 });
    row.files++;
    const actual = readFileSync(join(dir, file.rel), "utf8");
    if (actual === expected) row.matched++;
    else mismatches.push(file.rel);
  }
  for (const row of Object.values(table))
    row.percent = Math.round((row.matched / row.files) * 1000) / 10;
  return { table, mismatches };
}

async function prettierParity(tools, files) {
  const require = createRequire(join(tools, "package.json"));
  const loaded = await import(require.resolve("prettier"));
  const prettier = loaded.format ? loaded : loaded.default;
  for (const file of files) {
    try {
      file.prettier = await prettier.format(file.text, { filepath: file.rel });
    } catch {
      file.prettier = undefined;
    }
  }
  const dir = join(work, "candidate-prettier");
  const kept = files.filter((file) => file.prettier !== undefined);
  materialize(dir, kept, (file) => file.text);
  const ms = runCandidate(dir, "--no-config");
  return { ms, ...score(kept, (file) => file.prettier, dir) };
}

function biomeParity(tools, files) {
  const config = JSON.stringify({
    formatter: { enabled: true },
    linter: { enabled: false },
    assist: { enabled: false },
    css: { formatter: { enabled: true } },
    files: { maxSize: 10485760 },
  });
  const kept = files.filter(
    (file) => biomeLanguages.has(file.language) && file.prettier !== undefined,
  );
  const expectedDir = join(work, "expected-biome");
  materialize(expectedDir, kept, (file) => file.text);
  writeFileSync(join(expectedDir, "biome.json"), config);
  spawnSync(
    join(tools, "node_modules", ".bin", "biome"),
    ["format", "--write", "--max-diagnostics=0", "."],
    { cwd: expectedDir, stdio: "ignore" },
  );
  for (const file of kept) {
    const after = readFileSync(join(expectedDir, file.rel), "utf8");
    file.biome =
      after === file.text ? checkedByBiome(tools, expectedDir, file) : after;
  }
  const dir = join(work, "candidate-biome");
  const formatted = kept.filter((file) => file.biome !== undefined);
  materialize(dir, formatted, (file) => file.text);
  writeFileSync(join(dir, "biome.json"), config);
  const ms = runCandidate(dir, "");
  return { ms, ...score(formatted, (file) => file.biome, dir) };
}

function checkedByBiome(tools, dir, file) {
  const result = spawnSync(
    join(tools, "node_modules", ".bin", "biome"),
    ["format", file.rel],
    { cwd: dir, encoding: "utf8" },
  );
  return result.status === 0 ? file.text : undefined;
}

const print = (line) => process.stdout.write(`${line}\n`);

const tools = ensureTools();
const files = corpus();
const prettierResult = await prettierParity(tools, files);
const biomeResult = args["skip-biome"] ? undefined : biomeParity(tools, files);
const report = {
  prettier: PRETTIER,
  biome: BIOME,
  corpus: "prettier tests/format plus tests/fixtures/fmt-parity",
  againstPrettier: prettierResult.table,
  againstBiome: biomeResult?.table,
};
print("language     files  matched  percent   (vs prettier)");
for (const [language, row] of Object.entries(prettierResult.table)) {
  print(
    `${language.padEnd(12)} ${String(row.files).padStart(5)}  ${String(row.matched).padStart(7)}  ${String(row.percent).padStart(6)}%`,
  );
}
if (biomeResult) {
  print("language     files  matched  percent   (vs biome)");
  for (const [language, row] of Object.entries(biomeResult.table)) {
    print(
      `${language.padEnd(12)} ${String(row.files).padStart(5)}  ${String(row.matched).padStart(7)}  ${String(row.percent).padStart(6)}%`,
    );
  }
}
writeFileSync(
  join(work, "mismatches.txt"),
  [
    ...prettierResult.mismatches.map((m) => `prettier ${m}`),
    ...(biomeResult?.mismatches ?? []).map((m) => `biome ${m}`),
  ].join("\n"),
);
if (out) writeFileSync(out, `${JSON.stringify(report, null, 2)}\n`);
