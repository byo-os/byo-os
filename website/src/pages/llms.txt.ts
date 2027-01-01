import type { APIRoute } from "astro";
import { manuals } from "../lib/library.mjs";
import { answer, entry, read, type Manual } from "../lib/markdown";
import { repo, to } from "../lib/site";

export const GET: APIRoute = async ({ site }) => {
  const at = (path: string) => new URL(to(path), site);
  let text = `# BYO/OS

> A desktop environment whose programs write what they want to show to stdout, as escape sequences. Any language can do that, and it works over SSH.

Each page of the manuals is here as Markdown. The address is that of the page, with \`.md\` instead of the slash at the end.

- [The whole User Guide in one file](${at("/docs/llms-full.txt")})
- [The whole Developer Documentation in one file](${at("/developers/llms-full.txt")}): large, so single pages are often better
- [Source code](${repo})
`;
  for (const manual of ["developers", "docs"] as Manual[]) {
    const all = await read(manual);
    for (const { title } of manuals[manual].sections) {
      text += `\n## ${manuals[manual].title}: ${title}\n\n${all.filter((e) => e.data.section === title).map((e) => entry(e, site!)).join("\n")}\n`;
    }
  }
  return answer(text);
};
