// The playground in the finished site (dist), without the headers that threads need, as on most servers: it has to get them by itself.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { extname, join } from "node:path";
const { chromium } = createRequire(import.meta.url)("playwright");

const dist = new URL("../dist/", import.meta.url).pathname;
const types = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".webp": "image/webp" };
const server = createServer(async (request, response) => {
  let path = decodeURIComponent(new URL(request.url, "http://x").pathname);
  if (path.endsWith("/")) path += "index.html";
  const data = await readFile(join(dist, path)).catch(() => null);
  response.writeHead(data ? 200 : 404, { "content-type": types[extname(path)] ?? "application/octet-stream" });
  response.end(data);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1300, height: 950 } });
  page.on("pageerror", (e) => console.error(e.message));
  page.on("console", (m) => ["error", "warning"].includes(m.type()) && console.error(m.text()));
  await page.goto(`http://127.0.0.1:${server.address().port}/try/`);
  await page.locator("[data-start]").click();
  const inside = page.frameLocator("byo-live iframe");
  await inside.getByRole("button", { name: "Add One" }).waitFor({ timeout: 90000 }).catch(async (e) => { await page.screenshot({ path: join(dist, "../live.png") }); throw e; });
  await inside.getByRole("button", { name: "Add One" }).click();
  await page.waitForFunction(() => /^!press \d+ add/.test(document.querySelector("[data-event]").textContent), null, { timeout: 10000 });
  await page.locator("textarea").fill("+view a {");
  await page.waitForFunction(() => document.querySelector("[data-error]").textContent, null, { timeout: 10000 });
  await page.getByRole("button", { name: "Controls", exact: true }).click();
  await inside.getByRole("switch", { name: "Wi-Fi" }).waitFor({ timeout: 10000 });
  await page.waitForFunction(() => !document.querySelector("[data-error]").textContent, null, { timeout: 5000 });
  // What the other text has made is gone.
  assert.equal(await inside.getByRole("button", { name: "Add One" }).count(), 0);
  await page.screenshot({ path: join(dist, "../live.png") });
  for (const app of ["calculator", "notes", "solitaire"]) {
    await page.locator(`[data-app=${app}]`).click();
    await page.waitForFunction(() => !document.querySelector("byo-live").classList.contains("loading"), null, { timeout: 90000 });
    await inside.getByRole("button").first().waitFor({ timeout: 20000 });
  }
  console.log("The playground and the apps work.");
} catch (e) {
  for (const page of browser.contexts().flatMap((c) => c.pages())) await page.screenshot({ path: join(dist, "../live.png") });
  throw e;
} finally {
  await browser.close();
  server.close();
}
