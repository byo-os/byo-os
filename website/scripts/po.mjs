// Reads and writes .po files, as much of it as the website needs: one text, one translation, and where it is from.

const quote = (text) => `"${text.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n")}"`;
const unquote = (text) => text.replace(/\\(.)/g, (_, c) => c === "n" ? "\n" : c === "t" ? "\t" : c);

/** All translations, and the head. Those that are fuzzy don't count, as someone has to look at them first. */
export function read(text) {
  const all = new Map();
  let head = "";
  for (const block of text.split(/\n\s*\n/)) {
    const entry = {};
    let at;
    for (const line of block.split("\n")) {
      if (line.startsWith("#")) { if (/^#,.*fuzzy/.test(line)) entry.fuzzy = true; continue; }
      const [, name, value] = line.match(/^(?:(msgid|msgstr)\s+)?"(.*)"\s*$/) ?? [];
      if (value === undefined) continue;
      if (name) at = name;
      entry[at] = (entry[at] ?? "") + unquote(value);
    }
    if (entry.msgid === "") head ||= entry.msgstr ?? "";
    else if (entry.msgid && entry.msgstr) all.set(entry.msgid, { text: entry.msgstr, fuzzy: !!entry.fuzzy });
  }
  return { head, all };
}

/** `texts` is a map from each text to the pages that it is on. */
export function write(head, texts, translations = new Map()) {
  const out = [`msgid ""\nmsgstr ""\n${head.trim().split("\n").map((l) => quote(l + "\n")).join("\n")}`];
  for (const [text, where] of texts) {
    const t = translations.get(text);
    const from = [...where].slice(0, 3).map((w) => `#: ${w}`).join("\n");
    out.push(`${from}\n${t?.fuzzy ? "#, fuzzy\n" : ""}msgid ${quote(text)}\nmsgstr ${quote(t?.text ?? "")}`);
  }
  return out.join("\n\n") + "\n";
}
