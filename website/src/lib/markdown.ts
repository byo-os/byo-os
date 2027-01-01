// The manuals as plain Markdown, for programs that read them, such as coding agents: each page has the same address with `.md` at the
// end instead of a slash, and /llms.txt says which there are (https://llmstxt.org).
import { getCollection, type CollectionEntry } from "astro:content";
import { manuals, pages } from "./library.mjs";
import { to } from "./site";

type Entry = CollectionEntry<"manuals">;
export type Manual = keyof typeof manuals;

/** Where the Markdown of a page is on this site */
export const plain = (manual: string, path: string) => to(`/${manual}${path ? `/${path}` : ""}.md`);

/** Links of a page as whole addresses, and to the Markdown of others if there is some. What is in code stays. */
function links(text: string, site: URL) {
  const base = to("");
  return text.split(/(^```[\s\S]*?^```|`[^`\n]+`)/m).map((part, i) => i % 2 ? part : part.replace(/\]\((\/[^()\s]*)\)/g, (_, target: string) => {
    const [path, anchor] = target.slice(base.length).split("#");
    const own = path.match(/^\/(docs|developers)\/(?:(.+)\/)?$/);
    return `](${new URL((own ? plain(own[1], own[2] ?? "") : base + path) + (anchor ? `#${anchor}` : ""), site)})`;
  })).join("");
}

/** All pages of a manual in the order that one reads them */
export async function read(manual: Manual) {
  const all = new Map((await getCollection("manuals", (e) => e.data.manual === manual)).map((e) => [e.data.path, e]));
  return pages(manual).map((p) => all.get(p.path)!);
}

export async function write({ data, body }: Entry, site: URL) {
  let text = `# ${data.title}\n\n${data.app?.comment ? `> ${data.app.comment}\n\n` : ""}${links(body!.trim(), site)}\n`;
  if (data.manual === "docs" && data.path === "apps") {
    const apps = (await read("docs")).filter((e) => e.data.app).sort((a, b) => a.data.title.localeCompare(b.data.title));
    text += `\n${apps.map((e) => entry(e, site, e.data.app!.comment)).join("\n")}\n`;
  }
  return text;
}

export const entry = ({ data }: Entry, site: URL, about = data.description) => `- [${data.title}](${new URL(plain(data.manual, data.path), site)})${about ? `: ${about}` : ""}`;

export const answer = (text: string, type = "text/plain") => new Response(text, { headers: { "Content-Type": `${type}; charset=utf-8` } });
