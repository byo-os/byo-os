// Takes the picture that others show with a link to the site, from the balloons of the first page:
//
//   npm run build && npm run preview &  then  node scripts/card.mjs http://localhost:4321/
import { createRequire } from "node:module";
// Playwright isn't a dependency, as only this and test-live.mjs need it.
const { chromium } = createRequire(import.meta.url)("playwright");

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, colorScheme: "light" });
await page.goto(process.argv[2] ?? "http://localhost:4321/");
await page.addStyleTag({ content: `
  header.top, .hero button { display: none !important; }
  .hero .words > * { display: none !important; }
  .hero .words::after { content: "Build Your Own"; display: block; grid-column: 1 / -1; white-space: nowrap; padding-top: 20px; text-align: center; font: 820 92px/1 var(--display); letter-spacing: -.03em; }` });
await page.waitForTimeout(4000);
await page.screenshot({ path: new URL("../public/card.jpg", import.meta.url).pathname, type: "jpeg", quality: 88 });
await browser.close();
