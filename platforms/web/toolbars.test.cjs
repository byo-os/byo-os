// Run after build.py tally with Playwright and its Chromium installed.
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");
async function run(browser) {
    const page = await browser.newPage({ viewport: { width: 960, height: 760 } });
    page.setDefaultTimeout(2500);
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.route("http://toolbar.test/", (route) =>
        route.fulfill({
            contentType: "text/html",
            body: '<main data-theme="standard" data-app="fixture"></main>',
        }),
    );
    await page.goto("http://toolbar.test/");
    for (const name of ["dom.css", "controls.css"])
        await page.addStyleTag({ path: path.join(__dirname, name) });
    await page.addScriptTag({
        path: path.resolve(process.env.CARGO_TARGET_DIR || "target", "web-runtime.js"),
    });
    await page.evaluate(() => {
        window.events = [];
        const root = document.querySelector("main");
        const icon = (name) => {
            const span = document.createElement("span");
            span.className = "byo-icon";
            span.dataset.icon = name;
            return span;
        };
        const apply = renderer(root, (...args) => events.push(args), null, null, icon);
        const n = (kind, id, props = {}, parent = null, children = []) => ({
            kind,
            id,
            handle: id,
            props,
            parent,
            children,
        });
        const bar = (width, name = "Shared") =>
            n(
                "toolbar",
                "tools",
                { name, window: "w", solid: true, place: "bottom", width: width + "px" },
                "w",
                ["pinned", "pair", "field", "last", "extra", "spacer", "line"],
            );
        window.change = (width, name) => apply({ removed: [], nodes: [bar(width, name)] });
        window.openPopup = () =>
            apply({
                removed: [],
                nodes: [
                    n("popup", "popup", { at: "left" }, null, ["entry"]),
                    n("button", "entry", { label: "Action" }, "popup"),
                ],
            });
        window.resetPopup = () => apply({ removed: ["entry", "popup"], nodes: [] });
        window.mount = () =>
            apply({
                removed: [],
                nodes: [
                    n("app-window", "w", { width: "900", title: "Demo" }, null, ["tools"]),
                    bar(720),
                    n(
                        "button",
                        "pinned",
                        {
                            name: "pin",
                            label: "Add",
                            always: true,
                            sign: "add",
                            width: "60px",
                            "aria-label": "Add Item",
                            solid: true,
                        },
                        "tools",
                    ),
                    n(
                        "button-group",
                        "pair",
                        {
                            name: "pair",
                            priority: "-5",
                            label: "History",
                            separators: true,
                            disabled: true,
                            size: "sm",
                        },
                        "tools",
                        ["left", "right"],
                    ),
                    n(
                        "button",
                        "left",
                        { label: "Undo", icon: "undo", width: "70px", selected: true, "opens-menu": true },
                        "pair",
                    ),
                    n("button", "right", { label: "Redo", width: "70px", disabled: true }, "pair"),
                    n(
                        "toolbar-item",
                        "field",
                        {
                            name: "query",
                            label: "Search",
                            field: true,
                            icon: "find",
                            sample: "Find items",
                            flexible: true,
                            always: true,
                            "min-width": "80",
                        },
                        "tools",
                        ["query"],
                    ),
                    n("text-field", "query", { placeholder: "Search", class: "w-full" }, "field"),
                    n(
                        "button",
                        "last",
                        { name: "tail", label: "Print", width: "80px", priority: "10" },
                        "tools",
                    ),
                    n(
                        "button",
                        "extra",
                        { name: "extra", label: "Close", sign: "close", hidden: true, width: "60px" },
                        "tools",
                    ),
                    n("toolbar-space", "spacer", { label: "Spacing", name: "space" }, "tools"),
                    n("toolbar-separator", "line", { label: "Line", name: "line" }, "tools"),
                ],
            });
        mount();
    });
    const item = (id) => page.locator('[data-id="' + id + '"]');
    const more = page.getByRole("button", { name: "More", exact: true });
    const dialog = page.getByRole("dialog", { name: "Customize toolbar" });
    const events = () => page.evaluate(() => events);
    const resize = (width) => page.evaluate((w) => change(w), width);
    assert.equal(await item("pinned").textContent(), "+");
    assert.equal(await item("pinned").getAttribute("aria-label"), "Add Item");
    assert.equal(await item("extra").textContent(), "×");
    assert.equal(await item("extra").isVisible(), false);
    assert.equal(await item("pair").getAttribute("aria-label"), "History");
    assert.equal(await item("pair").evaluate((el) => getComputedStyle(el).borderTopStyle), "solid");
    assert.equal(
        await item("left")
            .locator("span")
            .evaluate((el) => getComputedStyle(el).fontSize),
        "14px",
    );
    assert.equal((await item("spacer").boundingBox()).width, 16);
    assert.equal(await more.isVisible(), false);
    await item("pinned").focus();
    await page.keyboard.press("ArrowRight");
    assert.equal(await page.evaluate(() => document.activeElement.dataset.id), "left");
    await page.keyboard.press("ArrowRight");
    assert.equal(await page.evaluate(() => document.activeElement.dataset.id), "last");
    await item("left").hover();
    await page.mouse.down();
    assert.deepEqual(await events(), [["left", 0]]);
    await page.mouse.up();
    assert.deepEqual(await events(), [["left", 0]]);
    await item("query").fill("retained");
    await resize(360);
    assert.equal(await item("pair").isVisible(), false);
    assert.equal(await item("last").isVisible(), true);
    assert.equal(await item("query").inputValue(), "retained");
    await more.click();
    const undo = page.getByRole("menuitem", { name: "Undo" });
    assert.equal(await page.getByRole("menuitem", { name: "Redo" }).isDisabled(), true);
    assert.match(await undo.innerText(), /✓/);
    const rect = await undo.boundingBox();
    await undo.click();
    assert.deepEqual((await events()).at(-1), ["left", 0]);
    await page.evaluate(() => openPopup());
    const pos = await item("popup").boundingBox();
    assert.ok(Math.abs(pos.x - rect.x) < 1 && Math.abs(pos.y - rect.y - rect.height) < 1);
    await page.evaluate(() => resetPopup());
    await resize(240);
    assert.equal(await item("last").isVisible(), false);
    await more.click();
    await page.getByRole("menuitem", { name: "Print" }).click();
    assert.deepEqual((await events()).at(-1), ["last", 0]);
    await resize(720);
    await item("tools").click({ button: "right", position: { x: 3, y: 6 } });
    await dialog.waitFor();
    assert.equal(await dialog.evaluate((el) => el.parentElement.dataset.id), "w");
    assert.equal(await dialog.getByRole("checkbox", { name: "Add", exact: true }).isDisabled(), true);
    assert.equal(await dialog.locator("[data-field]").textContent(), "Find items");
    assert.equal(await dialog.locator('[data-icon="find"]').count(), 1);
    for (const name of ["History", "Spacing", "Line"])
        await dialog.getByRole("checkbox", { name, exact: true }).uncheck();
    await dialog.getByRole("checkbox", { name: "Close", exact: true }).check();
    await dialog.getByRole("button", { name: "Move Close Up" }).click();
    await dialog.getByRole("button", { name: "Done" }).click();
    assert.equal(await item("pair").isVisible(), false);
    assert.equal(await item("line").isVisible(), false);
    assert.equal(await item("spacer").isVisible(), false);
    assert.ok((await item("extra").boundingBox()).x < (await item("last").boundingBox()).x);
    await page.evaluate(() => change(720, "Other"));
    assert.equal(await item("pair").isVisible(), true);
    assert.equal(await item("extra").isVisible(), false);
    await page.evaluate(() => mount());
    assert.equal(await item("extra").isVisible(), true);
    await page.setViewportSize({ width: 380, height: 700 });
    await resize(360);
    await page.waitForSelector("[data-kind=toolbar][data-bottom]");
    await page.evaluate(() => change(360, ""));
    await item("tools").click({ button: "right", position: { x: 3, y: 6 } });
    assert.equal(await dialog.count(), 0);
    assert.deepEqual(errors, []);
    console.log("Toolbar priority, menus, keyboard, popup anchors and preferences passed");
}
(async () => {
    const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
    try {
        await run(browser);
    } finally {
        await browser.close();
    }
})().catch((e) => {
    console.error(e);
    process.exitCode = 1;
});
