import type { APIRoute } from "astro";
import { releases } from "../../lib/releases";
import { to } from "../../lib/site";
const safe = (s: string) => s.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
/** Only what is out. A page of a version that is still being made is no news yet. */
export const GET: APIRoute = async ({ site }) => {
  const at = (path: string) => new URL(to(path), site).href;
  const items = (await releases()).filter((r) => r.data.date).map(({ data: r }) => `
    <item><title>BYO/OS ${safe(r.version)}</title><link>${at(`/releases/${r.version}/`)}</link><guid>${at(`/releases/${r.version}/`)}</guid><pubDate>${r.date!.toUTCString()}</pubDate><description>${safe(r.summary)}</description></item>`).join("");
  return new Response(`<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom"><channel><title>BYO/OS releases</title><link>${at("/releases/")}</link><description>New versions of BYO/OS</description><atom:link href="${at("/releases/feed.xml")}" rel="self" type="application/rss+xml"/>${items}
</channel></rss>
`, { headers: { "Content-Type": "application/rss+xml; charset=utf-8" } });
};
