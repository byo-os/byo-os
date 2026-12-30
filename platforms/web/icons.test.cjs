// Exercise the compiled host and real WASM resolver with an intercepted CDN.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function check(browser) {
    const page = await browser.newPage();
    const errors = [], requests = [];
    page.on("pageerror", error => errors.push(error.message));
    page.setDefaultTimeout(4000);
    const target = process.env.CARGO_TARGET_DIR || "target";
    const base = "https://assets.test/version/";
    const headers = {"Access-Control-Allow-Origin":"*"};
    const core = JSON.parse(readFileSync(path.join(__dirname,"icons/core.json")));
    const png = Buffer.from(core["Nudge/sf"].star.split(",")[1],"base64");
    let complete;
    const held = new Promise(resolve => { complete = resolve; });
    await page.route("https://**/*", async route => {
        const url = route.request().url();
        if (url === "https://app.test/") return route.fulfill({contentType:"text/html",
            body:'<main data-icon-base="https://assets.test/version"></main>'});
        requests.push(url);
        if (url === base+"Nudge/sf/index.json") return route.fulfill({headers,json:{
            custom:"a.png",alias:"a.png",broken:"missing.png",escape:"../bad.png",slow:"slow.png",
        }});
        if (url === base+"Nudge/sf/slow.png") await held;
        if ([base+"Nudge/sf/a.png",base+"Nudge/sf/slow.png"].includes(url))
            return route.fulfill({headers,contentType:"image/png",body:png});
        return route.fulfill({headers,status:404});
    });
    await page.goto("https://app.test/");
    await page.addStyleTag({path:path.join(__dirname,"dom.css")});
    await page.addScriptTag({path:path.resolve(target,"web-runtime.js")});
    const wasm = path.resolve(target,"wasm32-unknown-unknown/release/examples/tally.wasm");
    await page.evaluate(async data => {
        const {instance} = await WebAssembly.instantiate(Uint8Array.from(atob(data),c=>c.charCodeAt(0)),{byo:{commit(){}}});
        const root = document.querySelector("main");
        const icons = iconService(root,instance.exports);
        const apply = renderer(root,()=>{},null,null,icons);
        window.draw = (id,name,children=[]) => apply({removed:[],nodes:[
            {kind:"icon",id,props:{name},parent:null,children},
            ...children.map(key=>({kind:"text",id:key,props:{content:"Fallback"},parent:id,children:[]})),
        ]});
        const replies = new Map();
        const service = browserServices(root,(ticket,code,reply) => {
            if (code !== 40) throw new Error("Wrong service code");
            replies.get(ticket)(reply);
        },icons);
        window.ask = (kind,props) => new Promise(resolve => {
            const ticket = replies.size;
            replies.set(ticket,resolve);
            service({services:[{kind,props,target:"icons:all",ticket}]});
        });
        draw("one","sf:custom",["hidden"]);
        draw("two","sf:alias");
        draw("three","sf:broken emoji:🦆");
        draw("four","sf:escape sf:../../bad",["visible"]);
        draw("five","sf:slow");
        draw("six","fd:go-previous");
    },readFileSync(wasm,"base64"));
    const item = id => page.locator('[data-id="'+id+'"]');
    await item("one").locator('[data-icon="sf:custom"]').waitFor();
    await item("two").locator('[data-icon="sf:alias"]').waitFor();
    await item("three").getByText("🦆").waitFor();
    await item("six").locator('[data-icon="sf:chevron.left"]').waitFor();
    assert(await item("hidden").isHidden());
    assert(await item("visible").isVisible());
    await page.evaluate(() => draw("five","sf:star"));
    complete();
    const star = item("five").locator('[data-icon="sf:star"]');
    await star.waitFor();
    const info = await page.evaluate(() => ask("icon",{name:"sf:custom"}));
    assert.equal(info.same,"alias");
    const picture = await page.evaluate(() => ask("picture",{name:"sf:custom",size:"20"}));
    assert.equal(picture.width,"20");
    assert.match(picture.data,/^iVBOR/);
    const tinted = await page.evaluate(() => {
        document.querySelector("main").style.accentColor = "#aa2222";
        return ask("picture",{name:"sf:custom",size:"20",accent:true});
    });
    assert.notEqual(tinted.data,picture.data);
    const list = await page.evaluate(() => ask("icons",{set:"sf"}));
    assert(list.text.split("\n").includes("custom\t\t0"));
    assert.match((await page.evaluate(() => ask("icons",{set:"mime"}))).text,/image\/png\timage/);
    await page.evaluate(() => document.querySelector("main").dataset.theme = "paper");
    await page.waitForFunction(() => document.querySelector('[data-id="five"] .byo-icon').style.maskImage);
    assert.equal(await star.count(),1);
    assert.equal(requests.filter(url => url === base+"Nudge/sf/a.png").length,1);
    assert.equal(requests.filter(url => url === base+"Nudge/sf/index.json").length,1);
    assert(requests.every(url=>url.startsWith(base) && !url.includes("bad")));
    assert.deepEqual(errors,[]);
    await page.close();
}

(async () => {
    const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
    try { await check(browser); console.log("Icon lookup, caching, fallbacks and PNG export passed"); }
    finally { await browser.close(); }
})().catch(error => {console.error(error); process.exitCode=1;});
