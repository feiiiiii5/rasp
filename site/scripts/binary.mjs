import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../..", import.meta.url));

export function findBinary() {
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
