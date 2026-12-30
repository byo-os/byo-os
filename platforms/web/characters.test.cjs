// Offline end-to-end check. Only the system clipboard is replaced.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function check(browser,width) {
    const page = await browser.newPage({viewport:{width,height:740}});
    const errors = [];
    page.on("pageerror", error => { console.error(error); errors.push(error.message); });
    page.setDefaultTimeout(4000);
    await page.context().setOffline(true);
    const url = "https://characters.test/";
    const file = path.join(process.env.CARGO_TARGET_DIR || "target","characters.html");
    await page.route(url,req => req.fulfill({contentType:"text/html",body:readFileSync(file)}));
    await page.addInitScript(() => Object.defineProperty(navigator,"clipboard",{
        value:{writeText:async text => {window.copied = text;}},
    }));
    await page.goto(url);
    const item = id => page.locator('[data-id="'+id+'"]');
    await item("find").waitFor();
    await item("do-copy").locator('[data-icon="sf:doc.on.doc"]').waitFor();
    if (width >= 620) {
        const chevron = item("cats").locator('[aria-expanded] [data-icon="sf:chevron.right"]').first();
        await chevron.waitFor();
        assert.match(await chevron.evaluate(el => el.style.backgroundImage),/data:image\/png/);
        const toggle = chevron.locator("..");
        const before = await toggle.getAttribute("aria-expanded");
        await toggle.click();
        assert.notEqual(await toggle.getAttribute("aria-expanded"),before);
        await toggle.click();
    }
    await item("find").fill("U+2192");
    await item("names-title").waitFor();
    if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"characters-"+width+".png")});
    assert.equal(await item("picture-text").textContent(),"→");
    await item("do-copy").click();
    assert.equal(await page.evaluate(() => window.copied),"→");
    await item("do-favor").click();
    await page.reload();
    if (width < 620) await item("do-side").click();
    await item("cats").getByText("Favorites",{exact:true}).click();
    await item("unicode-i0").click();
    assert.equal(await item("picture-text").textContent(),"→");
    await item("find").fill("snowman");
    await page.waitForFunction(() => document.querySelector("[data-id=names-title]")?.textContent.toLowerCase().includes("snowman"));
    assert.deepEqual(errors,[]);
    await page.close();
}

(async () => {
    const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
    try {
        for (const width of [1080,390]) {
            await check(browser,width);
            console.log("Character Map passed at width",width);
        }
    } finally { await browser.close(); }
})().catch(error => {console.error(error); process.exitCode=1;});
