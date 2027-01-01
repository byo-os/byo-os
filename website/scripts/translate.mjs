// Makes the pages in other languages from the English ones, after the site is built. The translations are in locale/<language>.po.
//
//   node scripts/translate.mjs            makes dist/<language>/ for each of them, and the menu with languages
//   node scripts/translate.mjs --update   finds all texts in dist, and brings locale/ up to date: run it after changing a page
//
// A text is everything in one paragraph, heading, cell and so on. Elements in it are <1>…</1>, so that translations can put them
// elsewhere, but not change what they are. A page is only there if nearly all of it is translated. Links to others go to the English ones.
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { parse, parseFragment, serialize } from "parse5";
import { read, write } from "./po.mjs";

const dist = new URL("../dist/", import.meta.url).pathname, locale = new URL("../locale/", import.meta.url).pathname;
const base = (process.env.SITE_BASE || "").replace(/\/$/, "");
const site = process.env.SITE_URL || "https://byo-os.org";
/** How much of a page has to be translated */
const ENOUGH = 0.9;
/** Those that are only in English: the reference for developers changes too often */
const isLeftOut = (path) => /^(developers|live)\//.test(path) || path === "404.html";

const inline = new Set("a abbr b bdi br cite code em i img kbd mark q s small span strong sub sup svg time u var wbr".split(" "));
const opaque = new Set(["svg", "code", "kbd", "img", "br", "wbr"]);
const skipped = new Set(["code", "kbd", "script", "style", "pre", "svg", "template", "noscript", "textarea"]);
const attributes = ["alt", "aria-label", "title", "placeholder", "data-languages", "data-placeholder", "data-label", "data-none", "data-done"];

const attr = (node, name) => node.attrs?.find((a) => a.name === name);
const isText = (node) => node.nodeName === "#text";
const hasWords = (text) => /\p{L}{2}/u.test(text.replace(/<\/?\d+\/?>/g, ""));

/** Whether there is nothing but text and what is in lines of it */
const isLine = (node) => (node.childNodes ?? []).every((c) => isText(c) || c.nodeName === "#comment" || (inline.has(c.nodeName) && (attr(c, "translate")?.value !== "no" || opaque.has(c.nodeName)) && (opaque.has(c.nodeName) || isLine(c))));

/** What a translator sees, and the elements that the numbers stand for */
function line(node) {
  const found = [];
  const walk = (n) => n.childNodes.map((c) => {
    if (isText(c)) return c.value;
    if (c.nodeName === "#comment") return "";
    const number = found.push(c);
    return opaque.has(c.nodeName) && (attr(c, "translate")?.value === "no" || !/^(code|kbd)$/.test(c.nodeName)) ? `<${number}/>`
      : c.nodeName === "code" || c.nodeName === "kbd" ? `<${number}>${words(c)}</${number}>` : `<${number}>${walk(c)}</${number}>`;
  }).join("");
  const text = walk(node).replace(/\s+/g, " ").trim();
  return { text, found };
}
const words = (node) => isText(node) ? node.value : (node.childNodes ?? []).map(words).join("");

/** The translation, with the elements back in it */
function fill(node, translation, found, where) {
  const numbers = (t) => [...t.matchAll(/<(\d+)\/?>/g)].map((m) => +m[1]).sort((a, b) => a - b).join();
  if (numbers(translation) !== found.map((_, i) => i + 1).join()) throw new Error(`${where}: not the same elements in “${translation}”`);
  const html = translation.replace(/<(\/?)(\d+)(\/?)>/g, (_, end, n, alone) => alone ? `<x-${n}></x-${n}>` : `<${end}x-${n}>`);
  const put = (from, to) => {
    to.childNodes = from.childNodes.map((c) => {
      const n = c.nodeName.match(/^x-(\d+)$/)?.[1];
      if (!n) { c.parentNode = to; return c; }
      const original = found[n - 1];
      if (!opaque.has(original.nodeName)) put(c, original);
      original.parentNode = to;
      return original;
    });
  };
  put(parseFragment(html), node);
}

/** Calls `each` with all texts of a page. What it returns takes their place. */
function texts(node, each) {
  if (attr(node, "translate")?.value === "no") return;
  for (const name of attributes) {
    const a = attr(node, name);
    if (a && hasWords(a.value)) a.value = each(a.value) ?? a.value;
  }
  if (node.nodeName === "meta") {
    const a = attr(node, "content"), name = attr(node, "name")?.value ?? attr(node, "property")?.value ?? "";
    if (/(^|:)(description|title)$/.test(name) && a) a.value = title(a.value, each);
  }
  if (node.nodeName === "title") { node.childNodes[0].value = title(node.childNodes[0].value, each); return; }
  if (skipped.has(node.nodeName)) return;
  const children = node.childNodes ?? [];
  if (children.some((c) => isText(c) && c.value.trim()) && isLine(node)) {
    const { text, found } = line(node);
    found.forEach((f) => { for (const name of attributes) { const a = attr(f, name); if (a && hasWords(a.value)) a.value = each(a.value) ?? a.value; } });
    if (!hasWords(text) || (found.length === 1 && opaque.has(found[0].nodeName) && /^<1>.*<\/1>$|^<1\/>$/.test(text))) return;
    const other = each(text, { code: node });
    if (other !== undefined) fill(node, other, found, text.slice(0, 40));
    return;
  }
  for (const c of children) {
    if (isText(c)) { const t = c.value.trim(); if (hasWords(t)) { const other = each(t); if (other !== undefined) c.value = c.value.replace(t, () => other); } } else texts(c, each);
  }
}
/** `Notes · BYO/OS` has the name of a page in it. */
const title = (text, each) => { const end = text.match(/ · BYO\/OS$/)?.[0] ?? ""; const t = text.slice(0, text.length - end.length); return (each(t) ?? t) + end; };

const pages = readdirSync(dist, { recursive: true }).filter((p) => p.endsWith(".html") && !isLeftOut(p) && !/^[a-z]{2,3}(-\w+)?\//.test(p.replace(/^(docs|specs|native|releases|download|protocol|try)\//, ""))).sort();
const files = existsSync(locale) ? readdirSync(locale).filter((f) => f.endsWith(".po")) : [];

if (process.argv.includes("--update")) {
  const all = new Map();
  // What everyone sees comes first.
  const order = [...pages].sort((a, b) => a.startsWith("docs/") - b.startsWith("docs/") || (a.split("/").length - b.split("/").length));
  for (const page of order) texts(parse(readFileSync(join(dist, page), "utf8")), (t) => { t = t.replace(/\s+/g, " ").trim(); (all.get(t) ?? all.set(t, new Set()).get(t)).add(page.replace(/\/?index\.html$/, "") || "index"); });
  mkdirSync(locale, { recursive: true });
  const head = (language) => `Project-Id-Version: BYO/OS website\nContent-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit\nLanguage: ${language.replace("-", "_")}\n`;
  writeFileSync(join(locale, "website.pot"), write(head(""), all));
  for (const file of files) {
    const before = read(readFileSync(join(locale, file), "utf8"));
    writeFileSync(join(locale, file), write(before.head || head(file.slice(0, -3)), all, before.all));
    console.log(`${file}: ${[...all.keys()].filter((t) => before.all.has(t)).length} of ${all.size}`);
  }
  console.log(`${all.size} texts`);
} else {
  const shots = existsSync(join(dist, "shots.json")) ? JSON.parse(readFileSync(join(dist, "shots.json"), "utf8")) : {};
  rmSync(join(dist, "shots.json"), { force: true });
  const made = new Map(pages.map((p) => [p, [["en", "English"]]]));
  const ready = [];
  for (const file of files) {
    const language = file.slice(0, -3), { all } = read(readFileSync(join(locale, file), "utf8"));
    const own = new Intl.DisplayNames([language], { type: "language" }).of(language);
    const name = own[0].toLocaleUpperCase(language) + own.slice(1);
    const docs = new Map();
    for (const page of pages) {
      const doc = parse(readFileSync(join(dist, page), "utf8"));
      let count = 0, done = 0;
      texts(doc, (t) => { const found = all.get(t.replace(/\s+/g, " ").trim()); count++; if (!found || found.fuzzy) return; done++; return found.text; });
      if (done / count >= ENOUGH) docs.set(page, doc);
    }
    for (const page of docs.keys()) made.get(page).push([language, name]);
    ready.push({ language, docs, shots: shots[language] ?? {} });
    console.log(`${name}: ${docs.size} of ${pages.length} pages`);
  }
  const address = (page, language) => `${base}/${language === "en" ? "" : language + "/"}${page.replace(/index\.html$/, "")}`;
  const each = (node, f) => { f(node); node.childNodes?.forEach((c) => each(c, f)); };
  const isRight = (language) => /^(ar|he|fa|ur)\b/.test(language);
  const finish = (doc, page, language) => {
    const languages = made.get(page);
    each(doc, (node) => {
      if (node.nodeName === "html") { attr(node, "lang").value = language; if (isRight(language)) node.attrs.push({ name: "dir", value: "rtl" }); }
      if (languages.length > 1 && node.nodeName === "head") {
        const more = parseFragment(languages.map(([l]) => `<link rel="alternate" hreflang="${l}" href="${site}${address(page, l)}">`).join("") + `<link rel="alternate" hreflang="x-default" href="${site}${address(page, "en")}">`);
        node.childNodes.push(...more.childNodes);
      }
      if (languages.length > 1 && attr(node, "data-languages")) {
        const current = languages.find(([l]) => l === language)[1];
        const label = attr(node, "data-languages").value;
        node.childNodes = parseFragment(`<details translate="no"><summary aria-label="${label}: ${current}">${current.replace(/ \(.*/, "")}</summary><ul>${languages.map(([l, n]) => `<li><a href="${address(page, l)}" lang="${l}" hreflang="${l}"${l === language ? ' aria-current="true"' : ""}>${n}</a></li>`).join("")}</ul></details>`).childNodes;
      }
    });
  };
  for (const { language, docs, shots } of ready) {
    for (const [page, doc] of docs) {
      each(doc, (node) => {
        const href = attr(node, "href"), link = node.nodeName === "a" && href && href.value.startsWith(base + "/") && href.value.slice(base.length + 1).match(/^([^#?]*)(.*)$/);
        if (link && docs.has(`${link[1]}index.html`.replace(/^index/, "index"))) href.value = `${base}/${language}/${link[1]}${link[2]}`;
        if (node.nodeName === "link" && attr(node, "rel")?.value === "canonical") href.value = site + address(page, language);
        const shot = shots[attr(node, "data-shot")?.value];
        if (shot) { attr(node, "src").value = attr(node, "data-exact") ? shot.exact : shot.src; const set = attr(node, "srcset"); if (set) set.value = shot.srcset; }
      });
      finish(doc, page, language);
      const target = join(dist, language, page);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, serialize(doc));
    }
  }
  for (const page of pages) {
    if (made.get(page).length < 2) continue;
    const doc = parse(readFileSync(join(dist, page), "utf8"));
    finish(doc, page, "en");
    writeFileSync(join(dist, page), serialize(doc));
  }
}
