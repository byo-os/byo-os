const assert = require("node:assert/strict");
const {chromium} = require("playwright");
const path = require("node:path");
const fs = require("node:fs");

(async () => {
    const browser = await chromium.launch({executablePath: process.env.CHROMIUM});
    try {
        for (const width of [360, 780]) {
            const page = await browser.newPage({viewport:{width,height:810}});
            await page.context().setOffline(true);
            const errors = [];
            page.on("pageerror", error => errors.push(error.message));
            page.setDefaultTimeout(4000);
            await page.setContent(fs.readFileSync(path.join(process.env.CARGO_TARGET_DIR || "target","gallery.html"),"utf8"));
            const item = id => page.locator('[data-id="'+id+'"]');
            const shot = async name => {
                if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"gallery-"+name+"-"+width+".png"),fullPage:true});
            };
            await item("review").waitFor();
            await shot("web");
            assert.equal(await item("sheets").textContent(),"24 of 48 sheets needed");
            await item("job").fill("Expedition");
            await item("paper").selectOption("letter");
            await item("ink").getByLabel("Grayscale").check();
            await item("quality").getByText("Best").click();
            await item("copies").getByRole("button",{name:"Increase Copies"}).click();
            await item("cover").click();
            assert.equal(await item("sheets").textContent(),"35 of 48 sheets needed");
            await item("duplex").click();
            assert(await item("review").isDisabled());
            await item("duplex").click();
            const selector = page.getByLabel("Theme",{exact:true});
            const ids = await selector.locator("option").evaluateAll(list => list.map(o=>o.value));
            assert(ids.includes("redmond-classic") && ids.includes("paper"));
            const colors = new Set();
            for (const id of ids) {
                await selector.selectOption(id);
                colors.add(await item("review").evaluate(el=>getComputedStyle(el).backgroundColor));
                assert.equal(await item("job").inputValue(),"Expedition");
                assert.equal(await item("sheets").textContent(),"35 of 48 sheets needed");
                assert(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth),id);
                if (id === "redmond-classic") await shot(id);
            }
            assert(colors.size >= 10);
            await selector.selectOption("paper");
            await page.getByLabel("Color scheme").selectOption("dark");
            await shot("paper");
            await item("review").click();
            assert.equal(await item("document").textContent(),"Expedition");
            assert.match(await item("choices").textContent(),/LETTER.*best.*grayscale/);
            await item("done").click();
            await item("reset").click();
            assert.equal(await item("sheets").textContent(),"24 of 48 sheets needed");
            assert.deepEqual(errors,[]);
            console.log(ids.length, "palettes passed at",width);
            await page.close();
        }
    } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode=1; });
