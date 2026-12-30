// Build filepad before running this standalone Playwright test.
const assert = require("node:assert/strict");
const path = require("node:path");
const {readFileSync} = require("node:fs");
const {chromium} = require("playwright");

async function broker(browser) {
    const page = await browser.newPage();
    await page.context().setOffline(true);
    await page.setContent("<main></main>");
    await page.addScriptTag({content:readFileSync(path.join(__dirname,"services.js"),"utf8")});
    const answer = await page.evaluate(async () => {
        const root = document.querySelector("main");
        let resolve;
        const service = browserServices(root,(ticket,code,payload) => {
            if (code !== 40 || ticket !== 8) throw new Error("Wrong reply ticket");
            resolve(JSON.parse(payload));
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
        await fallback(browser);
        console.log("Offline Filepad import, cancellation and download passed");
    } finally { await browser.close(); }
})().catch(e => { console.error(e); process.exitCode = 1; });
