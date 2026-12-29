// Run after build.py with Playwright installed.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function checkTree(browser) {
    const page = await browser.newPage();
    await page.addScriptTag({content: readFileSync(path.join(__dirname, "dom.js"), "utf8")});
    const result = await page.evaluate(() => {
        const root = document.body;
        const apply = renderer(root, () => {});
        const container = (id, children) => ({id, kind: "view", props: {}, parent: null, children});
        const child = {id: "x", kind: "text", props: {content: "<b>literal</b>"}, parent: "a", children: []};
        apply({nodes: [child, container("a", ["x"]), container("b", [])], removed: []});
        const original = root.querySelector("span");
        apply({nodes: [container("b", ["x"]), {...child, parent: "b"}], removed: ["a"]});
        const moved = original === root.querySelector('[data-id="b"] > span');
        apply({nodes: [{...child, parent: "b", kind: "button", props: {label: "OK"}}], removed: []});
        const replaced = !original.isConnected && root.querySelector("button").textContent === "OK";
        return [moved, replaced, original.textContent, original.childElementCount];
    });
    assert.deepEqual(result, [true, true, "<b>literal</b>", 0]);
    await page.close();
}

async function test() {
    const browser = await chromium.launch({executablePath: process.env.CHROMIUM});
    try {
        await checkTree(browser);
        for (const width of [360, 1280]) {
            const page = await browser.newPage({viewport: {width, height: 780}});
            const errors = [];
            page.on("pageerror", e => errors.push(e.message));
            await page.context().setOffline(true);
            const target = process.env.CARGO_TARGET_DIR || "target";
            await page.setContent(readFileSync(path.resolve(target, "tally.html"), "utf8"));
            page.setDefaultTimeout(3000);
            assert.deepEqual(errors, []);
            const count = page.locator("[data-id=count]");
            const button = name => page.getByRole("button", {name, exact: true});
            assert.equal(await count.textContent(), "0");
            assert(await button("Reset").isDisabled());
            await button("Increase").press("Enter");
            assert.equal(await count.textContent(), "1");
            assert(await button("Increase").evaluate(el => el === document.activeElement));
            await button("5").click();
            await button("Decrease").click();
            assert.equal(await count.textContent(), "-4");
            await button("10").click();
            await button("Increase").click();
            assert.equal(await count.textContent(), "6");
            assert.equal(await page.locator("[aria-pressed=true]").textContent(), "10");
            assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
            if (process.env.SCREENSHOTS) await page.screenshot({path: path.join(process.env.SCREENSHOTS, width + ".png")});
            const window = page.locator("section");
            assert.equal((await window.boundingBox()).width, width);
            assert.equal((await window.boundingBox()).height, 780);
            await page.setViewportSize({width: 800, height: 620});
            assert.equal((await window.boundingBox()).height, 620);
            await button("Reset").click();
            const dialog = page.getByRole("dialog");
            assert(await dialog.isVisible());
            assert((await dialog.boundingBox()).width < 800);
            await page.keyboard.press("Escape");
            assert.equal(await dialog.count(), 0);
            assert.equal(await count.textContent(), "6");
            await button("Reset").click();
            await button("Cancel").click();
            assert.equal(await count.textContent(), "6");
            await button("Reset").click();
            await button("Reset count").click();
            assert.equal(await count.textContent(), "0");
            assert(await button("Reset").isDisabled());
            assert.deepEqual(errors, []);
            await page.close();
            console.log("Passed at width", width);
        }
    } finally {
        await browser.close();
    }
}
test().catch(error => { console.error(error); process.exitCode = 1; });
