import { readFile } from "node:fs/promises";
import { join, dirname, normalize } from "node:path";
import { defineCollection, z } from "astro:content";
import { glob, type Loader } from "astro/loaders";
import { manuals, pages, places } from "./lib/library.mjs";

const root = join(process.cwd(), "..");
const source = "https://github.com/byo-os/byo-os/blob/main/";
const base = (process.env.SITE_BASE || "").replace(/\/$/, "");

/** Links of files to each other, as links of the website. What isn't on it is on GitHub. */
function link(from: string, target: string): string | undefined {
  const [path, anchor] = target.split("#");
  const end = anchor ? `#${anchor}` : "";
  if (/^(https?|mailto):/.test(target)) return target;
  if (target.startsWith("/")) return base + target;
  if (target.startsWith("help:")) {
    const name = path.slice(5);
    const file = [`apps/${name}/HELP.md`, `apps/help/pages/${name}.md`].find((f) => places.has(f));
    return file && base + places.get(file) + end;
  }
  // Pages of Settings, and manual pages, which there is nothing for here
  if (/^[a-z-]+:/.test(target)) return undefined;
  if (!path) return target;
  const file = normalize(join(dirname(from), path)).replace(/\/$/, "");
  return places.has(file) ? base + places.get(file) + end : source + file + end;
}

function prepare(file: string, text: string) {
  const meta: Record<string, string> = {};
  text = text.replace(/^---\n([\s\S]*?)\n---\n/, (_, head) => {
    for (const line of head.split("\n")) {
      const at = line.indexOf(":");
      if (at > 0) meta[line.slice(0, at).trim()] = line.slice(at + 1).trim().replace(/^"(.*)"$/, "$1");
    }
    return "";
  });
  // The first line of pages of Help, which says what they are about
  text = text.replace(/^<!--.*?-->\n/, "");
  const title = text.match(/^# (.+)$/m)?.[1].replace(/`/g, "");
  text = text.replace(/^# .+\n/m, "");
  // Not in code, which has things such as `[x](y)` only by chance
  text = text.split(/(^```[\s\S]*?^```)/m).map((part, i) => i % 2 ? part : part.replace(
    /(!?)\[((?:[^\[\]]|\[[^\]]*\])*)\]\(([^()\s]+(?:\([^()]*\))?)\)/g,
    (whole, image, label, target) => {
      if (image) return whole;
      const found = link(file, target);
      return found ? `[${label}](${found})` : `**${label}**`;
    },
  )).join("");
  // Code without a language is nearly always our protocol.
  let inside = false;
  text = text.split("\n").map((line) => {
    if (!line.startsWith("```")) return line;
    inside = !inside;
    return inside && line === "```" ? "```byo" : line;
  }).join("\n");
  const first = text.trim().split(/\n\s*\n/).find((p) => /^[A-Za-z“`[]/.test(p)) ?? "";
  const plain = first.replace(/\s+/g, " ").replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/[`*]/g, "");
  return { title: meta.title || title || file, text, description: meta.description || (plain.length > 180 ? plain.slice(0, 177) + "…" : plain) };
}

/** The icon and the short description of an app, for its page */
async function about(file: string) {
  const folder = file.match(/^apps\/([^/]+)\/HELP\.md$/)?.[1];
  const said = folder && await readFile(join(root, `apps/${folder}/app.toml`), "utf8").catch(() => "");
  return said ? { folder: folder!, comment: said.match(/^comment = "(.*)"$/m)?.[1] ?? "" } : undefined;
}

const library: Loader = {
  name: "library",
  async load({ store, renderMarkdown, watcher, logger }) {
    const one = async (manual: string, page: ReturnType<typeof pages>[number]) => {
      const { title, text, description } = prepare(page.file, await readFile(join(root, page.file), "utf8"));
      const id = `${manual}/${page.path}`;
      store.set({
        id,
        data: { manual, path: page.path, file: page.file, section: page.section, title: page.title || title, description, app: await about(page.file) },
        body: text,
        rendered: await renderMarkdown(text),
      });
    };
    store.clear();
    for (const manual of Object.keys(manuals)) {
      for (const page of pages(manual)) await one(manual, page);
    }
    logger.info(`${store.keys().length} pages`);
    watcher?.add(pages("docs").concat(pages("developers")).map((p) => join(root, p.file)));
    watcher?.on("change", async (changed) => {
      for (const manual of Object.keys(manuals)) {
        const page = pages(manual).find((p) => join(root, p.file) === changed);
        if (page) await one(manual, page);
      }
    });
  },
  schema: z.object({
    manual: z.string(), path: z.string(), file: z.string(), section: z.string(), title: z.string(), description: z.string(),
    app: z.object({ folder: z.string(), comment: z.string() }).optional(),
  }),
};

export const collections = {
  manuals: defineCollection({ loader: library }),
  // Each version has a page of its own: a new file is all that it takes.
  releases: defineCollection({
    loader: glob({ pattern: "*.mdx", base: "./src/content/releases" }),
    schema: ({ image }) => z.object({
      version: z.string(),
      /** What people call it, if it has a name */
      name: z.string().optional(),
      summary: z.string(),
      /** Without one, it isn't there yet. */
      date: z.coerce.date().optional(),
      cover: image(),
      coverAlt: z.string(),
      /** What can be downloaded, by edition and processor. Nothing is shown as a download unless it is in here. */
      files: z.array(z.object({
        edition: z.enum(["ubuntu", "nixos", "arch"]), arch: z.enum(["x86_64", "aarch64"]), url: z.string().url(), size: z.string(), sha256: z.string().length(64),
      })).default([]),
    }),
  }),
};
