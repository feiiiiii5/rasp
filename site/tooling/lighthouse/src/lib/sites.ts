import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { builtRoutes } from "./shared.ts";

export interface Site {
  name: string;
  directory: string;
  domain: string;
}

export function validateRequestedRoutes(
  requested: readonly string[],
  available: readonly string[],
): void {
  const routes = new Set(available);
  const missing = [...new Set(requested)].filter((route) => !routes.has(route));
  if (missing.length > 0) {
    throw new Error(`Requested routes were not found: ${missing.join(", ")}`);
  }
}

export interface Shard {
  index: number;
  count: number;
}

export function shardRoutes(routes: readonly string[], shard: Shard): string[] {
  return [...new Set(routes)]
    .toSorted((a, b) => a.localeCompare(b))
    .filter((_, position) => position % shard.count === shard.index - 1);
}

export function discoverSites(filters: readonly string[]): Site[] {
  const domain = readFileSync(join("public", "CNAME"), "utf8").trim();
  const site = { name: "site", directory: ".", domain };
  return filters.length === 0 ||
    filters.includes(site.name) ||
    filters.includes(domain)
    ? [site]
    : [];
}

async function sitemapLocations(url: URL): Promise<URL[]> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`Could not fetch ${response.url}: HTTP ${response.status}`);
  }
  const text = await response.text();
  return [...text.matchAll(/<loc>\s*([^<\s]+)\s*<\/loc>/g)].map(
    ([, location]) => new URL(location ?? ""),
  );
}

export async function sitemapRoutes(origin: string): Promise<string[]> {
  const base = new URL(origin).origin;
  const index = await sitemapLocations(new URL("/sitemap-index.xml", origin));
  const children = await Promise.all(
    index.filter((url) => url.pathname.endsWith(".xml")).map(sitemapLocations),
  );
  return children
    .flat()
    .filter((url) => url.origin === base)
    .map((url) => url.pathname);
}

export function localRoutes(site: Site): string[] {
  if (!existsSync(join(site.directory, "dist/index.html"))) {
    throw new Error(
      `No build found for ${site.domain}. Run \`npm run build\` first, or pass --prod.`,
    );
  }
  return builtRoutes(join(site.directory, "dist"));
}
