// Build filepad before running this standalone Playwright test.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function broker(browser) {
    const page = await browser.newPage();
    await page.context().setOffline(true);
    await page.setContent("<main></main>");
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    const answer = await page.evaluate(async () => {
        const root = document.querySelector("main");
        let resolve;
        const service = browserServices(root,(ticket,code,payload) => {
            if (code !== 40 || ticket !== 8) throw new Error("Wrong reply ticket");
            resolve(payload);
        });
        const ask = (kind,props,target = "host:files",id) => new Promise(done => {
            resolve = done;
            service({services:[{ticket:8,kind,target,props,id}]});
        });
        const denied = await ask("file-dialog",{},"","open");
        root.setAttribute("data-allow-files","");
        root.setAttribute("data-allow-links","");
        const unsupported = await ask("launch",{command:"noop"},"apps:opener");
        const invalid = await ask("open",{url:"javascript:void(0)"},"apps:opener");
        const arbitrary = await ask("read",{path:"/local/file"});
        const raw = new File([Uint8Array.of(0,1,255)],"bytes.dat");
        window.showOpenFilePicker = async () => [{name:raw.name,getFile:async()=>raw}];
        const {paths} = await ask("file-dialog",{mode:"open"},"","open");
        const bytes = await ask("read",{path:paths,encoding:"base64"});
        const readOnly = await ask("write",{path:paths,text:"x"});
        await ask("release",{path:paths});
        const stale = await ask("read",{path:paths});
        let written;
        window.showSaveFilePicker = async () => ({
            name:"bytes.dat", createWritable:async () => ({
                write:data => written = [...data], close:()=>{},
            }),
        });
        const save = await ask("file-dialog",{mode:"save"},"","save");
        await ask("write",{path:save.paths,base64:bytes.base64});
        const twice = await ask("write",{path:save.paths,text:"!"});
        const invalidSave = await ask("file-dialog",{mode:"save"},"","save");
        const malformed = await ask("write",{path:invalidSave.paths,base64:"?"});
        const replay = await ask("write",{path:invalidSave.paths,text:"!"});
        window.showSaveFilePicker = async () => { throw new DOMException("", "AbortError"); };
        const cancelled = await ask("file-dialog",{mode:"save"},"","save");
        return {denied,unsupported,invalid,arbitrary,written,readOnly,stale,twice,malformed,replay,cancelled};
    });
    assert.deepEqual(answer,{
        denied:{error:"denied"}, unsupported:{error:"unsupported"},
        invalid:{error:"denied"}, arbitrary:{error:"no-such-file"},
        written:[0,1,255], readOnly:{error:"denied"}, stale:{error:"no-such-file"},
        twice:{error:"no-such-file"},
        malformed:{error:"invalid-data"}, replay:{error:"no-such-file"},cancelled:{},
    });
    await page.close();
}

async function pickerOptions(browser) {
    const page=await browser.newPage();
    page.setDefaultTimeout(3000);
    await page.setContent('<main data-allow-files><section data-kind="app-window" data-id="w"></section><section data-kind="app-window" data-id="other"></section></main>');
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    await page.evaluate(()=>{
        const main=document.querySelector("main");
        const parent=main.firstElementChild;
        const other=main.lastElementChild;
        const folder={kind:"directory",name:"Top"};
        window.showDirectoryPicker=async()=>folder;
        window.dialogReplies=[];
        const service=browserServices(main,(_,code,payload)=>{if(code===40) dialogReplies.push(payload);});
        window.openDialog=(id,props)=>service({services:[{ticket:8,kind:"file-dialog",id,props}]});
        window.removeDialog=id=>service({removed:[id]});
        window.showOpenFilePicker=async options=>{
            window.checks=[options.startIn===folder,options.multiple,options.types[0].description,
                options.types[0].accept["application/octet-stream"],parent.inert,other.inert];
            return new Promise(resolve=>{ window.finishPicker=()=>resolve([]); });
        };
        openDialog("folder",{mode:"folder"});
    });
    await page.waitForFunction(()=>dialogReplies.length===1);
    await page.evaluate(()=>openDialog("pick",{parent:"w",folder:dialogReplies[0].paths,multiple:true,
        filter:"Pictures",filters:"Text:*.txt;Pictures:*.jpg *.png",accept:"Add"}));
    assert.deepEqual(await page.evaluate(()=>checks),[true,true,"Pictures",[".jpg",".png"],true,false]);
    await page.evaluate(()=>{removeDialog("pick");finishPicker();});
    assert.equal(await page.locator("section").first().evaluate(el=>el.inert),false);
    await page.evaluate(()=>openDialog("pick",{parent:"w",modeless:true,folder:"/not/granted",filters:"Images:*.png"}));
    assert.deepEqual(await page.evaluate(()=>checks),[false,false,"Images",[".png"],false,false]);
    await page.evaluate(()=>finishPicker());
    await page.waitForFunction(()=>dialogReplies.length===2);
    await page.evaluate(()=>{
        Object.defineProperty(navigator,"userActivation",{value:{isActive:false}});
        const main=document.querySelector("main");
        const service=browserServices(main,(_,code,payload)=>{if(code===40) dialogReplies.push(payload);},undefined,{});
        service({services:[{ticket:9,kind:"file-dialog",id:"scan",props:{parent:"w",mode:"folder",title:"Select Folder",accept:"Scan"}}]});
    });
    const dialog=page.getByRole("dialog",{name:"Select Folder"});
    await dialog.getByRole("button",{name:"Scan"}).waitFor();
    assert.equal(await page.locator("section").first().evaluate(el=>el.inert),true);
    await dialog.getByRole("button",{name:"Cancel"}).click();
    await page.waitForFunction(()=>dialogReplies.length===3);
    assert.deepEqual(await page.evaluate(()=>dialogReplies[2]),{});
    assert.equal(await page.locator("section").first().evaluate(el=>el.inert),false);
    await page.close();
}

async function folders(browser) {
    const page = await browser.newPage();
    page.setDefaultTimeout(3000);
    await page.context().setOffline(true);
    await page.setContent("<main data-allow-files></main>");
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    await page.evaluate(async () => {
        const root = document.querySelector("main");
        let resolve;
        window.events = [];
        const send = (_,code,data) => code === 40 ? resolve(data) : events.push(data);
        const service = browserServices(root,send);
        const apply = renderer(root,send,null,service.preview);
        window.ask = (kind,path) => new Promise(done => {
            resolve = done;
            service({services:[{ticket:1,kind,target:"host:files",props:{mode:"folder",path},id:kind==="file-dialog" ? "folder" : undefined}]});
        });
        const file = name => ({name,kind:"file",getFile:async()=>new File(["abc"],name)});
        const folder = (name,entries) => ({kind:"directory",name,async *values(){yield* entries;}});
        window.showDirectoryPicker = async () => folder("Top",[
            file(".hidden"),file("skip.png"),folder("Notes",[file("1.txt"),file("2.txt")]),
        ]);
        window.topGrant = (await ask("file-dialog")).paths;
        window.showGrid = () => apply({nodes:[{id:"grid",kind:"file-view",props:{path:topGrant,view:"grid","only-folders":true},
            handle:2,parent:null,children:[]}],removed:["files"]});
        apply({nodes:[{id:"files",kind:"file-browser",props:{path:topGrant,filter:"*.txt",multiple:true},
            handle:1,parent:null,children:[]}],removed:[]});
    });
    const button = name => page.getByRole("button",{name,exact:true});
    await button("Notes").waitFor();
    assert.equal(await page.locator(".file-list button").count(),1);
    await button("Notes").dblclick();
    await button("1.txt").click();
    await button("2.txt").click({modifiers:["ControlOrMeta"]});
    const [a,b] = await page.evaluate(() => events.at(-1)[1].split("\n"));
    assert.ok(a && b && a !== b);
    await button("1.txt").press("Enter");
    assert.deepEqual(await page.evaluate(() => events.at(-1)),["open",a,""]);
    assert.equal(await page.evaluate(async p => (await ask("read",p)).text,a),"abc");
    await button("Up").click();
    await button("Notes").waitFor();
    assert(await button("Up").isDisabled());
    await page.evaluate(() => showGrid());
    await button("Notes").waitFor();
    assert.equal(await page.locator(".file-list[data-grid] button").count(),1);
    await page.evaluate(() => ask("release",topGrant));
    assert.equal(await page.locator(".file-list").count(),0);
    assert.deepEqual(await page.evaluate(p => ask("read",p),b),{error:"no-such-file"});
    await page.close();
}

async function previews(browser) {
    const page = await browser.newPage();
    await page.context().setOffline(true);
    page.setDefaultTimeout(3000);
    await page.setContent("<main data-allow-files></main>");
    await page.addScriptTag({path:path.resolve(process.env.CARGO_TARGET_DIR || "target","web-runtime.js")});
    await page.evaluate(async () => {
        const root = document.querySelector("main");
        window.events = [];
        let resolve;
        const send = (ticket,code,data) => code === 40 ? resolve(data) : events.push(data ? data : [code]);
        const service = browserServices(root,send);
        window.apply = renderer(root,send,null,service.preview);
        window.ask = (kind,props,target="host:files") => new Promise(done => {
            resolve = done;
            service({services:[{ticket:1,kind,props,target,id:kind==="file-dialog" ? "d" : undefined}]});
        });
        const canvas = document.createElement("canvas");
        canvas.width = 7;
        canvas.height = 7;
        const png = await new Promise(done => canvas.toBlob(done));
        // One second of unsigned 8-bit mono silence.
        const wav = new Uint8Array(8044).fill(128);
        const view = new DataView(wav.buffer);
        for (const [i,s] of [[0,"RIFF"],[8,"WAVEfmt "],[36,"data"]]) wav.set(new TextEncoder().encode(s),i);
        for (const [i,n] of [[4,8036],[16,16],[24,8000],[28,8000],[40,8000]]) view.setUint32(i,n,true);
        for (const [i,n] of [[20,1],[22,1],[32,1],[34,8]]) view.setUint16(i,n,true);
        const files = [new File([png],"image.png",{type:"image/png"}),
            new File(["<b>literal</b>"],"name.txt",{type:"text/plain"}),
            new File([wav],"silence.wav",{type:"audio/wav"})];
        window.showOpenFilePicker = async () => files.map(file => ({name:file.name,getFile:async()=>file}));
        window.paths = (await ask("file-dialog",{multiple:true})).paths.split("\n");
        window.node = (kind,id,path,props={}) => ({kind,id,props:{path,...props},handle:1,parent:null,children:[]});
        apply({removed:[],nodes:[
            node("thumbnail","photo",paths[0]),node("file-preview","text",paths[1]),
            node("media-view","sound",paths[2],{events:"state",controls:true,volume:"0.4"}),
            node("file-preview","foreign","https://example.invalid/image.png"),
        ]});
    });
    await page.waitForFunction(() => document.querySelector("img")?.naturalWidth === 7);
    assert.equal(await page.locator("pre").textContent(),"<b>literal</b>");
    assert.equal(await page.locator("[data-id=foreign] img").count(),0);
    await page.waitForFunction(() => events.some(([state,,duration]) => state === "paused" && duration === 1));
    assert.equal(await page.locator("audio").evaluate(el => el.volume),0.4);
    await page.evaluate(() => apply({removed:[],nodes:[
        node("media-view","sound",paths[2],{playing:true,events:"state",controls:true}),
    ]}));
    await page.waitForFunction(() => events.some(([state]) => state === "playing"));
    await page.evaluate(() => apply({removed:[],nodes:[
        node("image-picker","crop",paths[0],{width:"32",height:"32",format:"png"}),
    ]}));
    await page.getByRole("button",{name:"Choose"}).click();
    await page.waitForFunction(() => events.some(e => e[1]==="image/png"));
    const [cropped,type,width,height] = await page.evaluate(() => events.find(e => e[1]==="image/png"));
    assert.deepEqual([type,width,height],["image/png",32,32]);
    await page.evaluate(path => apply({removed:["crop"],nodes:[
        node("annotation-view","marks",path,{tools:true}),
    ]}),cropped);
    await page.waitForFunction(() => events.some(([type]) => type==="image/png"));
    const rect = await page.locator("canvas").boundingBox();
    await page.mouse.move(rect.x+3,rect.y+3);
    await page.mouse.down();
    await page.mouse.move(rect.x+28,rect.y+28,{steps:5});
    await page.mouse.up();
    const data = await page.evaluate(() => events.find(e => e[1]===true)[0]);
    assert.match(data,/\+pen _ at=/);
    await page.getByText("Undo",{exact:true}).click();
    assert.deepEqual(await page.evaluate(() => events.find(e => e[2]===true)),["+page _ number=1",false,true]);
    await page.getByText("Redo",{exact:true}).click();
    const saved = await page.evaluate(data => ask("save",{data},"marks"),data);
    assert(saved.flattened);
    await page.evaluate(path => apply({removed:["marks"],nodes:[
        node("print-dialog","print",path),
    ]}),saved.path);
    await page.getByText("Print…",{exact:true}).waitFor();
    const pixel = await page.frameLocator("iframe").locator("canvas").evaluate(canvas =>
        canvas.getContext("2d").getImageData(15,15,1,1).data[3]);
    assert.equal(pixel,255);
    await page.evaluate(() => {
        document.querySelector("iframe").contentWindow.print = () => { window.printed = true; };
    });
    await page.getByText("Print…",{exact:true}).click();
    assert(await page.evaluate(() => window.printed));
    await page.evaluate(() => apply({removed:["print"],nodes:[]}));
    await page.evaluate(async () => {
        for (const path of paths) await ask("release",{path});
    });
    assert.equal(await page.locator("img,pre,audio").count(),0);
    await page.close();
}

async function fallback(browser) {
    const page = await browser.newPage({viewport:{width:390,height:700}});
    const errors = [];
    page.on("pageerror",e=>errors.push(e.message));
    page.setDefaultTimeout(5000);
    await page.context().setOffline(true);
    await page.addInitScript(() => {
        window.showOpenFilePicker = window.showSaveFilePicker = undefined;
    });
    const url = "https://filepad.test/";
    const file = path.join(process.env.CARGO_TARGET_DIR || "target","filepad.html");
    await page.route(url,request => request.fulfill({contentType:"text/html",body:readFileSync(file)}));
    await page.goto(url);
    const open = page.getByRole("button",{name:"Open…"});
    const save = page.getByRole("button",{name:"Save as…"});
    const field = page.getByRole("textbox");
    const choose = page.waitForEvent("filechooser");
    await open.click();
    const text = "North Coast\nCafé · 水";
    await (await choose).setFiles({name:"note.txt",mimeType:"text/plain",buffer:Buffer.from(text)});
    await page.getByText("note.txt",{exact:true}).waitFor();
    assert.equal(await field.inputValue(),text);
    const revised = text+"\nSunset Ridge";
    await field.fill(revised);
    await open.click();
    const goBack = page.getByRole("button",{name:"Go back"});
    await goBack.waitFor();
    assert(await goBack.evaluate(el=>el===document.activeElement));
    if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"alert.png")});
    for (const key of ["Enter","Escape"]) {
        await page.keyboard.press(key);
        await goBack.waitFor({state:"detached"});
        assert.equal(await field.inputValue(),revised);
        await open.click();
    }
    await goBack.click();
    assert.equal(await field.inputValue(),revised);
    if (process.env.SCREENSHOTS) await page.screenshot({path:path.join(process.env.SCREENSHOTS,"filepad.png")});
    page.once("dialog",d=>d.dismiss());
    await save.click();
    await page.getByText("Cancelled",{exact:true}).waitFor();
    assert.equal(await field.inputValue(),revised);
    page.once("dialog",d=>d.accept("walks.txt"));
    const downloaded = page.waitForEvent("download");
    await save.click();
    const result = await downloaded;
    assert.equal(result.suggestedFilename(),"walks.txt");
    assert.equal(readFileSync(await result.path(),"utf8"),revised);
    await page.getByText("Download requested",{exact:true}).waitFor();
    assert.deepEqual(errors,[]);
    await page.close();
}

(async () => {
    const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
    try {
        await broker(browser);
        console.log("File capability checks passed");
        await pickerOptions(browser);
        console.log("Dialog labels, parenting, aborts and directory grants passed");
        await folders(browser);
        console.log("Read-only folder checks passed");
        await previews(browser);
        console.log("Granted image, text and audio checks passed");
        await fallback(browser);
        console.log("Offline Filepad import, cancellation and download passed");
    } finally { await browser.close(); }
})().catch(e => { console.error(e); process.exitCode = 1; });
