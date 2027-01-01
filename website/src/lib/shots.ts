import type { ImageMetadata } from "astro";
// All pictures of the system, by their names: `apps/notes` is src/assets/shots/apps/notes.png. They are made by shots/take.py.
const all = import.meta.glob<{ default: ImageMetadata }>("../assets/shots/**/*.{png,webp,jpg}", { eager: true });
export const shots: Record<string, ImageMetadata> = Object.fromEntries(
  Object.entries(all).map(([path, m]) => [path.replace("../assets/shots/", "").replace(/\.\w+$/, ""), m.default]));
