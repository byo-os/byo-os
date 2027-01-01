// Puts the apps that `byo-native build web` has made into public/live: live.mjs <folder with them>. They are in one folder there, as most of what they
// need is the same, and without pictures that a page never uses. `files` of an app.json has all there is, and `links` other names of it.
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const from = process.argv[2], to = new URL("../public/live/", import.meta.url).pathname;
if (!from) throw new Error("live.mjs <folder with the apps>");
rmSync(to, { recursive: true, force: true });
let count = 0, size = 0;
const copied = new Map();
function copy(app, name, as = name) {
  const source = join(from, app, name), bytes = statSync(source).size;
  if (copied.has(as)) {
    if (copied.get(as) !== bytes) throw new Error(`${as} isn’t the same in ${app} as in the others`);
    return;
  }
  copied.set(as, bytes);
  mkdirSync(dirname(join(to, as)), { recursive: true });
  copyFileSync(source, join(to, as));
  count++;
  size += bytes;
}
// See icons.ts: others are for programs that draw them
const isNeeded = (file) => (/^share\/(?:symbols|icons)\//.test(file) ? /^share\/(?:symbols\/Nudge\/64|icons\/Nudge\/64x64)\//.test(file) : !/^share\/(?:applications|metainfo)\//.test(file));

for (const app of readdirSync(from).filter((a) => existsSync(join(from, a, "index.html")))) {
  const about = JSON.parse(readFileSync(join(from, app, "app.json"), "utf8"));
  const files = about.files.filter(isNeeded);
  const links = Object.fromEntries(Object.entries(about.links).filter(([name, file]) => isNeeded(name) && files.includes(file)));
  for (const file of [...files, about.program, "compositor.js", "names.js", "page.css", "start.js"]) copy(app, file);
  for (const file of readdirSync(join(from, app, "sdk"), { recursive: true }).map(String)) if (statSync(join(from, app, "sdk", file)).isFile()) copy(app, join("sdk", file));
  copy(app, "app.ico", `${app}.ico`);
  writeFileSync(join(to, `${app}.json`), JSON.stringify({ ...about, files, links }));
  const page = readFileSync(join(from, app, "index.html"), "utf8");
  writeFileSync(join(to, `${app}.html`), page.replace('href="app.ico"', `href="${app}.ico"`).replace('<main id="byo"', `<main id="byo" data-app="${app}.json"`));
}
console.log(`${count} files, ${Math.round(size / 1e6)} MB`);
