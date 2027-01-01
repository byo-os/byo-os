import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { answer, write } from "../lib/markdown";

export async function getStaticPaths() {
  return (await getCollection("manuals")).map((entry) => ({ params: { page: [entry.data.manual, entry.data.path].filter(Boolean).join("/") }, props: { entry } }));
}
export const GET: APIRoute = async ({ props, site }) => answer(await write(props.entry, site!), "text/markdown");
