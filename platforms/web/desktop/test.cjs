// The page with the real orchestrator and daemons: pointers, keys, fields, and what a screen reader finds.
// Build it first with `python3 platforms/web/desktop/build.py`.
const assert = require("node:assert/strict");
const fs = require("node:fs"), http = require("node:http"), path = require("node:path");
const { chromium } = require("playwright");

const site = path.join(__dirname, "../../../target/web-desktop");
const types = {
    ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm",
    ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png",
};
const server = http.createServer((request, response) => {
    const file = path.join(site, decodeURIComponent(new URL(request.url, "http://x").pathname));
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
    const button = (name) => page.getByRole("button", { name, exact: true });
    try {
        await page.goto(`http://127.0.0.1:${server.address().port}/calculator.html`);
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

        await page.evaluate((text) => desktop.send(text), fields);
        const name = page.getByRole("textbox", { name: "Name" });
        await name.click();
        await page.keyboard.type("Ana Ünal");
        assert.equal(await name.inputValue(), "Ana Ünal");
        await until("the daemon doesn't know the text", () =>
            [...desktop.tree.items.values()].some((i) => i.type === "text-edit" && i.edit.el.value === "Ana Ünal"));
        // The app has cleared it, though it is what it was at first.
        await page.evaluate(() => desktop.send('@text-field f value=x'));
        await until("the app can't change it", () => document.querySelector("input.byo-edit").value === "x");
        await page.keyboard.press("Tab");
        const notes = page.getByRole("textbox", { name: "Notes" });
        await until("Tab goes elsewhere", () => document.activeElement?.localName === "textarea");
        assert.equal(await notes.inputValue(), "two\nlines");
        await page.keyboard.press("End");
        await page.keyboard.type("!");
        assert.match(await notes.inputValue(), /!/);

        const isChecked = (role, name, value) => until(`${name} isn't ${value}`, ([role, name, value]) =>
            [...document.querySelectorAll(`[role=${role}]`)].some((e) =>
                (e.ariaLabel || e.textContent) === name && e.ariaChecked === value), [role, name, value]);
        await isChecked("switch", "Wi-Fi", "false");
        await page.getByRole("switch", { name: "Wi-Fi" }).click();
        await isChecked("switch", "Wi-Fi", "true");
        await page.getByRole("checkbox", { name: "Remember me" }).evaluate((el) => el.click());
        await isChecked("checkbox", "Remember me", "true");
        await page.getByRole("radio", { name: "Two" }).click();
        await isChecked("radio", "Two", "true");
        const slider = page.getByRole("slider", { name: "Size" });
        await slider.evaluate((el) => el.focus());
        await page.keyboard.press("ArrowRight");
        await until("the slider doesn't move", () => document.querySelector("[role=slider]").ariaValueNow === "31");

        // The browser scrolls, and the scroll bar of the daemon follows.
        const thumb = () => page.evaluate(() =>
            [...desktop.tree.items.values()].find((i) => /_-v-scrollbar-y-thumb$/.test(i.id)).props.top);
        const before = await thumb();
        await page.evaluate(() => {
            const item = [...desktop.tree.items.values()].find((i) => /_-v-viewport$/.test(i.id));
            item.el.scrollTop = 60;
        });
        for (let i = 0; i < 40 && (await thumb()) === before; i++) await page.waitForTimeout(25);
        assert.notEqual(await thumb(), before, "the scroll bar doesn't follow");

        // Pop-ups are drawn by their daemon, too.
        await button("Close").first().waitFor();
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
        assert.deepEqual(errors, []);
        console.log(`Passed, ${checks} waits`);
    } catch (error) {
        console.error(error, errors);
        await page.screenshot({ path: path.join(site, "failed.png") });
        process.exitCode = 1;
    }
    await browser.close();
    server.close();
})();
