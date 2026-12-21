import { readdir } from "node:fs/promises";
import { join, relative } from "node:path";
import * as prettier from "prettier";
import { ESLint } from "eslint";

const [tool, root, config] = process.argv.slice(2);
const skipped = new Set([".git", ".sl", ".svn", ".hg", ".jj", "node_modules"]);

async function* walk(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!skipped.has(entry.name)) yield* walk(path);
    } else if (entry.isFile()) {
      yield path;
    }
  }
}

const keep =
  tool === "prettier"
    ? async (path) => {
        const options = {
          ignorePath: [join(root, ".gitignore"), join(root, ".prettierignore")],
        };
        const config = await prettier.resolveConfig(path).catch(() => null);
        const info = await prettier
          .getFileInfo(path, {
            ...options,
            plugins: config?.plugins ?? [],
            resolveConfig: false,
          })
          .catch(() =>
            prettier.getFileInfo(path, { ...options, resolveConfig: false }),
          );
        return !info.ignored && info.inferredParser !== null;
      }
    : await (async () => {
        const eslint = new ESLint({ cwd: root, overrideConfigFile: config });
        return async (path) =>
          !(await eslint.isPathIgnored(path)) &&
          (await eslint.calculateConfigForFile(path)) !== undefined;
      })();

const files = [];
for await (const path of walk(root)) {
  if (await keep(path)) files.push(relative(root, path));
}
process.stdout.write(files.sort().join("\n") + (files.length ? "\n" : ""));
