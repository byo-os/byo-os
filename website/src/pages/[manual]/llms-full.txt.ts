import type { APIRoute } from "astro";
import { manuals } from "../../lib/library.mjs";
import { answer, plain, read, write, type Manual } from "../../lib/markdown";

export const getStaticPaths = () => Object.keys(manuals).map((manual) => ({ params: { manual } }));
/** A manual as one file, with where each page is from */
export const GET: APIRoute = async ({ params, site }) => {
  const all = await read(params.manual as Manual);
  const texts = await Promise.all(all.map(async (e) => `<!-- ${new URL(plain(e.data.manual, e.data.path), site)} -->\n${await write(e, site!)}`));
  return answer(texts.join("\n"));
};
