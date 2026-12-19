import type { Dirent } from "node:fs";
import { readdirSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

export const siteRoot = fileURLToPath(new URL("../../../../", import.meta.url));

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function walkFiles(root: string, skip: (entry: Dirent) => boolean): string[] {
  function walk(directory: string): string[] {
    return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
      if (skip(entry)) {
        return [];
      }
      const path = join(directory, entry.name);
      return entry.isDirectory() ? walk(path) : [path];
    });
  }
  return walk(root);
}

export function builtRoutes(root: string): string[] {
  return walkFiles(
    root,
    (entry) => entry.isDirectory() && entry.name === "_astro",
  )
    .map((file) => `/${relative(root, file).split(sep).join("/")}`)
    .filter((file) => file.endsWith("/index.html"))
    .map((file) => file.slice(0, -"index.html".length));
}
