// The page with the real orchestrator, daemons and apps: pointers, keys, fields, addresses, and what a screen reader finds.
// Build them first: `byo-native build web calculator notes`, and with `--look native` for this test with `--native`.
const assert = require("node:assert/strict");
const fs = require("node:fs"), http = require("node:http"), path = require("node:path");
const { chromium } = require("playwright");

const root = path.join(__dirname, "../../target/native/web");
const isNative = process.argv.includes("--native");
const types = {
    ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm",
    ".css": "text/css", ".ttf": "font/ttf", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png",
};
const server = http.createServer((request, response) => {
    const file = path.join(root, decodeURIComponent(new URL(request.url, "http://x").pathname));
    fs.readFile(file, (error, data) => {
        response.writeHead(error ? 404 : 200, {
            "content-type": types[path.extname(file)] ?? "text/plain",
            "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp",
        });
        response.end(data);
    });
});

const fields = `+app-window t title=Fields width=360 height=420 { +view b class="w-full h-full flex-col gap-3 p-4" {
    +text-field f aria-label=Name placeholder="Your name"
    +text-field m aria-label=Notes multiline default-value="two\\nlines"
    +switch w label=Wi-Fi
    +checkbox c label="Remember me"
    +slider s label=Size default-value=30
    +radio-group r aria-label=Kind options="a=One\\nb=Two" default-value=a inline
    +scroll-view v class="w-full h-16" { +view tall class="w-full h-64 shrink-0" { +text end content=End class="text-sm" } }
} }`;

(async () => {
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
    const page = await browser.newPage({ viewport: { width: 900, height: 700 } });
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    page.setDefaultTimeout(5000);
    let checks = 0;
    const until = async (what, check, ...args) => {
        await page.waitForFunction(check, ...args).catch(() => assert.fail(what));
        checks++;
    };
    const says = (text) => until(`no ${text}`, (text) => [...document.querySelectorAll("[data-kind=text]")]
        .some((e) => e.textContent === text && e.checkVisibility()), text);
    const isChecked = (role, name, value) => until(`${name} isn't ${value}`, ([role, name, value]) =>
        [...document.querySelectorAll(`[role=${role}]`)].some((e) =>
            (e.ariaLabel || e.textContent) === name && e.ariaChecked === value), [role, name, value]);
    /** Our own controls, which only say what they are */
    async function drawn() {
        await isChecked("switch", "Wi-Fi", "false");
        await page.getByRole("switch", { name: "Wi-Fi" }).click();
        await isChecked("switch", "Wi-Fi", "true");
        await page.getByRole("checkbox", { name: "Remember me" }).evaluate((el) => el.click());
        await isChecked("checkbox", "Remember me", "true");
        await page.getByRole("radio", { name: "Two" }).click();
        await isChecked("radio", "Two", "true");
        await page.getByRole("slider", { name: "Size" }).evaluate((el) => el.focus());
        await page.keyboard.press("ArrowRight");
        await until("the slider doesn't move", () => document.querySelector("[role=slider]").ariaValueNow === "31");
    }
    /** Those of the browser. What they show has to be what the daemon says, not only what was pressed. */
    async function widgets() {
        const says = (id, prop, value) => until(`${id} isn't ${value}`, ([id, prop, value]) =>
            [...byo.tree.items.values()].some((i) => i.type === "native" && i.id.endsWith(id) && i.props[prop] === value), [id, prop, value]);
        await page.getByRole("switch", { name: "Wi-Fi" }).click();
        await says("_-w-root", "checked", true);
        await page.getByRole("checkbox", { name: "Remember me" }).evaluate((el) => el.click());
        await says("_-c-root", "checked", true);
        await page.getByRole("radio", { name: "Two" }).click();
        await says("_-r-root", "value", "b");
        await page.getByRole("slider", { name: "Size" }).evaluate((el) => el.focus());
        await page.keyboard.press("ArrowRight");
        await says("_-s-root", "value", "31");
        await until("the slider doesn't show it", () => document.querySelector("input[type=range]").value === "31");
    }
    const button = (name) => page.getByRole("button", { name, exact: true });
    const address = `http://127.0.0.1:${server.address().port}`;
    try {
        await page.goto(`${address}/calculator/index.html`);
        assert.equal(await page.evaluate(() => fetch("app.json").then((r) => r.json()).then((a) => a.look)), isNative ? "native" : "byo",
            "the app was built with another look");
        await button("7").waitFor();
        await says("0");
        for (const name of ["7", "×", "8", "="]) await button(name).click();
        await says("56");
        await page.keyboard.type("+4");
        await page.keyboard.press("Enter");
        await says("60");
        // A screen reader presses without a pointer.
        await button("9").evaluate((el) => el.click());
        await says("9");
        // The browser presses a button that has the focus by itself. Nothing may count twice.
        await button("5").evaluate((el) => el.focus());
        await page.keyboard.press("Space");
        await says("95");
        await page.waitForTimeout(100);
        await says("95");

        await page.evaluate((text) => byo.send(text), fields);
        const name = page.getByRole("textbox", { name: "Name" });
        await name.click();
        await page.keyboard.type("Ana Ünal");
        assert.equal(await name.inputValue(), "Ana Ünal");
        await until("the daemon doesn't know the text", () =>
            [...byo.tree.items.values()].some((i) => i.type === "text-edit" && i.edit.el.value === "Ana Ünal"));
        // The app has cleared it, though it is what it was at first.
        await page.evaluate(() => byo.send('@text-field f value=x'));
        await until("the app can't change it", () => document.querySelector("input.byo-edit").value === "x");
        await page.keyboard.press("Tab");
        const notes = page.getByRole("textbox", { name: "Notes" });
        await until("Tab goes elsewhere", () => document.activeElement?.localName === "textarea");
        assert.equal(await notes.inputValue(), "two\nlines");
        await page.keyboard.press("End");
        await page.keyboard.type("!");
        assert.match(await notes.inputValue(), /!/);

        if (isNative) await widgets(); else await drawn();

        // The browser scrolls, and the scroll bar of the daemon follows.
        const thumb = () => page.evaluate(() =>
            [...byo.tree.items.values()].find((i) => /_-v-scrollbar-y-thumb$/.test(i.id)).props.top);
        const before = await thumb();
        await page.evaluate(() => {
            const item = [...byo.tree.items.values()].find((i) => /_-v-viewport$/.test(i.id));
            item.el.scrollTop = 60;
        });
        for (let i = 0; i < 40 && (await thumb()) === before; i++) await page.waitForTimeout(25);
        assert.notEqual(await thumb(), before, "the scroll bar doesn't follow");

        // Pop-ups are drawn by their daemon, too, unless the browser has a menu for it.
        if (!isNative) {
            await page.getByRole("combobox").first().evaluate((el) => el.click());
            await page.getByRole("option").or(page.getByRole("menuitemradio")).first().waitFor();
            await until("the menu doesn't get the focus", () => document.activeElement?.id.startsWith("popups:"));
            const seen = await page.evaluate(() => {
                const { x, y, width, height } = document.querySelector("[role=menuitemradio]").getBoundingClientRect();
                return document.elementFromPoint(x + width / 2, y + height / 2)?.closest("[role]")?.role;
            });
            assert.equal(seen, "menuitemradio", "something is in front of the menu");
            await page.keyboard.press("Escape");
            await until("the menu stays", () => !document.querySelector("[role=menu]"));
        }

        // The window of the test can be closed, as it isn't the first one.
        const dialog = page.getByRole("dialog", { name: "Fields" });
        // Whoever has made it decides what happens then.
        await dialog.getByRole("button", { name: "Close" }).click();
        await dialog.waitFor();
        await page.evaluate(() => byo.send("-app-window t"));
        await until("the window stays", () => !document.querySelector("#byo > .byo-dialog"));

        // The address is where someone is, and leads there.
        const at = (route) => until(`the address isn't ${route}`, (route) => (location.hash.slice(1) || "/") === route, route);
        // All of this is also asked before the page has started.
        await page.goto(`${address}/notes/index.html`);
        await until("Notes has no route", () => [...window.byo?.tree?.items.values() ?? []].some((i) => i.props.route !== undefined));
        await page.goto(`${address}/notes/index.html#/deleted`);
        await page.reload();
        await at("/deleted");
        await until("Notes isn't there", () => [...window.byo?.tree?.items.values() ?? []].some((i) => i.props.route === "/deleted"));
        await page.evaluate(() => (location.hash = "/folders"));
        await until("Notes doesn't go there", () => [...window.byo?.tree?.items.values() ?? []].some((i) => i.props.route === "/folders"));
        await page.goBack();
        await at("/deleted");
        // What isn't there doesn't stay in the address.
        await page.evaluate(() => (location.hash = "/nowhere/at/all"));
        await at("/deleted");
        assert.deepEqual(errors, []);
        console.log(`Passed, ${checks} waits`);
    } catch (error) {
        console.error(error, errors);
        await page.screenshot({ path: path.join(root, "failed.png") });
        process.exitCode = 1;
    }
    await browser.close();
    server.close();
})();
