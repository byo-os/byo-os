const assert = require("node:assert/strict");
const path = require("node:path");
const {chromium}=require("playwright");

async function run(browser) {
    const page=await browser.newPage({viewport:{width:360,height:660}});
    await page.setContent('<body data-theme="standard"><main style="width:100%"></main></body>');
    for(const file of ["dom.css","controls.css"]) await page.addStyleTag({path:path.join(__dirname,file)});
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR||"target","web-runtime.js")});
    await page.evaluate(()=>{
        window.events=[];
        const root=document.querySelector("main");
        const apply=window.apply=renderer(root,(...args)=>events.push(args),()=>0,null,(name)=>{
            const icon=document.createElement("span");
            icon.className="byo-icon";
            icon.dataset.icon=name;
            return icon;
        });
        const node=(kind,id,props,parent=null,children=[])=>({kind,id,props,parent,children,handle:id});
        window.patch=({sideTitle="Mailboxes",badge,number="7",extra=0,count=3,total=count,selected="1",compact="auto",explicit,missing,disabled,nested,level,tabs}={})=>{
            const header={heading:true,index:"0",label:"Bookmarks"};
            const entries=[node("source-item","r0",header,"list")];
            for(let i=1;i<count;i++) entries.push(node("source-item","r"+i,{label:"Page "+i,index:String(i),icon:i===missing?undefined:"doc",count:i===2?number:undefined,badge:i===2?badge:undefined,disabled:i===disabled?true:undefined,level:i===level?"1":undefined},"list"));
            const nav=(id,props,parent,children,sidebar)=>{
                const wide={sidebar:true,content:true,back:false};
                const narrow={sidebar:!selected,content:!!selected,back:!!selected};
                return {...node("navigation-view",id,{class:"flex-1",toolbar:"bar",...props},parent,children),navigation:{sidebar,wide:explicit?narrow:wide,compact:narrow,split:640,duration:0,reverse:false,edge:24}};
            };
            const tools=Array.from({length:extra},(_,i)=>node("button","b"+i,{label:"Tool "+i},"bar"));
            const nodes=[
                node("view","window",{class:"flex-col h-[600px]"},null,["bar","outer"]),
                node("toolbar","bar",{},"window",tools.map(t=>t.id)),...tools,
                nav("outer",{title:"Inbox","sidebar-title":sideTitle,compact,tabs,panes:explicit?(selected?"content":"sidebar"):undefined},"window",["side","detail"],"side"),
                node("view","side",{},"outer",["list"]),
                node("source-list","list",{count:String(total),selected},"side",entries.map(e=>e.id)),...entries,
                node("view","detail",{class:"flex-1"},"outer",nested?["inner"]:[])
            ];
            if (nested) nodes.push(nav("inner",{title:"Message"},"detail",["other","message"],"other"),node("view","other",{},"inner"),node("view","message",{},"inner"));
            apply({nodes,removed:nested?[]:["inner","other","message"]});
        };
    });
    const patch=opts=>page.evaluate(o=>patch(o),opts);
    const events=()=>page.evaluate(()=>events.splice(0).filter(e=>e[1]===13 || e[1]===5).map(e=>e.slice(0,e[1]===5?2:3)));
    const strip=page.locator(".byo-bottom-tabs:visible");
    const tabs=strip.locator("button");
    const title=page.locator(".byo-nav-head strong");
    const back=page.getByRole("button",{name:"Back",exact:true});
    await patch({});
    assert.equal(await tabs.count(),2);
    assert.equal(await tabs.nth(1).locator("small").textContent(),"7");
    assert.equal(await title.textContent(),"Inbox");
    assert.equal(await back.count(),0);
    const badge=tabs.nth(1).locator("small");
    assert.equal(await badge.getAttribute("data-count"),"");
    await patch({badge:"New"});
    assert.equal(await badge.textContent(),"New");
    assert.equal(await badge.getAttribute("data-count"),null);
    await patch({badge:""});
    assert.equal(await badge.textContent(),"7");
    await patch({number:"0"});
    assert.equal(await badge.count(),0);
    await patch({compact:"tabs",missing:2});
    assert.equal(await tabs.nth(1).locator(".byo-icon").count(),1);
    await patch({});
    await tabs.nth(1).click();
    assert.deepEqual(await events(),[["list",13,"2"]]);
    assert.equal(await tabs.nth(1).getAttribute("aria-current"),"page");
    for (const opts of [{total:4},{missing:2},{compact:"pages"},{tabs:"absent"},{count:7},{level:1},{disabled:1}]) {
        await patch(opts);
        assert.equal(await tabs.count(),0,JSON.stringify(opts));
    }
    await patch({nested:true,compact:"pages"});
    assert.equal(await title.textContent(),"Message");
    assert.equal(await back.count(),1);
    await back.click();
    assert.deepEqual(await events(),[["inner",5]]);
    await patch({count:7,compact:"tabs",tabs:"list"});
    assert.equal(await tabs.count(),5);
    await tabs.last().click();
    assert.equal(await title.textContent(),"Mailboxes");
    await page.locator("[data-id=r6]").click();
    assert.deepEqual(await events(),[["list",13,"6"]]);
    assert.equal(await back.count(),1);
    await back.click();
    assert.deepEqual(await events(),[]);
    assert.equal(await title.textContent(),"Mailboxes");
    await page.locator("[data-id=r6]").click();
    assert.deepEqual(await events(),[["list",13,"6"]]);
    assert.equal(await title.textContent(),"Inbox");
    // The app's own changes don't leave More, and its toolbar still fits.
    const wideBar={compact:"tabs",count:7,extra:5,sideTitle:"Mailboxes and folders"};
    const fits=()=>page.evaluate(()=>{const b=document.querySelector("[data-id=bar]");return !b.hasAttribute("data-tight") && b.scrollWidth<=b.clientWidth;});
    const refits=()=>page.evaluate(()=>{
        const bar=document.querySelector("[data-id=bar]");
        const state=()=>[...bar.querySelectorAll("[data-overflowed]")].map(e=>e.dataset.id).join();
        const before=state();
        apply({nodes:[],removed:[]});
        return [before,state()];
    });
    for(const step of [()=>tabs.last().click(),()=>tabs.first().click()]) {
        await patch({...wideBar,selected:"1"});
        await step();
        const [now,settled]=await refits();
        assert.equal(now,settled);
        assert.equal(await fits(),true);
    }
    await tabs.last().click();
    await patch({...wideBar,selected:"2"});
    assert.equal(await title.textContent(),wideBar.sideTitle);
    await tabs.first().click();
    assert.equal(await title.textContent(),"Inbox");
    await events();
    await patch({compact:"tabs",count:6,disabled:2,level:3});
    assert.deepEqual(await tabs.evaluateAll(els=>els.map(el=>el.value)),["1","4","5",""]);
    await patch({compact:"tabs",count:7,explicit:true,selected:"2"});
    await tabs.last().click();
    assert.deepEqual(await events(),[["outer",5]]);
    await patch({compact:"tabs",count:7,selected:"3"});
    await page.setViewportSize({width:800,height:660});
    await strip.waitFor({state:"hidden",timeout:2000});
    assert.equal(await title.count(),0);
    console.log("Compact tabs, More, shared headings and nested navigation passed");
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
