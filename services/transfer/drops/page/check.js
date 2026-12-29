// Compares our own cipher with the one of Node, and checks the zip files: `node page/check.js`
"use strict";
const { readFileSync, writeFileSync, mkdtempSync, rmSync } = require("node:fs");
const { execFileSync } = require("node:child_process");
const { join } = require("node:path");
const { tmpdir } = require("node:os");
const load = (name, what) => new Function(`${readFileSync(join(__dirname, name), "utf8")}\nreturn { ${what} };`)();
const { Cipher } = load("crypt.js", "Cipher");
const { zip } = load("zip.js", "zip");

(async () => {
  for (const length of [0, 1, 15, 16, 17, 31, 32, 100, 4096, 70001]) {
    const key = crypto.getRandomValues(new Uint8Array(32));
    const data = new Uint8Array(length).map(() => Math.random() * 256);
    const both = [new Cipher(key, true), new Cipher(key, false)];
    for (const [a, b] of [both, both.toReversed()]) {
      const sealed = await a.seal("kdrop" + "x".repeat(length % 20), 9, data);
      const opened = await b.open("kdrop" + "x".repeat(length % 20), 9, sealed);
      if (Buffer.compare(opened, data)) throw new Error(`${length} is wrong`);
      sealed[sealed.length - 1] ^= 1;
      await b.open("kdrop" + "x".repeat(length % 20), 9, sealed).then(() => { throw new Error("changed"); }, () => {});
    }
  }
  const large = new Uint8Array(4 << 20), begin = performance.now();
  await new Cipher(new Uint8Array(32), true).seal("k", 1, large);
  console.log(`our own needs ${Math.round(performance.now() - begin)} ms for a part`);

  const folder = mkdtempSync(join(tmpdir(), "drops-"));
  const files = [["a.txt", "hello"], ["Fotos/ä.txt", "x".repeat(100000)], ["empty", ""]];
  const made = zip();
  for (const [name, text] of files) made.add(name, [new TextEncoder().encode(text)]);
  writeFileSync(join(folder, "a.zip"), Buffer.from(await made.end().arrayBuffer()));
  const read = "import sys,zipfile,json\nz=zipfile.ZipFile(sys.argv[1]);assert z.testzip() is None\n" +
    "print(json.dumps([[n,z.read(n).decode()] for n in z.namelist()]))";
  const there = JSON.parse(execFileSync("python3", ["-I", "-c", read, join(folder, "a.zip")], { maxBuffer: 1e7 }));
  rmSync(folder, { recursive: true });
  if (JSON.stringify(there) !== JSON.stringify(files)) throw new Error("the zip file is wrong");

  // For the test in `src/cipher.rs`
  const key = Uint8Array.from({ length: 32 }, (_, i) => i);
  const sealed = await new Cipher(key, true).seal("kdrop", 3, new TextEncoder().encode("Grüße aus dem Browser"));
  console.log(Buffer.from(sealed).toString("base64url"));
})();
