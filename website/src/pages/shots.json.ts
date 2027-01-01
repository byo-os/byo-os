// The pictures of the system in other languages, which are in folders such as src/assets/shots/pt-BR. scripts/translate.mjs puts them
// where the English ones are, and removes this file.
import { getImage } from "astro:assets";
import { shots } from "../lib/shots";

const language = /^([a-z]{2,3}(?:-[A-Z][A-Za-z]{1,3}|-\d{3})?)\/(.+)$/;

export async function GET() {
  const all: Record<string, Record<string, { src: string; srcset: string; exact: string }>> = {};
  for (const [name, src] of Object.entries(shots)) {
    const [, of, rest] = name.match(language) ?? [];
    if (!of) continue;
    const widths = [...new Set([420, 780, 1216, 1700, 2432].filter((w) => w < src.width).concat(Math.min(src.width, 2432)))];
    const made = await getImage({ src, widths, quality: 88 });
    (all[of] ??= {})[rest] = { src: made.src, srcset: made.srcSet.attribute, exact: src.src };
  }
  return new Response(JSON.stringify(all));
}
