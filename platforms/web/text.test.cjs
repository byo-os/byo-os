// Build tally and the WASIX host before running with Playwright.
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");
async function run(browser) {
    const page = await browser.newPage();
    page.setDefaultTimeout(2500);
    const target = path.resolve(process.env.CARGO_TARGET_DIR || "target");
    await page.setContent('<main data-theme="standard" data-app="fixture"></main>');
    for (const file of ["dom.css", "controls.css"])
        await page.addStyleTag({ path: path.join(__dirname, file) });
    for (const file of ["web-runtime.js", "web-wasix/rich.js"])
        await page.addScriptTag({ path: path.join(target, file) });
    await page.evaluate(() => {
        window.events = [];
        const apply = renderer(
            document.querySelector("main"),
            (...args) => events.push(args),
            null,
            null,
            null,
        );
        window.update = (kind, props) =>
            apply({
                removed: [],
                nodes: [{ id: "test", parent: null, handle: 7, kind, props, children: [] }],
            });
    });
    const element = page.locator("[data-id=test]");
    const render = (kind, props) => page.evaluate(([k, p]) => update(k, p), [kind, props]);
    const field = (props) => render("text-field", props);
    const last = () => page.evaluate(() => events.at(-1));
    const style = (locator, name) =>
        locator.evaluate((el, n) => getComputedStyle(el).getPropertyValue(n), name);
    const content = "A😀BéC<em>";
    const props = {
        content,
        lang: "ja",
        color: "#111222",
        "font-family": "font-serif",
        "font-weight": "demibold",
        "font-style": "oblique 12deg",
        "font-stretch": "75%",
        "font-size": "20",
        "font-variation-settings": "wght 560, wdth 80",
        "line-height": "1.5",
        "text-align": "right",
        "white-space": "break-word",
        underline: true,
        "line-through": true,
        "text-shadow": "2 3 4 #abcdef",
        events: "click verbose",
        "pointer-events": "auto",
    };
    await render("text", props);
    await element.evaluate((el) => {
        const s = getComputedStyle(el);
        const expected = {
            color: "rgb(17, 18, 34)",
            fontFamily: "serif",
            fontWeight: "600",
            fontSize: "20px",
            fontStyle: "oblique 12deg",
            fontStretch: "75%",
            lineHeight: "30px",
            textAlign: "right",
            whiteSpace: "pre-wrap",
            overflowWrap: "anywhere",
            textDecorationLine: "underline line-through",
            textShadow: "rgb(171, 205, 239) 2px 3px 0px",
            pointerEvents: "auto",
        };
        for (const [key, value] of Object.entries(expected))
            if (s[key] !== value) throw Error(key + " " + s[key]);
        if (
            el.lang !== "ja" ||
            !s.fontVariationSettings.includes('"wght" 560') ||
            !s.fontVariationSettings.includes('"wdth" 80')
        )
            throw Error("font axes " + s.fontVariationSettings);
    });
    await element.click();
    // With a pointer, a click has a place, in the object and in the window.
    const [clicked, code, [event, ...place]] = await last();
    assert.deepEqual([clicked, code, event, place.length], [7, 26, "click", 6]);
    const bounds = await element.boundingBox();
    await render("text", {
        ...props,
        marks: "1-3 bg-[#ffff00], 3 w-[1px] bg-fg, 4-6 border-b-2 border-dotted border-danger",
    });
    const marked = await element.boundingBox();
    for (const key of ["x", "y", "width", "height"])
        assert.ok(Math.abs(marked[key] - bounds[key]) < 0.1, key);
    const run = element.locator("span");
    assert.equal(await run.nth(0).textContent(), "😀B");
    assert.equal(await style(run.nth(0), "background-color"), "rgb(255, 255, 0)");
    assert.equal(await style(element.locator(".byo-caret"), "width"), "1px");
    assert.equal(await style(run.last(), "border-bottom-style"), "dotted");
    await render("text", {
        content,
        spans: "0-3 font-bold, 1-2 italic underline text-[#ff0000], 5-6 font-mono text-[18px]",
        "white-space": "nowrap",
    });
    assert.equal(await element.textContent(), content);
    assert.equal(await element.locator("em").count(), 0);
    const emoji = run.nth(1);
    assert.equal(await emoji.textContent(), "😀");
    assert.equal(await style(emoji, "color"), "rgb(255, 0, 0)");
    assert.equal(await style(emoji, "font-weight"), "700");
    assert.equal(await style(emoji, "font-style"), "italic");
    assert.equal(await style(emoji, "text-decoration-line"), "underline");
    assert.equal(await style(run.last(), "font-size"), "18px");
    assert.match(await style(run.last(), "font-family"), /monospace/);
    assert.equal(await style(element, "white-space"), "pre");
    await render("text", { content, "pointer-events": "none" });
    assert.equal(await run.count(), 0);
    assert.equal(await element.getAttribute("lang"), null);
    assert.equal(await style(element, "text-shadow"), "none");
    assert.equal(await style(element, "pointer-events"), "none");
    for (const kind of ["text", "layer", "window"]) {
        await render(kind, { content: "Target", width: "100", height: "30", events: "pointerup verbose" });
        await element.click();
        assert.deepEqual((await last()).slice(0, 2), [7, 26]);
        assert.equal((await last())[2][0], "pointerup");
        await page.evaluate(() => (events.length = 0));
        await render(kind, { content: "Target", width: "100", height: "30" });
        await element.click();
        assert.deepEqual(await page.evaluate(() => events), []);
    }
    const multi = {
        multiline: true,
        tabs: true,
        submit: true,
        rows: "2",
        wrap: "off",
        spelling: "off",
        lang: "fr",
        capitals: "none",
        enter: "send",
        menu: "none",
        "text-class": "font-mono text-[17px]",
        "aria-label": "Compose",
        "default-value": "abc",
    };
    await field(multi);
    for (const [name, value] of Object.entries({
        wrap: "off",
        rows: "2",
        lang: "fr",
        autocapitalize: "none",
        enterkeyhint: "send",
        "aria-label": "Compose",
        spellcheck: "false",
    }))
        assert.equal(await element.getAttribute(name), value, name);
    assert.match(await style(element, "font-family"), /monospace/);
    assert.equal(await style(element, "font-size"), "17px");
    const context = () =>
        element.evaluate((el) => el.dispatchEvent(new MouseEvent("contextmenu", { cancelable: true })));
    assert.equal(await context(), false);
    await element.focus();
    await element.evaluate((el) => el.setSelectionRange(1, 2));
    await page.keyboard.press("Tab");
    assert.deepEqual(await last(), [7, 2, "a\tc"]);
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.press("Enter");
    assert.deepEqual(await last(), [7, 4, "a\t\nc"]);
    await field({ multiline: true, "font-family": "Georgia" });
    assert.equal(await element.inputValue(), "a\t\nc");
    assert.equal(await element.getAttribute("rows"), "4");
    assert.equal(await element.getAttribute("wrap"), "soft");
    assert.equal(await element.getAttribute("spellcheck"), "true");
    assert.equal(await style(element, "font-family"), "Georgia");
    for (const attr of ["lang", "autocapitalize", "enterkeyhint"])
        assert.equal(await element.getAttribute(attr), null);
    assert.equal(await context(), true);
    await field({ multiline: true, grow: true, rows: "1", class: "max-h-24", value: "short" });
    const initial = (await element.boundingBox()).height;
    await element.fill("1\n2\n3\n4\n5\n6");
    assert.ok((await element.boundingBox()).height > initial);
    assert.equal((await element.boundingBox()).height, 96);
    await element.fill("a");
    assert.equal((await element.boundingBox()).height, initial);
    await field({ multiline: true, value: "old" });
    await element.fill("local");
    await field({ multiline: true, value: "old", spelling: "off" });
    assert.equal(await element.inputValue(), "local");
    await field({ multiline: true, value: "changed" });
    assert.equal(await element.inputValue(), "changed");
    await field({ purpose: "password", enter: "return" });
    assert.equal(await element.getAttribute("spellcheck"), "false");
    assert.equal(await element.getAttribute("enterkeyhint"), "enter");
    await field({ ...multi, rich: true, "default-value": "start" });
    const rich = element.locator(".ProseMirror");
    assert.equal(await rich.getAttribute("spellcheck"), "false");
    assert.equal(await rich.getAttribute("aria-label"), "Compose");
    assert.equal(await style(rich, "white-space"), "pre");
    await rich.click();
    await page.keyboard.press("End");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.insertText("end");
    await page.keyboard.press("Enter");
    assert.deepEqual(await last(), [7, 4, "start\t\nend"]);
    await field({ rich: true, multiline: true, placeholder: "Type here", value: "" });
    assert.equal(await rich.getAttribute("spellcheck"), "true");
    assert.equal(await rich.getAttribute("aria-placeholder"), "Type here");
    assert.equal(await style(rich, "white-space"), "pre-wrap");
    console.log("Typography, Unicode runs, text fields and rich editing passed");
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
