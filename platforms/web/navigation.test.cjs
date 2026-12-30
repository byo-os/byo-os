const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");

async function run(browser) {
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    await page.route("http://fixture.test/", (route) =>
        route.fulfill({ contentType: "text/html", body: '<body style="margin:0;height:100vh"></body>' }),
    );
    await page.goto("http://fixture.test/");
    await page.addStyleTag({ path: path.join(__dirname, "dom.css") });
    await page.addScriptTag({
        path: path.resolve(process.env.CARGO_TARGET_DIR || "target", "web-runtime.js"),
    });
    await page.evaluate(() => {
        const apply = renderer(
            document.body,
            () => {},
            () => 0,
            null,
            () => document.createElement("span"),
        );
        window.mount = (props) => {
            const node = (kind, id, props, parent = null, children = []) => ({
                kind,
                id,
                props,
                parent,
                children,
                handle: id,
            });
            const nav = node(
                "navigation-view",
                "nav",
                { class: "h-full", name: "primary", route: "home", "app-id": "app", ...props },
                null,
                ["side", "content"],
            );
            nav.navigation = {
                sidebar: "side",
                wide: { sidebar: true, content: true, back: false },
                compact: { sidebar: false, content: true, back: true },
                split: 640,
                duration: 0,
                edge: 24,
                reverse: false,
            };
            apply({
                removed: [],
                nodes: [
                    nav,
                    node("view", "side", {}, "nav"),
                    node("view", "content", { class: "flex-1" }, "nav", ["toggle"]),
                    node("button", "toggle", { toggles: "nav", label: "Sidebar" }, "content"),
                ],
            });
        };
    });
    const mount = (props) => page.evaluate((props) => mount(props), props);
    const side = page.locator("[data-id=side]");
    const grip = page.getByRole("separator");
    const width = async () => (await side.boundingBox())?.width;
    await mount({});
    assert.equal(await width(), 240);
    await grip.press("End");
    assert.equal(await width(), 432);
    await mount({ name: "app" });
    assert.equal(await width(), 432);
    await mount({ name: "filters" });
    assert.equal(await width(), 240);
    await grip.press("ArrowRight");
    await mount({ name: "app/filters" });
    assert.equal(await width(), 250);
    await mount({ "app-id": "other" });
    assert.equal(await width(), 240);
    await mount({ "min-sidebar-width": "180", "max-sidebar-width": "320", side: "right" });
    assert.equal(await width(), 320);
    assert.equal((await side.boundingBox()).x, 480);
    await grip.press("ArrowRight");
    assert.equal(await width(), 310);
    await grip.press("Home");
    assert.equal(await width(), 180);
    await grip.dblclick();
    assert.equal(await width(), 240);
    await mount({ panes: "both", "content-width": "400" });
    assert.equal(await width(), 400);
    assert.equal(await grip.count(), 0);
    await mount({ resizable: "false", "sidebar-width": "220" });
    assert.equal(await width(), 220);
    assert.equal(await grip.count(), 0);
    await mount({ collapsed: true });
    assert.equal(await side.isVisible(), false);
    await page.locator("[data-id=toggle]").click();
    await mount({ collapsed: true });
    assert.equal(await width(), 240);
    await mount({ collapsible: true });
    await page.mouse.move(240, 100);
    await page.mouse.down();
    await page.mouse.move(290, 100);
    assert.equal(await width(), 290);
    await page.mouse.move(40, 100);
    await page.mouse.up();
    assert.equal(await side.isVisible(), false);
    await page.locator("[data-id=toggle]").click();
    assert.equal(await width(), 240);
    await page.setViewportSize({ width: 360, height: 600 });
    await grip.waitFor({ state: "hidden", timeout: 2000 });
    assert.equal(await side.isVisible(), false);
    assert.equal(await page.getByRole("button", { name: "Back" }).count(), 1);
    console.log("Navigation sizing, collapse and compact layout passed");
}

(async () => {
    const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
    try {
        await run(browser);
    } finally {
        await browser.close();
    }
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
