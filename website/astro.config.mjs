import { defineConfig } from "astro/config";
import mdx from "@astrojs/mdx";
import sitemap from "@astrojs/sitemap";
import { byoLanguage, byoTheme } from "./src/lib/highlight.mjs";

// Where the site will be. Both can be set when it is built, such as for a preview in a folder.
export default defineConfig({
  site: process.env.SITE_URL || "https://byo-os.org",
  base: process.env.SITE_BASE || "/",
  trailingSlash: "always",
  integrations: [mdx(), sitemap()],
  markdown: { shikiConfig: { langs: [byoLanguage], theme: byoTheme, wrap: false } },
});
