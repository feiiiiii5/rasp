import sitemap from "@astrojs/sitemap";
import { defineConfig } from "astro/config";
import enhance from "./integrations/enhance.mjs";

export default defineConfig({
  site: "https://rasp.pulkit.page",
  trailingSlash: "always",
  redirects: { "/report/": "/benchmarks/" },
  build: { format: "directory", inlineStylesheets: "always" },
  vite: { build: { assetsInlineLimit: 8192 } },
  integrations: [
    sitemap({ filter: (page) => !page.includes("/404") }),
    enhance(),
  ],
});
