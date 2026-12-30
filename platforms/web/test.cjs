// Run after build.py with Playwright installed.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function checkCollections(browser) {
    const page = await browser.newPage();
    page.setDefaultTimeout(3000);
    await page.addStyleTag({path:path.join(__dirname,"dom.css")});
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    const wasm = path.resolve(process.env.CARGO_TARGET_DIR || "target","wasm32-unknown-unknown/release/examples/tally.wasm");
    await page.evaluate(async data => {
        const {instance} = await WebAssembly.instantiate(Uint8Array.from(atob(data),c=>c.charCodeAt(0)),{byo:{commit(){}}});
        window.events = [];
        window.apply = renderer(document.body,(...args) => events.push(args),null,null,iconService(document.body,instance.exports));
        window.node = (kind,id,props={},parent=null,children=[]) => ({kind,id,props,parent,children,handle:id});
        apply({removed:[],nodes:[
            node("web-view","mail",{html:'<h2 onclick="alert(1)">Title</h2><script>window.bad=true</script><img src="https://invalid.test/"><a href="file:///abc">Link</a>'}),
            node("window-sample","sample",{title:"Preview",width:"240"},null,["sample-text"]),
            node("text","sample-text",{content:"Inside"},"sample"),
            node("file-icon","image-icon",{type:"image/png"}),
            node("icon","symbol",{name:"not-found emoji:🦆"}),
            node("document-title","doc",{path:"/file.txt",edited:true}),
            {...node("share-bar","parts",{selectable:true,total:"100",legend:true}),options:[["a","25 blue Images"]]},
            {...node("tabs","sections",{},null,["/slot/sections/a","/slot/sections/b"]),options:[["a","General"],["b","Info"]]},
            node("view","/slot/sections/a",{},"sections"),
            node("view","/slot/sections/b",{},"sections"),
            node("source-list","places",{count:"4"},null,["heading","home","locked","inbox"]),
            node("source-item","heading",{index:"0",heading:true,collapsible:true,label:"Places"},"places"),
            node("source-item","home",{index:"1",label:"Home",detail:"Local"},"places"),
            node("source-item","locked",{index:"2",disabled:true,label:"Locked"},"places"),
            node("source-item","inbox",{index:"3",label:"Inbox",action:"Eject",badge:"12"},"places"),
            node("grid-view","grid",{width:"300px",height:"100px",count:"100","item-width":"100","item-height":"50"},null,["cell"]),
            node("list-item","cell",{index:"4"},"grid"),
            node("form-group","settings",{title:"Account",footer:"Private"},null,["row"]),
            node("form-row","row",{label:"Password",note:"Account credentials"},"settings",["pw"]),
            node("text-field","pw",{purpose:"password","default-value":"abc","read-only":true},"row"),
            node("button-group","edit",{},null,["one","two","three"]),
            node("button","one",{label:"One"},"edit"),
            node("button","two",{label:"Two",disabled:true},"edit"),
            node("button","three",{label:"Three"},"edit"),
            node("tab-view","docs",{new:true},null,["first","second"]),
            node("tab","first",{label:"First",fixed:true},"docs"),
            node("tab","second",{label:"Second"},"docs"),
            node("color-well","ink",{value:"#22446680",alpha:true}),
            node("color-dialog","colors",{title:"Colors"}),
        ]});
    },readFileSync(wasm,"base64"));
    const item = id => page.locator('[data-id="'+id+'"]');
    const last = () => page.evaluate(() => events.at(-1));
    assert.deepEqual(await page.evaluate(() => events.find(e => e[0]==="places")),["places",12,[0,3]]);
    assert.deepEqual(await page.evaluate(() => events.find(e => e[0]==="grid")),["grid",12,[0,14]]);
    await item("colors").getByText("Close").click();
    assert.deepEqual(await last(),["colors",1]);
    await page.evaluate(() => apply({removed:["colors"],nodes:[]}));
    assert.equal(await item("mail").locator("article").innerHTML(),"<h2>Title</h2>Link");
    assert.equal(await item("sample").textContent(),"PreviewInside");
    assert(await item("sample").evaluate(el => el.inert));
    await page.evaluate(() => apply({removed:[],nodes:[node("font-dialog","fonts",{modal:true,size:"18"})]}));
    await page.getByLabel("Font Family").selectOption("monospace");
    await page.getByLabel("Font Style").selectOption("Bold Italic");
    await page.getByRole("button",{name:"Choose",exact:true}).click();
    assert.deepEqual(await last(),["fonts",22,["select","monospace",18,700,true]]);
    await page.evaluate(() => apply({removed:["fonts"],nodes:[]}));
    await item("image-icon").locator('[data-icon="fd:image-x-generic"]').waitFor();
    assert.equal(await item("symbol").textContent(),"🦆");
    assert.equal(await item("doc").textContent(),"file.txtEdited");
    assert.equal(await item("parts").locator(".share-track > button").evaluate(el => el.style.width),"25%");
    await item("parts").getByText("Images").click();
    assert.deepEqual(await last(),["parts",3,"a"]);
    await item("sections").getByRole("tab",{name:"Info"}).click();
    assert.deepEqual(await last(),["sections",3,"b"]);
    assert(await item("/slot/sections/a").evaluate(el => el.hidden));
    assert(!(await item("/slot/sections/b").evaluate(el => el.hidden)));
    await item("home").click();
    await item("places").press("ArrowDown");
    assert.deepEqual(await last(),["places",13,"3"]);
    await item("inbox").getByText("Eject").click();
    assert.deepEqual(await last(),["inbox",0]);
    await item("heading").getByText("Places").click();
    assert.deepEqual(await last(),["heading",3,"true"]);
    assert(await item("home").isHidden());
    assert.deepEqual(await item("cell").evaluate(el => [el.offsetTop,el.offsetLeft,el.offsetWidth]),[50,100,100]);
    await item("cell").click();
    await item("grid").press("ArrowUp");
    assert.deepEqual(await last(),["grid",13,"1"]);
    await item("grid").press("Enter");
    assert.deepEqual(await last(),["grid",14,"1"]);
    await item("grid").evaluate(el => el.style.width = "200px");
    await page.waitForFunction(() => document.querySelector("[data-id=cell]").offsetTop === 100);
    assert.equal(await item("pw").getAttribute("type"),"password");
    assert.equal(await item("pw").inputValue(),"abc");
    assert(!(await item("pw").isEditable()));
    assert.match(await item("settings").textContent(),/AccountPasswordAccount credentialsPrivate/);
    await item("one").press("ArrowRight");
    assert.equal(await page.evaluate(() => document.activeElement.dataset.id),"three");
    await page.getByRole("tab",{name:"First"}).press("ArrowRight");
    assert.deepEqual(await last(),["second",0]);
    assert(await item("first").isHidden());
    await page.getByRole("button",{name:"Close Second"}).click();
    assert.deepEqual(await last(),["second",1]);
    await page.getByRole("button",{name:"New Tab"}).click();
    assert.deepEqual(await last(),["docs",0]);
    await page.evaluate(() => apply({removed:["second"],nodes:[node("tab-view","docs",{},null,["first"])]}));
    assert.equal(await item("first").evaluate(el => el.hidden),false);
    await item("ink").locator("input[type=color]").fill("#abcdef");
    assert.deepEqual(await last(),["ink",3,"#abcdef80"]);

    // Missing and out-of-order cells must stay under their own headers.
    await page.evaluate(() => apply({removed:[],nodes:[
        node("list-view","table",{columns:"name=File Name 240\nkind=Type 100\nsize=Size 80 right",
            count:"10",height:"120px",class:"w-full"},null,["row1"]),
        node("list-item","row1",{index:"1"},"table",["/slot/row1/size","/slot/row1/name"]),
        node("view","/slot/row1/size",{},"row1"),
        node("view","/slot/row1/name",{},"row1"),
    ]}));
    assert.deepEqual(await item("table").locator("header span").allTextContents(),["File Name","Type","Size"]);
    const size = item("/slot/row1/size");
    assert.equal(await size.evaluate(el => el.offsetLeft),340);
    assert.equal(await size.evaluate(el => getComputedStyle(el).justifyContent),"flex-end");
    assert.equal(await item("row1").evaluate(el => el.offsetTop),58);
    await page.setViewportSize({width:360,height:640});
    await page.locator("[data-table][data-folded]").waitFor();
    assert(await item("table").locator("header").isHidden());
    assert.equal(await item("row1").evaluate(el => el.offsetTop),60);
    assert(await size.evaluate(el => el.offsetTop > 0));
    await item("table").evaluate(el => el.style.height = "317px");
    await page.waitForFunction(() => document.querySelector("[data-id=row1]").offsetTop === 63);
    assert.equal(await item("table").evaluate(el => el.scrollHeight),634);
    await page.setViewportSize({width:960,height:640});
    await item("table").locator("header").waitFor();
    assert.equal(await size.evaluate(el => el.offsetLeft),340);
    await page.close();
}

async function checkTree(browser) {
    const page = await browser.newPage();
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    const result = await page.evaluate(() => {
        const root = document.body;
        const apply = renderer(root, () => {});
        const container = (id, children) => ({id, kind: "view", props: {}, parent: null, children});
        const child = {id: "x", kind: "text", props: {content: "<b>literal</b>"}, parent: "a", children: []};
        apply({nodes: [child, container("a", ["x"]), container("b", [])], removed: []});
        const original = root.querySelector("span");
        apply({nodes: [container("b", ["x"]), {...child, parent: "b"}], removed: ["a"]});
        const moved = original === root.querySelector('[data-id="b"] > span');
        apply({nodes: [{...child, parent: "b", kind: "button", props: {label: "OK"}}], removed: []});
        const replaced = !original.isConnected && root.querySelector("button").textContent === "OK";
        return [moved, replaced, original.textContent, original.childElementCount];
    });
    assert.deepEqual(result, [true, true, "<b>literal</b>", 0]);
    await page.addStyleTag({content: readFileSync(path.join(__dirname, "dom.css"), "utf8")});
    await page.evaluate(() => {
        window.events = [];
        window.renderPage = renderer(document.body, (handle,code,data) => events.push([handle,code,data]));
        window.scroller = {id:"page",handle:9,kind:"scroll-view",props:{class:"w-40 h-20 flex-col","default-scroll-y":"25"},parent:null,children:["long"]};
        renderPage({nodes:[scroller,{id:"long",kind:"view",props:{class:"h-80"},parent:"page",children:[]}],removed:[]});
    });
    await page.waitForFunction(() => events.some(([,code])=>code===18) && events.some(([,code])=>code===17),null,{timeout:3000});
    assert.deepEqual(await page.evaluate(() => events.find(([,code])=>code===17)),[9,17,[0,25]]);
    assert.equal(await page.evaluate(() => events.find(([,code])=>code===18)[2][3]),320);
    assert.deepEqual(await page.evaluate(() => {
        const el = document.querySelector('[data-id="page"]');
        el.scrollTop = 80;
        renderPage({nodes:[scroller],removed:[]});
        const kept = el.scrollTop;
        scroller.props["scroll-y"] = "12";
        renderPage({nodes:[scroller],removed:[]});
        return [kept,el.scrollTop];
    }),[80,12]);
    await page.close();
}

async function checkCalculator(browser, width) {
    const page = await browser.newPage({viewport:{width,height:780}, locale:"en-US"});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.context().setOffline(true);
    const output = path.resolve(process.env.CARGO_TARGET_DIR || "target", "calculator.html");
    const url = "https://calculator.test/";
    await page.route(url, request => request.fulfill({contentType:"text/html", body:readFileSync(output)}));
    await page.addInitScript(() => {
        Object.defineProperty(navigator,"clipboard",{value:{
            writeText: async text => { window.copied = text; },
            readText: async () => "2 * (3 + 4)",
        }});
        Object.defineProperty(navigator,"share",{value:async ({text}) => { window.shared = text; }});
    });
    page.setDefaultTimeout(4000);
    const item = id => page.locator('[data-id="'+id+'"]');
    const result = item("result");
    await page.goto(url);
    await item("key-6").waitFor();
    const shot = async name => {
        if (process.env.SCREENSHOTS) await page.screenshot({path: path.join(process.env.SCREENSHOTS,name+"-"+width+".png")});
    };
    for (const key of ["6", "multiply", "7", "equals"]) await item("key-"+key).click();
    assert.equal(await result.textContent(), "42");
    await shot("original");
    await page.keyboard.press("Control+c");
    assert.equal(await page.evaluate(() => window.copied),"42");
    const menu = async (group,name) => {
        await item("menus").locator(":scope > summary").click();
        const title = item("title-"+group);
        if (!(await title.evaluate(el=>el.open))) await title.locator("summary").click();
        await item("menu-"+name).click();
    };
    await menu("Edit","paste");
    await item("body").focus();
    await page.keyboard.press("Enter");
    assert.equal(await result.textContent(),"14");
    await page.keyboard.press("Control+b");
    await item("item-1").waitFor();
    assert.equal(await item("front").isHidden(),width<600);
    await item("item-1").click({button:"right"});
    await item("pop-copy-result").click();
    assert.equal(await page.evaluate(() => window.copied),"42");
    await item("do-use-result").click();
    assert.equal(await result.textContent(),"42");
    if (width >= 600) await item("do-tape").click();
    await item("mode").selectOption("scientific");
    await item("key-memory-add").click();
    assert(await item("key-memory-recall").isEnabled());
    await item("do-share").click();
    assert.match(await page.evaluate(()=>window.shared), /42/);
    await item("mode").selectOption("programmer");
    assert.equal(await item("key-sin").count(),0);
    await item("base-hex").click();
    await item("word").getByText("8",{exact:true}).click();
    await item("sign").click();
    await item("bit-0").click();
    assert.equal(await result.textContent(),"2B");
    await page.reload();
    await item("bit-0").waitFor();
    assert.equal(await item("mode").inputValue(),"programmer");
    assert.equal(await item("word").locator('[aria-pressed=true]').textContent(),"8");
    assert.equal(await result.textContent(),"2B");
    await shot("programmer");
    await item("mode").selectOption("regular");
    await item("body").focus();
    await page.keyboard.type("1200+34=");
    assert.equal(await result.textContent(),"1,234");
    await item("do-tape").click();
    await item("item-1").waitFor();
    await shot("history");
    await item("do-clear-tape").click();
    assert.equal(await page.getByRole("option").filter({hasText:"42"}).count(),0);
    await item("do-tape").click();
    await menu("View","toolbar");
    await page.getByRole("checkbox",{name:"Copy", exact:true}).check();
    await page.getByRole("button",{name:"Done"}).click();
    assert(await item("do-copy").isVisible());
    assert.deepEqual(errors,[]);
    await page.close();
}

async function checkCompact(browser, width) {
    const page = await browser.newPage({viewport:{width,height:780}});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.context().setOffline(true);
    const output = path.resolve(process.env.CARGO_TARGET_DIR || "target", "compact.html");
    await page.setContent(readFileSync(output, "utf8"));
    page.setDefaultTimeout(4000);
    const button = name => page.getByRole("button",{name, exact:true});
    const field = page.getByRole("textbox");
    const result = page.locator("[data-id=result]");
    for (const key of ["6", "×", "7", "="]) await button(key).click();
    assert.equal(await result.textContent(), "42");
    await field.fill("1200+34");
    await field.press("Enter");
    assert.equal(await result.textContent(), "1,234");
    assert.equal(await field.inputValue(), "");
    if (process.env.SCREENSHOTS) await page.screenshot({path: path.join(process.env.SCREENSHOTS, "compact-" + width + ".png")});
    await button("Display").click();
    await page.getByRole("checkbox").uncheck();
    await page.getByRole("slider").press("ArrowLeft");
    await button("Done").click();
    assert.equal(await result.textContent(), "1234");
    assert.equal(await result.evaluate(el => el.style.fontSize), "44px");
    const menu = page.locator("summary");
    await menu.click();
    await button("Scientific").click();
    assert.equal(await button("sin").count(), 1);
    await button("M+").click();
    await field.fill("sqrt(81)");
    await button("Calculate").click();
    assert.equal(await result.textContent(), "9");
    assert(await button("MR").isEnabled());
    await menu.click();
    await button("Programmer").click();
    assert.equal(await button("sin").count(), 0);
    await field.fill("F+1");
    await field.press("Enter");
    assert.equal(await result.textContent(), "10");
    await menu.click();
    await button("Basic").click();
    assert.equal(await button("XOR").count(), 0);
    assert.equal(await result.textContent(), "16");
    assert.deepEqual(errors, []);
    await page.close();
}

async function checkNavigation(browser) {
    const page = await browser.newPage({viewport:{width:375, height:720}});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(4000);
    await page.context().setOffline(true);
    const file = path.resolve(process.env.CARGO_TARGET_DIR || "target", "trails.html");
    const url = "https://trails.test/";
    await page.route(url, request => request.fulfill({contentType:"text/html", body:readFileSync(file)}));
    await page.goto(url);
    const back = page.getByRole("button", {name:"Back"});
    const title = page.locator("[data-id=name]");
    const index = page.locator("[data-id=index]");
    const length = () => page.evaluate(() => history.length);
    const route = hash => page.waitForFunction(h => location.hash === h, hash);
    await index.waitFor();
    const start = await length();
    assert(await title.isHidden());
    await page.locator("[data-id=cove]").click();
    await route("#/cove");
    assert.equal(await title.textContent(), "Fern Cove");
    assert(await index.isHidden());
    await page.setViewportSize({width:960,height:640});
    await index.waitFor();
    assert(await back.isHidden());
    assert.equal(await length(), start + 1);
    await page.locator("[data-id=ridge]").click();
    await route("#/ridge");
    if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"trails-web.png")});
    await page.goBack();
    await route("#/cove");
    assert.equal(await title.textContent(), "Fern Cove");
    await page.goForward();
    await route("#/ridge");
    assert.equal(await title.textContent(), "Sunset Ridge");
    await page.reload();
    await title.waitFor();
    assert.equal(await title.textContent(), "Sunset Ridge");
    assert.equal(await length(), start + 2);
    await page.setViewportSize({width:375,height:720});
    await back.click();
    await route("#/");
    await index.waitFor();
    await page.goForward();
    await route("#/cove");
    assert.equal(await title.textContent(), "Fern Cove");
    await page.goto(url + "#/dunes");
    await route("#/dunes");
    assert.equal(await title.textContent(), "Sand Dunes");
    await back.click();
    await route("#/");
    assert(await index.isVisible());
    await page.locator("[data-id=cove]").click();
    await route("#/cove");
    await page.keyboard.press("Control+[");
    await route("#/");
    assert(await index.isVisible());
    await page.goto(url + "#/unknown");
    await route("#/");
    assert(await index.isVisible());
    await page.locator("[data-id=ridge]").click();
    await page.locator("[data-id=gear]").click();
    await route("#/ridge?tips=gear");
    await page.reload();
    const items = page.locator("[data-id=items]");
    await items.waitFor();
    assert.equal(await title.textContent(), "Sunset Ridge");
    await page.goBack();
    await route("#/ridge");
    assert(await items.isHidden());
    assert.equal(await title.textContent(), "Sunset Ridge");
    await page.goForward();
    await route("#/ridge?tips=gear");
    assert(await items.isVisible());
    if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"trails-multi.png")});
    await page.locator("[data-id=close-gear]").click();
    await route("#/ridge");
    assert.deepEqual(errors, []);
    await page.close();
}

async function checkPathHistory(browser) {
    const page = await browser.newPage();
    await page.context().setOffline(true);
    await page.route("https://routes.test/**", req => req.fulfill({body:"<main></main>",contentType:"text/html"}));
    await page.goto("https://routes.test/mail?lang=en");
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    const result = await page.evaluate(() => {
        let checkpoint = 0;
        const coordinator = routeHistory(() => {}, true, token => {
            window.restored = token;
            return true;
        });
        const nav = (name, route, operation) => ({
            id:name, navigation:{}, props:{name, route}, operation,
        });
        const batch = (...nodes) => coordinator.commit({nodes,removed:[],checkpoint:++checkpoint},false);
        batch(nav("primary","/mail"), nav("chat","/"));
        coordinator.start();
        const before = history.length;
        batch(nav("chat","alice & bob","push"),nav("primary","/mail/42","push"));
        const url = location.pathname + location.search;
        const pushed = history.length - before;
        batch(nav("chat","alice","replace"));
        const replaced = history.length - before;
        batch(nav("chat","alice","push"));
        const duplicate = history.length - before;
        window.removeChat = () => coordinator.commit({nodes:[],removed:["chat"]},false);
        return {url, pushed, replaced, duplicate};
    });
    assert.deepEqual(result,{url:"/mail/42?lang=en&chat=alice+%26+bob",pushed:1,replaced:1,duplicate:2});
    page.setDefaultTimeout(4000);
    await page.goBack();
    await page.waitForFunction(() => window.restored === 3);
    await page.goForward();
    await page.waitForFunction(() => window.restored === 4);
    await page.evaluate(() => window.removeChat());
    assert.equal(new URL(page.url()).search,"?lang=en");
    await page.close();
}

async function checkGestures(browser) {
    const page = await browser.newPage({viewport:{width:375,height:720},hasTouch:true});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    const file = path.resolve(process.env.CARGO_TARGET_DIR || "target", "trails.html");
    await page.context().setOffline(true);
    await page.route("https://gestures.test/", req => req.fulfill({contentType:"text/html", body:readFileSync(file)}));
    page.setDefaultTimeout(4000);
    await page.goto("https://gestures.test/");
    const title = page.locator("[data-id=name]");
    const deck = page.locator("[data-id=trails] > div");
    const count = () => page.evaluate(() => history.length);
    const animations = () => deck.evaluate(el => el.getAnimations({subtree:true}).length);
    const select = () => page.locator("[data-id=cove]").click();
    const wait = () => page.waitForFunction(() => document.getAnimations().length === 0);
    assert(await deck.evaluate(el => { el.querySelector("[data-id=cove]").click(); return el.getAnimations({subtree:true}).length > 0; }));
    await wait();
    const start = await count();
    const rect = await deck.boundingBox();
    const y = rect.y + 100;
    const drag = async (dx,dy=0,x=rect.x+6) => {
        await page.mouse.move(x,y);
        await page.mouse.down();
        await page.mouse.move(x+dx,y+dy,{steps:6});
    };
    await drag(52);
    assert.equal(await deck.locator("[data-preview][inert]").count(),1);
    await page.mouse.up();
    await wait();
    await drag(152,0,rect.x+70);
    await page.mouse.up();
    await drag(120,175);
    await page.mouse.up();
    await drag(155);
    await page.keyboard.press("Escape");
    await page.mouse.up();
    await wait();
    assert.equal(await count(),start);
    assert(await title.isVisible());
    assert.equal(await deck.locator("[data-preview]").count(),0);
    await drag(155);
    await page.setViewportSize({width:880,height:720});
    await deck.locator(":scope > [data-sidebar]:not([data-preview])").waitFor();
    await page.mouse.up();
    assert.equal(await animations(),0);
    await page.setViewportSize({width:375,height:720});
    await page.getByRole("button",{name:"Back"}).waitFor();
    await drag(162);
    await page.mouse.up();
    await page.waitForFunction(() => location.hash === "#/");
    assert(await title.isHidden());
    await wait();
    await page.emulateMedia({reducedMotion:"reduce"});
    await select();
    assert.equal(await animations(),0);
    const session = await page.context().newCDPSession(page);
    const touch = (type,x) => session.send("Input.dispatchTouchEvent",{
        type,touchPoints:x ? [{x,y}] : [],
    });
    for (const end of ["touchCancel","touchEnd"]) {
        await touch("touchStart",rect.x+5);
        for (const offset of [22,55,95,155]) await touch("touchMove",rect.x+offset);
        await touch(end);
        if (end === "touchCancel") assert(await title.isVisible());
    }
    await page.waitForFunction(() => location.hash === "#/");
    assert.equal(await animations(),0);
    assert.deepEqual(errors,[]);
    await page.close();
}

async function test() {
    const browser = await chromium.launch({executablePath: process.env.CHROMIUM});
    try {
        await checkCollections(browser);
        await checkGestures(browser);
        await checkTree(browser);
        await checkNavigation(browser);
        await checkPathHistory(browser);
        for (const width of [360, 1280]) {
            const page = await browser.newPage({viewport: {width, height: 780}});
            const errors = [];
            page.on("pageerror", e => errors.push(e.message));
            await page.context().setOffline(true);
            const target = process.env.CARGO_TARGET_DIR || "target";
            await page.setContent(readFileSync(path.resolve(target, "tally.html"), "utf8"));
            page.setDefaultTimeout(3000);
            assert.deepEqual(errors, []);
            const count = page.locator("[data-id=count]");
            const button = name => page.getByRole("button", {name, exact: true});
            assert.equal(await count.textContent(), "0");
            assert(await button("Reset").isDisabled());
            await button("Increase").press("Enter");
            assert.equal(await count.textContent(), "1");
            assert(await button("Increase").evaluate(el => el === document.activeElement));
            await button("5").click();
            await button("Decrease").click();
            assert.equal(await count.textContent(), "-4");
            await button("10").click();
            await button("Increase").click();
            assert.equal(await count.textContent(), "6");
            assert.equal(await page.locator("[aria-pressed=true]").textContent(), "10");
            assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
            if (process.env.SCREENSHOTS) await page.screenshot({path: path.join(process.env.SCREENSHOTS, width + ".png")});
            const window = page.locator("section");
            assert.equal((await window.boundingBox()).width, width);
            assert.equal((await window.boundingBox()).height, 780);
            await page.setViewportSize({width: 800, height: 620});
            assert.equal((await window.boundingBox()).height, 620);
            await button("Reset").click();
            const dialog = page.getByRole("dialog");
            assert(await dialog.isVisible());
            assert((await dialog.boundingBox()).width < 800);
            await page.keyboard.press("Escape");
            assert.equal(await dialog.count(), 0);
            assert.equal(await count.textContent(), "6");
            await button("Reset").click();
            await button("Cancel").click();
            assert.equal(await count.textContent(), "6");
            await button("Reset").click();
            await button("Reset count").click();
            assert.equal(await count.textContent(), "0");
            assert(await button("Reset").isDisabled());
            assert.deepEqual(errors, []);
            await page.close();
            await checkCalculator(browser, width);
            await checkCompact(browser, width);
            console.log("Passed at width", width);
        }
    } finally {
        await browser.close();
    }
}
test().catch(error => { console.error(error); process.exitCode = 1; });
