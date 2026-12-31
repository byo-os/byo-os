// Classes as the compositor reads them, and what controls tell the app.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("playwright");

async function run(browser) {
    const page = await browser.newPage({ viewport: { width: 1000, height: 700 } });
    await page.setContent('<main data-theme="standard" data-app="test" data-screen="web"></main>');
    for (const file of ["dom.css", "controls.css"]) await page.addStyleTag({ path: path.join(__dirname, file) });
    await page.addScriptTag({
        path: path.resolve(process.env.CARGO_TARGET_DIR || "target", "web-runtime.js"),
    });
    await page.evaluate(() => {
        window.sent = [];
        const icon = (name) => {
            const el = document.createElement("span");
            el.className = "byo-icon";
            el.dataset.icon = name;
            return el;
        };
        const apply = renderer(document.querySelector("main"), (...args) => sent.push(args), () => 0, null, icon);
        window.node = (kind, id, props = {}, parent = null, children = []) => ({
            kind, id, props, parent, children, handle: id,
        });
        window.apply = (nodes, more = {}) => apply({ removed: [], nodes, ...more });
        window.at = (id) => document.querySelector(`[data-id="${id}"]`);
        // One view with a class, in another one
        window.look = (text, keys, kind = "view", around = "") => {
            window.apply([node("view", "around", { class: around }, null, ["it"]), node(kind, "it", { class: text, content: "x" }, "around")]);
            const css = getComputedStyle(at("it"));
            return keys.map((key) => css.getPropertyValue(key));
        };
    });
    const look = (text, keys, kind, around) =>
        page.evaluate(([t, k, n, a]) => look(t, k, n, a), [text, [].concat(keys), kind, around]);
    const is = async (text, key, value, kind, around) =>
        assert.deepEqual(await look(text, key, kind, around), [].concat(value), text);

    await is("absolute top-24 left-0 right-4", ["position", "top", "left", "right"], ["absolute", "96px", "0px", "16px"]);
    await is("-mt-2 -left-px mx-auto absolute", ["margin-top", "left"], ["-8px", "-1px"]);
    // The last word counts, wherever a stylesheet has them.
    await is("p-4 pt-1 px-2", ["padding-top", "padding-right", "padding-bottom", "padding-left"], ["4px", "8px", "16px", "8px"]);
    await is("pt-1 p-4", "padding-top", "16px");
    await is("w-1/2 max-w-md min-h-toolbar", ["max-width", "min-height"], ["448px", "52px"]);
    await is("size-[13px]", ["width", "height"], ["13px", "13px"]);
    await is("border-b border-line-faint", ["border-top-width", "border-bottom-width", "border-bottom-style"], ["0px", "1px", "solid"]);
    await is("border", "border-top-color", "rgba(0, 0, 0, 0)");
    await is("rounded-t-lg rounded-bl", ["border-top-left-radius", "border-bottom-left-radius", "border-bottom-right-radius"], ["8px", "4px", "0px"]);
    await is("bg-zinc-800", "background-color", "rgb(39, 39, 42)");
    await is("bg-[#102030]", "background-color", "rgb(16, 32, 48)");
    await is("shadow-md shadow-none", "box-shadow", await look("shadow-none", "box-shadow"));
    assert.match((await look("edge-raised", "box-shadow"))[0], /1px 1px 0px 0px inset/);
    await is("bg-linear-to-r from-black to-white", "background-image", "linear-gradient(to right, rgb(0, 0, 0), rgb(255, 255, 255))");
    await is("text-lg font-semibold leading-tight text-right underline", ["font-size", "font-weight", "line-height", "text-align", "text-decoration-line"], ["18px", "600", "22.5px", "right", "underline"], "text");
    // Text has its own classes only, not those of a view around it.
    await is("", "font-size", "15px", "text", "text-3xl");
    // Skins stand for other classes, also behind a variant.
    await is("skin-separator", "background-color", (await look("bg-line", "background-color"))[0]);
    await is("dark:skin-list-selected", "background-color", "rgba(0, 0, 0, 0)");
    // Nothing of an app gets into the stylesheet as it is.
    for (const bad of ["bg-[url(https://example.org/a.png)]", "bg-[red;position:fixed]", "w-[1px;}body{display:none]", "text-[var(--x)]", "bg-[image-set('a'_1x)]"])
        assert.equal(await page.evaluate((word) => classRules(".x", word, false).length, bad), 0, bad);
    assert.equal((await look("bg-[red;position:fixed]", "position"))[0], "relative");

    await is("flex-col md:flex-row", "flex-direction", "row");
    await is("flex-col @md:flex-row", "flex-direction", "column", "view", "@container w-[400px]");
    await is("flex-col @md:flex-row", "flex-direction", "row", "view", "@container w-[500px]");
    await is("phone:hidden", "display", "flex");
    await page.setViewportSize({ width: 390, height: 700 });
    await is("phone:hidden", "display", "none");
    await is("h-item", "height", "44px");
    await is("flex-col md:flex-row", "flex-direction", "column");
    await page.setViewportSize({ width: 1000, height: 700 });
    await page.emulateMedia({ colorScheme: "dark" });
    await page.waitForSelector("main[data-scheme=dark]", { timeout: 2000 });
    await is("bg-white dark:bg-black", "background-color", "rgb(0, 0, 0)");
    await page.emulateMedia({ colorScheme: "light" });
    await page.waitForSelector("main[data-scheme=light]", { timeout: 2000 });
    await is("bg-white dark:bg-black", "background-color", "rgb(255, 255, 255)");
    // Props come before classes.
    const width = await page.evaluate(() => {
        apply([node("view", "around", {}, null, ["it"]), node("view", "it", { class: "w-4", width: "50" }, "around")]);
        return at("it").offsetWidth;
    });
    assert.equal(width, 50);
    const fills = await page.evaluate(() => {
        apply([
            node("view", "around", { class: "w-[300px] h-[200px]" }, null, ["it"]),
            node("scroll-view", "it", { class: "w-full h-full" }, "around", ["page"]),
            node("view", "page", { class: "w-full min-h-full shrink-0 flex-col" }, "it"),
        ]);
        return at("page").offsetHeight;
    });
    assert.equal(fills, 200);

    // The audit has a list of all words without a rule, which has to be right. Run this with --write if it has changed.
    const audit = path.join(__dirname, "../compatibility");
    const words = execFileSync("python3", [path.join(audit, "web_properties.py"), "--tokens"], { encoding: "utf8" });
    const unknown = await page.evaluate((all) => all.filter((word) => !classRules(".x", word, false).length), words.trim().split("\n"));
    const known = path.join(audit, "web-classes.txt");
    if (process.argv.includes("--write")) fs.writeFileSync(known, unknown.join("\n") + "\n");
    assert.deepEqual(unknown, fs.readFileSync(known, "utf8").trim().split("\n"));

    // What apps hear
    const taken = (code) => page.evaluate((c) => sent.splice(0).filter((e) => e[1] === c).map((e) => [e[0], ...e.slice(2)]), code);
    const list = (props) =>
        page.evaluate((p) => {
            const rows = [0, 1, 2, 3, 4, 5].map((i) => node("list-item", "i" + i, { index: String(i), class: "w-full h-full" }, "list"));
            apply([node("view", "around", { class: "w-[400px] h-[300px]" }, null, ["list"]),
                node("list-view", "list", { count: "6", class: "w-full h-full", ...p }, "around", rows.map((r) => r.id)), ...rows]);
        }, props);
    const selected = () => page.evaluate(() => [...document.querySelectorAll("[aria-selected=true]")].map((e) => e.dataset.index).join());
    await list({ selection: "multiple", selected: "0-1 4" });
    assert.equal(await selected(), "0,1,4");
    assert.equal((await page.locator("[data-id=i1]").boundingBox()).height, 28);
    await taken(29);
    await page.locator("[data-id=i1]").click({ modifiers: ["ControlOrMeta"] });
    await page.locator("[data-id=i5]").click({ modifiers: ["ControlOrMeta"] });
    assert.deepEqual(await taken(29), [["list", ["0 4", 1]], ["list", ["0 4-5", 5]]]);
    await page.locator("[data-id=i2]").click();
    await page.locator("[data-id=i4]").click({ modifiers: ["Shift"] });
    await page.keyboard.press("ControlOrMeta+a");
    assert.deepEqual(await taken(29), [["list", ["2", 2]], ["list", ["2-4", 4]], ["list", ["0-5", 4]]]);
    assert.equal(await selected(), "0,1,2,3,4,5");
    await list({ columns: "name=Name 90\nsize=Size 90 right", sort: "name", selection: "single" });
    await page.locator("header button", { hasText: "Name" }).click();
    await page.locator("header button", { hasText: "Size" }).click();
    assert.deepEqual(await taken(30), [["list", ["name", true]], ["list", ["size", false]]]);

    const tabs = (ids, props = {}) =>
        page.evaluate(([all, p]) => {
            const gone = ["t1", "t2", "t3", "around", "list", "it", "page"].filter((id) => at(id) && !all.includes(id));
            apply([node("tab-view", "docs", { bar: "always", ...p }, null, all),
                ...all.map((id) => node("tab", id, { label: id, icon: "doc", pinned: id === "t3" ? true : undefined }, "docs"))], { removed: gone });
        }, [ids, props]);
    await tabs(["t1", "t2", "t3"]);
    const bar = page.locator("[role=tab]");
    assert.deepEqual(await bar.evaluateAll((all) => all.map((e) => e.getAttribute("aria-label") ?? e.textContent)), ["t3", "t1", "t2"]);
    await bar.nth(1).click();
    await taken(0);
    await tabs(["t2", "t3"]);
    await page.waitForFunction(() => sent.length);
    assert.deepEqual(await taken(0), [["t2"]]);
    await page.keyboard.press("Control+Tab");
    await page.evaluate(() => apply([], { messages: [{ id: "docs", kind: "step", props: { to: "t2" } }] }));

    // A slider begins where the app says, and stays there if the app says so.
    const field = (kind, props) =>
        page.evaluate(([k, p]) => {
            const old = ["docs", "t2", "t3", "field", "row"].filter((id) => at(id));
            apply([], { removed: old });
            sent.length = 0;
            apply([node("form-row", "row", { label: "Volume" }, null, ["field"]), node(k, "field", p, "row")]);
        }, [kind, props]);
    await field("slider", { "default-value": "20" });
    assert.equal(await page.locator("[data-id=field]").inputValue(), "20");
    assert.equal(await page.locator("[data-id=field]").getAttribute("aria-label"), "Volume");
    await field("slider", { value: "30" });
    await page.locator("[data-id=field]").press("ArrowRight");
    assert.deepEqual(await taken(3), [["field", "31"]]);
    assert.equal(await page.locator("[data-id=field]").inputValue(), "30");
    await field("text-field", { value: "a" });
    await page.locator("[data-id=field]").fill("ab");
    await page.locator("[data-id=field]").press("Enter");
    await page.locator("[data-id=field]").blur();
    const said = await page.evaluate(() => sent.splice(0).filter((e) => [3, 4].includes(e[1])));
    assert.deepEqual(said, [["field", 4, "ab"]]);

    // A menu inside a popup opens, and only an item closes all of it.
    await page.evaluate(() => {
        apply([node("popup", "popup", { x: "20", y: "20" }, null, ["more", "cut"]),
            node("menu-item", "more", { label: "More" }, "popup", ["inner"]), node("menu-item", "inner", { label: "Inner" }, "more"),
            node("menu-item", "cut", { label: "Cut" }, "popup")], { removed: ["row", "field"] });
        sent.length = 0;
    });
    const open = () => page.evaluate(() => at("popup").matches(":popover-open"));
    await page.locator("[data-id=more] > summary").click();
    assert.equal(await open(), true);
    assert.equal(await page.locator("[data-id=inner]").isVisible(), true);
    await page.keyboard.press("c");
    assert.equal(await page.evaluate(() => document.activeElement.dataset.id), "cut");
    await page.keyboard.press("Enter");
    assert.equal(await open(), false);
    assert.deepEqual(await taken(0), [["cut"]]);
    console.log("Classes, selection, tables, tabs, fields and popups passed");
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
