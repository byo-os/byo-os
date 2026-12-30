// Test-only trace of the actual DOM adapter. No field values or IDs are retained.
const { writeFileSync } = require("node:fs");
const seen = new Map();

async function trace(page, url) {
    await page.exposeFunction("reportKeys", (keys) => {
        for (const key of keys) {
            const [app, path, state] = JSON.parse(key);
            if (!seen.has(app)) seen.set(app, new Map());
            const fields = seen.get(app);
            if (!fields.has(path) || state === "read") fields.set(path, state);
        }
    });
    await page.addInitScript(() => {
        const sent = new Set();
        window.traceNodes = (nodes) => {
            const app = document.querySelector("main")?.dataset.app;
            if (!app) return;
            const report = (path, state) => {
                const key = JSON.stringify([app, path, state]);
                if (!sent.has(key)) {
                    sent.add(key);
                    pending.push(key);
                    if (pending.length === 1) queueMicrotask(() => window.reportKeys(pending.splice(0)));
                }
            };
            const pending = [];
            for (const node of nodes) {
                const props = node.props;
                for (const key of Object.keys(props)) report(node.kind + "." + key, "sent");
                for (const key of ["class", "text-class", "content-class"]) {
                    if (typeof props[key] !== "string") continue;
                    for (const token of props[key].split(/\s+/)) if (token) report("class:" + token, "sent");
                }
                const read = (target, key) => {
                    if (Object.hasOwn(target, key)) report(node.kind + "." + key, "read");
                };
                node.props = new Proxy(props, {
                    get(target, key) {
                        read(target, key);
                        return Reflect.get(target, key);
                    },
                    has(target, key) {
                        read(target, key);
                        return Reflect.has(target, key);
                    },
                });
            }
        };
    });
    await page.route(url + "runtime.js", async (route) => {
        const response = await route.fetch();
        const source = await response.text();
        const marker = "apply(batch);";
        if (source.split(marker).length !== 2) throw Error("No unique renderer entry point");
        await route.fulfill({
            response,
            body: source.replace(marker, "window.traceNodes(batch.nodes); " + marker),
        });
    });
}
function save(file) {
    const rows = [...seen].sort().map(([app, fields]) => [app, Object.fromEntries([...fields].sort())]);
    writeFileSync(file, JSON.stringify(Object.fromEntries(rows), null, 2) + "\n");
}
module.exports = { trace, save };
