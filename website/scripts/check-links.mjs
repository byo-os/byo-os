// Look for links of the built site that go nowhere, within the site: pages, files and headings.
//
//   npm run build && npm run check
import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const dist = new URL("../dist", import.meta.url).pathname;
const base = (process.env.SITE_BASE || "").replace(/\/$/, "");
const files = readdirSync(dist, { recursive: true }).filter((f) => f.endsWith(".html")).map((f) => join(dist, f));
const unescape = (s) => s.replace(/&amp;/g, "&").replace(/&#38;/g, "&").replace(/&#39;/g, "'").replace(/&quot;/g, '"');
const ids = new Map();
const idsOf = (file) => {
  if (!ids.has(file)) ids.set(file, new Set([...readFileSync(file, "utf8").matchAll(/\sid="([^"]+)"/g)].map((m) => unescape(m[1]))));
  return ids.get(file);
};
const bad = new Map();
let count = 0;
for (const file of files) {
  const html = readFileSync(file, "utf8").replace(/<script[\s\S]*?<\/script>/g, "");
  const here = `${base}/${relative(dist, file).replace(/index\.html$/, "")}`;
  const links = [...html.matchAll(/\s(?:href|src)="([^"]+)"/g)].map((m) => m[1]);
  for (const m of html.matchAll(/\ssrcset="([^"]+)"/gi)) links.push(...m[1].split(",").map((s) => s.trim().split(/\s/)[0]));
  for (const raw of new Set(links)) {
    const link = unescape(raw);
    if (/^(https?:|mailto:|data:)/.test(link)) continue;
    count++;
    const url = new URL(link, `http://x${here}`);
    let path = decodeURIComponent(url.pathname);
    let why = "";
    if (base && !path.startsWith(`${base}/`)) why = "outside of the site";
    else {
      let target = join(dist, path.slice(base.length));
      if (existsSync(target) && statSync(target).isDirectory()) target = join(target, "index.html");
      if (!existsSync(target)) why = "no such page";
      else if (url.hash && target.endsWith(".html") && !idsOf(target).has(decodeURIComponent(url.hash.slice(1)))) why = "no such heading";
    }
    if (why) bad.set(`${link}  (${why})`, [...(bad.get(`${link}  (${why})`) ?? []), here]);
  }
}
// The same pages as Markdown, whose links are whole addresses
const site = (process.env.SITE_URL || "https://byo-os.org").replace(/\/$/, "") + base;
for (const file of readdirSync(dist, { recursive: true }).filter((f) => /\.md$|(^|\/)llms.*\.txt$/.test(f))) {
  for (const [, link] of readFileSync(join(dist, file), "utf8").matchAll(/\]\((https?:[^()\s]+)\)/g)) {
    if (!link.startsWith(site + "/")) continue;
    count++;
    const target = join(dist, decodeURIComponent(new URL(link).pathname.slice(base.length)));
    if (!existsSync(target) || (statSync(target).isDirectory() && !existsSync(join(target, "index.html")))) bad.set(`${link}  (no such page)`, [...(bad.get(`${link}  (no such page)`) ?? []), file]);
  }
}
for (const [link, from] of bad) console.log(`${link}\n    in ${from.slice(0, 3).join(", ")}${from.length > 3 ? ` and ${from.length - 3} more` : ""}`);
console.log(`${files.length} pages, ${count} links, ${bad.size} go nowhere`);
process.exit(bad.size ? 1 : 0);
