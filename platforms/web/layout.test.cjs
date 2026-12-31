// Run from the repository root after building an embedded app.
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");

async function run(browser) {
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    await page.addStyleTag({ path: path.join(__dirname, "dom.css") });
    await page.addScriptTag({
        path: path.resolve(process.env.CARGO_TARGET_DIR || "target", "web-runtime.js"),
    });
    await page.evaluate(() => {
        const apply = renderer(document.body, () => {}, null, null, null);
        const node = (kind, id, props, parent = null, children = []) => ({
            kind,
            id,
            props,
            parent,
            children,
            handle: id,
        });
        window.menuFixture = () =>
            apply({
                removed: ["child"],
                nodes: [
                    node("app-window", "outer", {}, null, ["side", "detail"]),
                    node("toolbar", "side", { class: "desktop:hidden" }, "outer"),
                    node("toolbar", "detail", { class: "phone:hidden" }, "outer"),
                    node("menu", "menu", { window: "outer" }),
                ],
            });
        window.safeFixture = () =>
            apply({
                removed: [],
                nodes: [
                    node("view", "outer", { "safe-area": "10 2 12", "safe-corners": "40 20 15 30" }, null, [
                        "middle",
                    ]),
                    node("view", "middle", { class: "pt-safe", "safe-area": "inherit inherit 16" }, "outer", [
                        "child",
                    ]),
                    node("view", "child", { class: "pt-safe px-safe-top pb-safe-offset-2" }, "middle"),
                ],
            });
        window.patchRoot = (kind, props) =>
            apply({ removed: [], nodes: [node(kind, "outer", props, null, ["child"])] });
        window.render = (kind, props, child) =>
            apply({
                removed: child ? [] : document.querySelector("[data-id=child]") ? ["child"] : [],
                nodes: [
                    node(kind, "outer", props, null, child ? ["child"] : []),
                    ...(child ? [node("view", "child", child, "outer")] : []),
                ],
            });
        window.el = () => document.querySelector("[data-id=outer]");
    });
    const render = (kind, props, child) =>
        page.evaluate(([k, p, c]) => render(k, p, c), [kind, props, child]);
    const css = (keys) =>
        page.evaluate(
            (keys) =>
                Object.fromEntries(keys.map((key) => [key, getComputedStyle(el()).getPropertyValue(key)])),
            keys,
        );
    const check = async (expected) => assert.deepEqual(await css(Object.keys(expected)), expected);
    for (const kind of ["view", "layer"]) {
        const values = {
            position: "absolute",
            display: "flex",
            "flex-direction": "row-reverse",
            "flex-wrap": "wrap-reverse",
            "align-items": "center",
            "align-self": "stretch",
            "justify-content": "space-around",
            "flex-grow": "2",
            "flex-shrink": "0",
            "overflow-x": "hidden",
            "overflow-y": "scroll",
            opacity: "0.7",
            cursor: "crosshair",
            "touch-action": "none",
            "pointer-events": "none",
        };
        await render(kind, {
            ...values,
            width: "10rem",
            height: "20vh",
            "max-width": "25vw",
            "max-height": "150",
            "min-height": "1vmin",
            "min-width": "2vmax",
            bottom: "4",
            right: "5",
            padding: "1 2 3 4",
            margin: "4px 5",
            "border-width": "1 2",
            "border-radius": "1 2 3 4",
            "flex-basis": "50%",
            gap: "5",
            "column-gap": "7",
            "row-gap": "3",
            order: "9",
            "backdrop-blur": "3",
            "backdrop-saturate": "0.5",
            tooltip: "Help",
        });
        await check({
            ...values,
            width: "160px",
            height: "120px",
            "max-width": "200px",
            "max-height": "150px",
            "min-height": "6px",
            "min-width": "16px",
            bottom: "4px",
            right: "5px",
            padding: "1px 2px 3px 4px",
            margin: "4px 5px",
            "border-width": "1px 2px",
            "border-radius": "1px 2px 3px 4px",
            "flex-basis": "50%",
            "column-gap": "7px",
            "row-gap": "3px",
            "z-index": "9",
            order: "0",
            "backdrop-filter": "blur(3px) saturate(0.5)",
        });
        assert.equal(await page.evaluate(() => el().title), "Help");
        await render(kind, {
            gap: "8",
            overflow: "clip",
            "pointer-events": "auto",
            display: "grid",
            hidden: true,
        });
        await check({
            display: "none",
            gap: "8px",
            overflow: "clip",
            "pointer-events": "auto",
            opacity: "1",
            "z-index": "auto",
            "border-width": "0px",
            padding: "0px",
            "backdrop-filter": "none",
        });
        assert.equal(await page.evaluate(() => el().title), "");
        await render(kind, {
            display: "grid",
            gap: "url(https://example.invalid)",
            position: "fixed",
            cursor: "url(x), auto",
            "min-width": "var(--guest)",
            "border-radius": "999; color:red",
            rotate: "1turn) scale(2",
            opacity: "Infinity",
        });
        await check({
            display: "grid",
            position: "static",
            cursor: "auto",
            "min-width": "0px",
            "border-radius": "0px",
            transform: "none",
            opacity: "1",
        });
        await render(kind, {
            "background-color": "hsl(120, 100%, 50%)",
            "background-gradient": "linear-gradient(red, rgba(0,0,0,0.5))",
            "border-color": "#123",
            "box-shadow": "0 3 4 rgba(0,0,0,0.5), inset red 0 2",
            outline: "hairline black, inset 2px white",
            "drop-shadow": "0 2px 10px blue",
        });
        await check({
            "background-color": "rgb(0, 255, 0)",
            "border-color": "rgb(17, 34, 51)",
            "background-image": "linear-gradient(rgb(255, 0, 0), rgba(0, 0, 0, 0.5))",
            "box-shadow":
                "rgb(0, 0, 0) 0px 0px 0px 1px, rgb(255, 255, 255) 0px 0px 0px 2px inset, rgba(0, 0, 0, 0.5) 0px 3px 4px 0px, rgb(255, 0, 0) 0px 2px 0px 0px inset",
            filter: "drop-shadow(rgb(0, 0, 255) 0px 2px 5px)",
        });
        const requests = [];
        page.on("request", (req) => requests.push(req.url()));
        for (const image of [
            "url(https://example.invalid/)",
            'linear-gradient(red,blue),image-set("https://example.invalid/")',
        ]) {
            await render(kind, { "background-gradient": image });
            await check({ "background-image": "none", "box-shadow": "none", filter: "none" });
        }
        assert.deepEqual(requests, []);
        const scroll = {
            width: "120",
            height: "80",
            overflow: "scroll",
            "default-scroll-x": "20",
            "default-scroll-y": "22",
        };
        const content = { "min-width": "280", "min-height": "240" };
        await render(kind, {}, content);
        // Defaults apply only at creation. Switch kind to recreate the element.
        await render("text", { content: "replace" });
        await render(kind, scroll, content);
        const read = () => page.evaluate(() => [el().scrollLeft, el().scrollTop]);
        assert.deepEqual(await read(), [20, 22]);
        await page.evaluate(() => el().scrollTo(36, 42));
        await render(kind, scroll, content);
        assert.deepEqual(await read(), [36, 42]);
        await render(kind, { ...scroll, "scroll-x": "7", "scroll-y": "11" }, content);
        assert.deepEqual(await read(), [7, 11]);
        await render(
            kind,
            { "border-radius": "24", width: "200", height: "120", padding: "4", "flex-direction": "column" },
            { height: "30", class: "rounded-concentric" },
        );
        const radii = () =>
            page.evaluate(async () => {
                await new Promise(requestAnimationFrame);
                const css = getComputedStyle(el().firstElementChild);
                return [css.borderTopLeftRadius, css.borderBottomRightRadius, css.clipPath];
            });
        assert.deepEqual(await radii(), ["15px", "15px", "none"]);
        await render(
            kind,
            { "border-radius": "24", width: "200", height: "120", padding: "4", "flex-direction": "column" },
            { height: "60", "clip-corners": true, "border-radius": "concentric(6px)" },
        );
        const [top, bottom, clip] = await radii();
        assert.deepEqual([top, bottom], ["20px", "6px"]);
        assert.match(clip, /round 20px 20px 6px 6px/);
        await render(
            kind,
            { "border-radius": "24", width: "200", height: "120", padding: "4", "flex-direction": "column" },
            { height: "60", class: "rounded-l-concentric" },
        );
        assert.deepEqual(await radii(), ["20px", "0px", "none"]);
        await page.evaluate(() => (el().style.padding = "8px"));
        await page.waitForFunction(
            () => getComputedStyle(el().firstElementChild).borderTopLeftRadius === "16px",
            null,
            { timeout: 1500 },
        );
    }
    for (const kind of ["view", "window", "layer"]) {
        await render(kind, {
            width: "100",
            height: "80",
            "translate-x": "50%",
            "translate-y": "-3",
            rotate: "0.5pi",
            scale: "2",
        });
        await check({
            transform:
                kind === "view"
                    ? "matrix(0, 2, -2, 0, 50, -3)"
                    : "matrix3d(0, 2, 0, 0, -2, 0, 0, 0, 0, 0, 2, 0, 50, -3, 0, 1)",
        });
        await render(kind, { "scale-x": "3", "scale-y": "4", rotate: "0.5tau" });
        await check({ transform: "matrix(-3, 0, 0, -4, 0, 0)" });
        if (kind !== "view") {
            await render(kind, {
                "translate-z": "10",
                "rotate-x": "90deg",
                "rotate-y": "0.5turn",
                "rotate-z": "100grad",
                "scale-z": "0.25",
                "transform-style": "preserve-3d",
            });
            await check({ "transform-style": "preserve-3d" });
            assert.equal(
                await page.evaluate(() => el().style.transform),
                "translate3d(0px, 0px, 10px) rotateZ(100grad) rotateY(0.5turn) rotateX(90deg) scale3d(1, 1, 0.25)",
            );
        }
        await render(kind, {});
        await check({ transform: "none" });
    }
    await render("window", {
        title: "Inspector",
        width: "160",
        height: "140",
        order: "3",
        "pointer-events": "none",
    });
    await check({ width: "160px", height: "140px", "z-index": "3", "pointer-events": "none" });
    assert.equal(await page.evaluate(() => el().title), "Inspector");
    await render("window", {});
    assert.equal(await page.evaluate(() => el().title), "");
    const childStyle = () =>
        page.evaluate(() => {
            const style = getComputedStyle(el().firstElementChild);
            return [
                style.height,
                style.paddingTop,
                style.paddingRight,
                style.paddingBottom,
                style.paddingLeft,
                style.display,
            ];
        });
    for (const kind of ["view", "layer"]) {
        const insets = { "safe-area": "30 0 16px", "safe-corners": "60 8 0 0" };
        await render(kind, insets, { class: "h-safe-top-or-toolbar-md px-safe-top-or-3 pb-safe-offset-1" });
        assert.deepEqual(await childStyle(), ["48px", "0px", "12px", "20px", "60px", "flex"]);
        await page.evaluate((k) => patchRoot(k, { device: "phone", "safe-area": "14 0 6" }), kind);
        assert.deepEqual(await childStyle(), ["66px", "14px", "12px", "10px", "12px", "flex"]);
        await page.evaluate((k) => patchRoot(k, {}), kind);
        assert.deepEqual(await childStyle(), ["48px", "0px", "12px", "4px", "12px", "flex"]);
    }
    await render("view", {}, { class: "desktop:hidden phone:h-10 phone:py-1" });
    assert.equal((await childStyle())[5], "none");
    await page.setViewportSize({ width: 390, height: 740 });
    await page.waitForFunction(() => getComputedStyle(el().firstElementChild).height === "40px", null, {
        timeout: 2000,
    });
    assert.deepEqual(await childStyle(), ["40px", "4px", "0px", "4px", "0px", "flex"]);
    await page.setViewportSize({ width: 800, height: 600 });
    await page.evaluate(() => (document.body.style.cssText = "width:700px;height:500px"));
    await render(
        "app-window",
        {
            "min-width": "420",
            "min-height": "300",
            width: "120px",
            height: "110px",
            decorations: "overlay",
            "bar-height": "toolbar-sm",
        },
        { class: "h-safe-top" },
    );
    await check({ width: "420px", height: "300px" });
    assert.equal((await childStyle())[0], "44px");
    await page.evaluate(() => (document.body.style.cssText = "width:360px;height:240px"));
    await check({ width: "360px", height: "240px" });
    await render("app-window", {
        "max-width": "280",
        "max-height": "180",
        width: "480px",
        height: "450px",
        decorations: "none",
    });
    await check({ width: "280px", height: "180px", "box-shadow": "none", "border-radius": "0px" });
    await render("app-window", { "fit-height": true, fixed: true, height: "450px" }, { height: "80px" });
    await check({ height: "80px" });
    await page.evaluate(() => (document.body.style.cssText = ""));
    await page.setViewportSize({ width: 390, height: 740 });
    await render(
        "view",
        { "safe-area": "3 5 7 11", "safe-corners": "15 25 13 21" },
        { class: "mx-safe-offset-2 inset-y-safe px-safe-bottom pb-safe-or-1.5 phone:h-control phone:w-16" },
    );
    assert.deepEqual(await childStyle(), ["34px", "0px", "13px", "7px", "21px", "flex"]);
    assert.deepEqual(
        await page.evaluate(() => {
            const css = getComputedStyle(el().firstElementChild);
            return [
                css.marginLeft,
                css.marginRight,
                css.width,
                el().firstElementChild.style.top,
                el().firstElementChild.style.bottom,
            ];
        }),
        ["19px", "13px", "64px", "3px", "7px"],
    );
    await page.evaluate(() => menuFixture());
    const menu = page.locator('[data-id="menu"]');
    assert.equal(await menu.evaluate((el) => el.parentElement.dataset.id), "side");
    await page.setViewportSize({ width: 800, height: 600 });
    await page.waitForSelector('[data-id="detail"] > [data-id="menu"]', { timeout: 2000 });
    await page.evaluate(() => safeFixture());
    const paddings = await page.evaluate(() =>
        ["middle", "child"].map(
            (id) => getComputedStyle(document.querySelector('[data-id="' + id + '"]')).padding,
        ),
    );
    assert.deepEqual(paddings, ["10px 0px 0px", "0px 0px 24px"]);
    console.log("View, layer and window layout checks passed");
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
