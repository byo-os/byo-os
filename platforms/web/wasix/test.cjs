// Exercise exported pages on their own origin, with a fresh sandbox per case.
const { chromium } = require("playwright");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { join } = require("node:path");
const { writeFileSync, existsSync, readdirSync } = require("node:fs");

async function test(browser, url, name) {
    const page = await browser.newPage({ viewport: { width: 1080, height: 760 } });
    if (process.env.BYO_WEB_TRACE) await require("./audit.cjs").trace(page, url);
    page.setDefaultTimeout(8000);
    const errors = [];
    let fatal;
    let check = "launch";
    const record = (msg) => {
        if (errors.length < 4) errors.push(msg.slice(0, 240));
    };
    page.on("pageerror", (e) => {
        fatal = e;
        record(e.message);
    });
    page.on("console", (m) => {
        if (["warning", "error"].includes(m.type())) record(m.text());
    });
    try {
        if (
            ["viewer", "editor", "disk-utility", "player", "contacts", "reader", "font-book"].includes(name)
        ) {
            // Real browser input, with deterministic in-memory files.
            await page.addInitScript(() => {
                window.showOpenFilePicker = undefined;
            });
        }
        if (name === "disk-usage" || name === "explorer" || name === "photos") {
            await page.addInitScript((app) => {
                window.showDirectoryPicker = async () => ({
                    name: "Sample",
                    kind: "directory",
                    async *values() {
                        if (app === "photos") {
                            const canvas = document.createElement("canvas");
                            canvas.width = 240;
                            canvas.height = 180;
                            canvas.getContext("2d").fillRect(0, 0, 240, 180);
                            const blob = await new Promise((resolve) => canvas.toBlob(resolve));
                            yield {
                                kind: "file",
                                name: "portrait.png",
                                getFile: async () => new File([blob], "portrait.png", { type: "image/png" }),
                            };
                            return;
                        }
                        if (app === "explorer")
                            yield {
                                kind: "directory",
                                name: "Subfolder",
                                async *values() {
                                    yield {
                                        kind: "file",
                                        name: "nested.txt",
                                        getFile: async () => new File(["sample text"], "nested.txt"),
                                    };
                                },
                            };
                        yield {
                            kind: "file",
                            name: "demo.txt",
                            getFile: async () => new File(["a".repeat(2048)], "demo.txt"),
                        };
                    },
                });
            }, name);
            page.on("dialog", (d) => (d.type() === "prompt" ? d.accept("renamed.txt") : d.accept()));
        }
        if (["character-map", "color-meter", "clipboard-history", "device-info"].includes(name))
            await page.addInitScript(() =>
                Object.defineProperty(navigator, "clipboard", {
                    value: {
                        writeText: async (text) => {
                            window.copied = text;
                        },
                    },
                }),
            );
        if (name === "screenshot")
            await page.addInitScript(() => {
                navigator.mediaDevices.getDisplayMedia = async () => {
                    const canvas = document.createElement("canvas");
                    canvas.width = 64;
                    canvas.height = 32;
                    canvas.getContext("2d").fillRect(0, 0, 64, 32);
                    window.fixture = canvas.captureStream(5);
                    return window.fixture;
                };
            });
        if (["camera", "audio-recorder"].includes(name))
            await page.addInitScript(() => {
                let first = true;
                navigator.mediaDevices.getUserMedia = async (constraints) => {
                    if (first) {
                        first = false;
                        throw new DOMException("Denied", "NotAllowedError");
                    }
                    if (constraints.video) {
                        const canvas = document.createElement("canvas");
                        canvas.width = canvas.height = 64;
                        canvas.getContext("2d").fillRect(0, 0, 64, 64);
                        window.fixture = canvas.captureStream(10);
                    } else {
                        const context = new AudioContext();
                        const output = context.createMediaStreamDestination();
                        const oscillator = context.createOscillator();
                        oscillator.connect(output);
                        oscillator.start();
                        window.fixture = output.stream;
                        window.sound = context;
                    }
                    return window.fixture;
                };
            });
        await page.goto(url + name + ".html");
        await page.waitForSelector("main[data-process=failed],main[data-process=exited],main [data-kind]", {
            state: "attached",
        });
        await page.waitForTimeout(300);
        const main = page.locator("main");
        if (name === "screenshot") await main.getByText("Take Screenshot…").waitFor();
        if ((await main.getAttribute("data-process")) !== (name === "screenshot" ? "capture" : "running"))
            throw Error(await main.innerText());
        await main.locator("[data-kind]:visible").first().waitFor();
        if (["camera", "audio-recorder"].includes(name)) {
            check = name === "camera" ? "still photo" : "record and trim";
            const camera = name === "camera";
            const start = main.getByText(camera ? "Start Camera" : "Record", { exact: true });
            await start.click();
            await main.getByText("Access was canceled or denied.").waitFor();
            await start.click();
            const stop = main.getByText(camera ? "Take Photo" : "Stop Recording", { exact: true });
            await stop.waitFor();
            // On a busy computer, sound can begin later than the clock.
            if (!camera)
                await page.waitForFunction(
                    (from) => window.sound.currentTime >= from + 0.95,
                    await page.evaluate(() => window.sound.currentTime),
                );
            await stop.click();
            await page.waitForFunction(() =>
                window.fixture.getTracks().every((track) => track.readyState === "ended"),
            );
            if (!camera) {
                await main.getByLabel("End (seconds)").fill("0.3");
                await main.getByText("Trim", { exact: true }).click();
                await main.getByText("Recording trimmed.").waitFor();
                await main.locator("audio").evaluate((el) => el.play());
                await page.waitForFunction(() => document.querySelector("audio").ended);
            }
            const download = page.waitForEvent("download");
            await main.getByText(camera ? "Download Photo" : "Download Recording").click();
            const bytes = require("node:fs").readFileSync(await (await download).path());
            if (
                camera
                    ? bytes.subarray(1, 4).toString() !== "PNG"
                    : bytes.subarray(0, 4).toString() !== "RIFF" ||
                      bytes.length !== 44 + 13230 * bytes.readUInt16LE(32)
            )
                throw Error("Bad capture");
        }
        if (name === "screenshot") {
            check = "capture and download";
            await main.getByText("Take Screenshot…").click();
            const download = page.waitForEvent("download");
            await main.getByText("Download Screenshot").click();
            const bytes = require("node:fs").readFileSync(await (await download).path());
            if (bytes.subarray(1, 4).toString() !== "PNG") throw Error("Bad screenshot");
            await page.waitForFunction(() => window.fixture.getVideoTracks()[0].readyState === "ended");
        }
        const menu = async (label) => {
            const item = main.locator("button[data-kind=menu-item]").filter({ hasText: label }).first();
            await item.evaluate((el) => {
                for (let p = el.parentElement; p; p = p.parentElement)
                    if (p instanceof HTMLDetailsElement) p.open = true;
            });
            await item.click();
        };
        const saveAndReload = async () => {
            await page.locator(".session-files:not([open]) summary").click();
            await page.getByText("Save App Data in This Browser").click();
            await page.getByText(/Saved a copy/).waitFor();
            await page.reload();
        };
        if (name === "help" || name === "licenses") {
            check = name === "help" ? "search guides" : "open package license";
            const help = name === "help";
            await main
                .getByPlaceholder("Search", { exact: true })
                .first()
                .fill(help ? "Notes" : "serde_json");
            const row = main
                .locator("[data-kind=list-item]")
                .filter({ hasText: help ? /^Notes/ : /serde_json/ })
                .first();
            await row.dblclick();
            if (help)
                await main
                    .locator("[data-kind=text]:visible")
                    .filter({ hasText: /Write a note|Notes saves by itself/ })
                    .first()
                    .waitFor();
            else
                await page.waitForFunction(() =>
                    Array.from(document.querySelectorAll("textarea")).some((el) =>
                        el.value.includes("License"),
                    ),
                );
        }
        if (name === "explorer") {
            check = "rename folder copy";
            await main.getByText("Import Folder…", { exact: true }).first().click();
            await main.getByText("Subfolder", { exact: true }).first().click();
            await main.getByText("nested.txt").waitFor();
            await main.getByText("Rename…", { exact: true }).first().click();
            await main.getByText("renamed.txt").waitFor();
            await main.getByText("Up", { exact: true }).first().click();
            await main.getByText("demo.txt", { exact: true }).waitFor();
            await page.locator(".session-files summary").click();
            const download = page.waitForEvent("download");
            await page.getByText("Download renamed.txt").click();
            const bytes = require("node:fs").readFileSync(await (await download).path(), "utf8");
            if (bytes !== "sample text") throw Error("Renamed copy changed");
        }
        if (name === "reader") {
            check = "restore EPUB chapter";
            const shelf = main.locator("[data-kind=source-item]").filter({ hasText: "Books" }).first();
            await shelf.click();
            const chooser = page.waitForEvent("filechooser").catch(() => null);
            await menu(/^Add Books/);
            const input = await chooser;
            if (!input) throw Error("Missing book picker");
            await input.setFiles({
                name: "test.epub",
                mimeType: "application/epub+zip",
                buffer: require("node:child_process").execFileSync("python3", [join(__dirname, "book.py")]),
            });
            const book = main.locator("[data-id=book-0]");
            await book.dblclick();
            await main.getByText("First passage", { exact: true }).first().waitFor();
            await menu(/^Next Chapter/);
            await main.getByText("Second passage", { exact: true }).first().waitFor();
            await page.waitForTimeout(900);
            await saveAndReload();
            await shelf.click();
            await book.dblclick();
            await main.getByText("Second passage", { exact: true }).first().waitFor();
        }
        if (name === "preferences") {
            check = "restore theme";
            await main.locator("[data-id=theme]").getByText("Change…", { exact: true }).click();
            await main.locator("[data-id^=style-]").getByText("Paper", { exact: true }).first().click();
            await page.waitForFunction(() => document.querySelector("main").dataset.theme === "paper");
            await main.getByText("Done", { exact: true }).last().click();
            await main.locator("[data-id=match-ask-keep]").click();
            await saveAndReload();
            await page.waitForFunction(() => document.querySelector("main").dataset.theme === "paper");
        }
        if (name === "config-editor") {
            check = "restore setting";
            await main.getByText("Continue", { exact: true }).click();
            const treeRoot = main.locator("[data-id=t-0]");
            if ((await treeRoot.innerText()).trim() !== "Computer") throw Error("Duplicate sidebar label");
            const table = main.locator("[data-kind=list-view][data-table]").first();
            await table.locator("[data-slot=data]").first().waitFor();
            await table.evaluate((list) => {
                const header = list.querySelector("header");
                const row = list.querySelector("[data-kind=list-item]");
                const titles = Array.from(header.children);
                if (titles.length !== 3) throw Error("Expected three column headings");
                for (const [index, slot] of ["name", "kind", "data"].entries()) {
                    const cell = row.querySelector(`[data-slot=${slot}]`).getBoundingClientRect();
                    const title = titles[index].getBoundingClientRect();
                    if (cell.width < 60 || Math.abs(cell.x - title.x) > 1 || cell.top < title.bottom)
                        throw Error("Misaligned Config Editor column " + slot);
                }
            });
            // A range reply replaces the visible rows. The viewport must stay
            // at the requested end after the guest delivers the new children.
            const lastIndex = await table.evaluate((list) => {
                const row = list.querySelector("[data-kind=list-item]");
                const height = row.getBoundingClientRect().height;
                const header = list.querySelector("header").getBoundingClientRect().height;
                list.scrollTop = list.scrollHeight;
                return Math.round((list.scrollHeight - header) / height) - 1;
            });
            await table.locator(`[data-index="${lastIndex}"]`).waitFor();
            if (
                !(await table.evaluate((list) => list.scrollTop + list.clientHeight >= list.scrollHeight - 1))
            )
                throw Error("Config Editor jumped back to the top");
            await table.evaluate((list) => (list.scrollTop = 0));
            await table.locator('[data-index="0"]').waitFor();
            const open = async () => {
                const address = main.locator("input[data-id^=address-]").first();
                await address.fill("appearance");
                await address.press("Enter");
            };
            await open();
            await menu(/^Text…/);
            await main.locator("[data-id=sheet-name]").fill("demo-test");
            await main.locator("[data-id=sheet-value] :is(input,textarea)").first().fill("WASIX value");
            await main.locator("[data-id=do-ok]").click();
            await main.getByText("WASIX value", { exact: true }).first().waitFor();
            await saveAndReload();
            await open();
            await main.getByText("WASIX value", { exact: true }).first().waitFor();
        }
        if (name === "photos") {
            check = "open folder photo";
            await menu(/^Add Folder/);
            const row = main.locator("[data-kind=list-item]").first();
            await row.dblclick();
            await main.locator("[data-id=one-preview] img").waitFor();
        }
        if (name === "device-info") {
            check = "copy details";
            await main.getByText("WASIX", { exact: true }).first().waitFor();
            await main.getByText("wasm32", { exact: true }).first().waitFor();
            // The app only says that there is text, and gives it when the browser asks.
            await main.getByRole("button", { name: "Copy", exact: true }).click();
            await page.waitForFunction(() => window.copied?.includes("wasm32"));
        }
        if (name === "font-book") {
            check = "load preview font";
            const chooser = page.waitForEvent("filechooser").catch(() => null);
            await menu(/^Preview Fonts/);
            const input = await chooser;
            if (!input) throw Error("No font picker");
            await input.setFiles(join(__dirname, "../../../assets/fonts/Comfortaa-Regular.ttf"));
            await page.waitForTimeout(650);
            const message = await main.locator("[data-id=error]").allTextContents();
            if (message.length) throw Error(message.join(" "));
            await page.waitForFunction(() =>
                Array.from(document.fonts).some(
                    (f) =>
                        f.family.startsWith("BYO-font") &&
                        f.status === "loaded" &&
                        Array.from(document.querySelectorAll("[data-kind=text]")).some(
                            (el) => el.offsetWidth && getComputedStyle(el).fontFamily.includes(f.family),
                        ),
                ),
            );
        }
        if (name === "lexicon") {
            check = "glossary lookup";
            await main.locator("[data-id=find]").fill("sandbox");
            await main
                .getByText(/isolated environment/)
                .first()
                .waitFor();
        }
        if (name === "clipboard-history") {
            check = "reuse earlier text";
            const history = main.locator("[data-kind=list-item]");
            for (const text of ["First clip", "Second clip"]) {
                await page.getByPlaceholder("Paste text to add to this session").fill(text);
                await page.getByText("Add to History").click();
                await history.filter({ hasText: text }).first().waitFor();
            }
            await history.filter({ hasText: "First clip" }).first().dblclick();
            await page.waitForFunction(() => window.copied === "First clip");
        }
        if (name === "feedback") {
            check = "export and send report";
            await main.locator("input[data-id^=title-]").first().fill("WASIX feedback");
            await main.locator("textarea[data-id^=text-]").first().fill("Text to export");
            page.once("dialog", (d) => d.accept("feedback.txt"));
            await menu(/^Save to File/);
            const button = page.getByText("Download feedback.txt");
            await button.waitFor();
            await page.waitForTimeout(300);
            const download = page.waitForEvent("download");
            await button.click();
            const bytes = require("node:fs").readFileSync(await (await download).path(), "utf8");
            if (!bytes.includes("Text to export")) throw Error("Missing description in feedback");
            const visited = [];
            await page.context().route("https://github.com/**", (route) => {
                visited.push(route.request().url());
                return route.fulfill({ contentType: "text/html", body: "A new issue" });
            });
            await main.getByText("Report on GitHub").click();
            const open = main.locator("dialog:visible, [role=alertdialog]:visible").getByText("Open", { exact: true });
            await open.waitFor();
            if (visited.length) throw Error("Sent before someone agreed");
            const tab = page.context().waitForEvent("page");
            await open.click();
            await (await tab).waitForURL("https://github.com/**");
            if (!visited[0]?.includes("WASIX")) throw Error("Missing title in " + visited);
        }
        if (name === "reminders") {
            check = "restore completed task";
            const entry = main.getByPlaceholder(/New reminder/);
            await entry.fill("WASIX reminder");
            await entry.press("Enter");
            await main.getByText("WASIX reminder").first().waitFor();
            await main.locator("[data-id=check-0] input").click();
            await main.getByText("No Reminders for Today").waitFor();
            await saveAndReload();
            await main.locator("[data-id=place-4]").click();
            await main.getByText("WASIX reminder").first().waitFor();
            await page.waitForFunction(() => document.querySelector("[data-id^=check-] input")?.checked);
        }
        if (name === "agenda") {
            check = "restore edited event";
            await main.getByRole("button", { name: "New Event", exact: true }).first().click();
            await main.locator("[data-id=in-title]").fill("WASIX calendar test");
            await main.locator("[data-id=do-back]").click();
            await main.getByText("WASIX calendar test").first().waitFor();
            await saveAndReload();
            await main.getByText("WASIX calendar test").first().waitFor();
        }
        if (name === "contacts") {
            check = "edit and export vCard";
            const chooser = page.waitForEvent("filechooser").catch(() => null);
            await menu(/^Import…/);
            const input = await chooser;
            if (!input) throw Error("Missing import dialog");
            const vcard =
                "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Test Example\r\nN:Example;Test;;;\r\nEND:VCARD\r\n";
            await input.setFiles({ name: "person.vcf", mimeType: "text/vcard", buffer: Buffer.from(vcard) });
            await main
                .getByText(/Test Example/)
                .first()
                .click();
            await main.getByRole("button", { name: "Edit", exact: true }).first().click();
            await main.getByPlaceholder("First name").fill("WASIX");
            await main.locator("[data-id=do-done]").click();
            await main
                .getByText(/WASIX Example/)
                .first()
                .waitFor();
            page.once("dialog", (d) => d.accept("export.vcf"));
            await menu(/^Export All/);
            const button = page.getByText("Download export.vcf");
            await button.waitFor();
            await page.waitForTimeout(300);
            const download = page.waitForEvent("download");
            await button.click();
            const bytes = require("node:fs").readFileSync(await (await download).path(), "utf8");
            if (!bytes.includes("WASIX")) throw Error("Edit missing from exported vCard");
        }
        if (name === "minefield") {
            check = "flag, reveal and restart";
            const tile = main.locator("[data-id=c-0]");
            await tile.waitFor();
            const before = await tile.evaluate((el) => el.style.backgroundImage);
            const clickTile = async (id, button) => {
                const box = await main.locator("[data-id=" + id + "]").boundingBox();
                await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2, { button });
            };
            await clickTile("c-0", "right");
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=c-0]").style.backgroundImage !== original,
                before,
            );
            await clickTile("c-80", "left");
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=c-80]").style.backgroundImage !== original,
                before,
            );
            await main.getByRole("button", { name: "New Game", exact: true }).first().click();
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=c-0]").style.backgroundImage === original,
                before,
            );
        }
        if (name === "solitaire") {
            check = "draw and undo";
            const stock = main.locator("[data-id=slot-0]");
            await stock.waitFor();
            const box = await stock.boundingBox();
            const undo = main.getByRole("button", { name: "Undo", exact: true }).first();
            if (await undo.isEnabled()) throw Error("Undo available before drawing");
            await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
            await undo.click();
            await main.getByRole("button", { name: "Redo", exact: true, disabled: false }).first().waitFor();
        }
        if (name === "color-meter") {
            check = "sample and copy";
            const png = await page.evaluate(() => {
                const canvas = document.createElement("canvas");
                canvas.width = canvas.height = 40;
                const context = canvas.getContext("2d");
                context.fillStyle = "#123456";
                context.fillRect(0, 0, 40, 40);
                return canvas.toDataURL().split(",")[1];
            });
            await page.getByLabel("Choose an Image").setInputFiles({
                name: "pixel.png",
                mimeType: "image/png",
                buffer: Buffer.from(png, "base64"),
            });
            await main
                .getByText(/#123456/)
                .first()
                .waitFor();
            await menu(/^Copy Color as Text/);
            await page.waitForFunction(() => window.copied === "#123456");
        }
        if (name === "disk-usage") {
            check = "scan folder";
            await main.getByText("Scan Folder…", { exact: true }).first().click();
            await main.getByText("demo.txt", { exact: true }).first().waitFor();
            await main
                .getByText(/2.0 KB · 1 file/)
                .first()
                .waitFor();
        }
        if (name === "disk-utility" || name === "editor") {
            check = name === "disk-utility" ? "inspect MBR" : "save and reopen text";
            const editor = name === "editor";
            if (editor) {
                const documentField = main.locator("textarea:visible").first();
                const pane = await documentField.locator("..").boundingBox();
                if (!pane || pane.height < 200) throw Error("Missing document pane");
                await page.mouse.click(pane.x + 20, pane.y + pane.height - 20);
                await documentField.evaluate((field) => {
                    const style = getComputedStyle(field);
                    const pane = field.parentElement;
                    if (
                        field !== document.activeElement ||
                        field.offsetHeight !== pane.clientHeight ||
                        field.offsetWidth !== pane.clientWidth ||
                        style.resize !== "none" ||
                        style.borderWidth !== "0px" ||
                        style.boxShadow !== "none"
                    )
                        throw Error("Plain text area must fill its pane without a frame or resize handle");
                });
            }
            const file = Buffer.alloc(1024 * 1024);
            file[510] = 0x55;
            file[511] = 0xaa;
            file[450] = 0x83;
            file.writeUInt32LE(1, 454);
            file.writeUInt32LE(1000, 458);
            const chooser = page.waitForEvent("filechooser").catch(() => null);
            await menu(editor ? /^Open…/ : /Open Disk Image/);
            const input = await chooser;
            if (!input) throw Error("The app didn't open its file picker");
            await input.setFiles(
                editor
                    ? { name: "example.txt", mimeType: "text/plain", buffer: Buffer.from("hello world") }
                    : { name: "sample.img", mimeType: "application/octet-stream", buffer: file },
            );
            if (editor) {
                const field = main.locator("textarea:visible").first();
                await page.waitForFunction(() =>
                    Array.from(document.querySelectorAll("textarea")).some(
                        (el) => el.value === "hello world",
                    ),
                );
                await field.fill("Saved in WASIX");
                await menu(/^Save$/);
                await page.locator(".session-files summary").click();
                const button = page.getByText("Download example.txt");
                await page.waitForTimeout(300);
                const download = page.waitForEvent("download");
                await button.click();
                const bytes = require("node:fs").readFileSync(await (await download).path(), "utf8");
                if (bytes !== "Saved in WASIX") throw Error("Saved bytes differ: " + bytes.slice(0, 80));
                await page.reload();
                await main.locator("[data-kind=app-window]").first().waitFor();
                const reopen = page.waitForEvent("filechooser");
                await menu(/^Open…/);
                await (
                    await reopen
                ).setFiles({ name: "saved.txt", mimeType: "text/plain", buffer: Buffer.from(bytes) });
                await page.waitForFunction(() =>
                    Array.from(document.querySelectorAll("textarea")).some(
                        (el) => el.value === "Saved in WASIX",
                    ),
                );
            } else
                await main
                    .getByText(/Partition 1/)
                    .first()
                    .waitFor();
        }
        if (name === "viewer" || name === "player") {
            check = name === "viewer" ? "zoom PNG" : "play and seek WAV";
            const chooser = page.waitForEvent("filechooser");
            await main.getByText("Open File…").click();
            const wav = Buffer.alloc(16044);
            wav.write("RIFF");
            wav.writeUInt32LE(wav.length - 8, 4);
            wav.write("WAVEfmt ", 8);
            wav.writeUInt32LE(16, 16);
            wav.writeUInt16LE(1, 20);
            wav.writeUInt16LE(1, 22);
            wav.writeUInt32LE(8000, 24);
            wav.writeUInt32LE(16000, 28);
            wav.writeUInt16LE(2, 32);
            wav.writeUInt16LE(16, 34);
            wav.write("data", 36);
            wav.writeUInt32LE(16000, 40);
            const png = Buffer.from(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
                "base64",
            );
            await (
                await chooser
            ).setFiles(
                name === "viewer"
                    ? { name: "pixel.png", mimeType: "image/png", buffer: png }
                    : { name: "tone.wav", mimeType: "audio/wav", buffer: wav },
            );
            await main.locator('[data-kind="app-window"]').first().waitFor();
            if (name === "viewer") {
                await main.locator('img[alt="pixel.png"]').first().waitFor();
                await main.getByRole("button", { name: "Zoom In", exact: true }).first().click();
                await main.getByText("125%", { exact: true }).first().waitFor();
            } else {
                await page.waitForFunction(() => document.querySelector("audio")?.readyState >= 2);
                await main.locator("audio").evaluate(async (el) => {
                    await el.play();
                    el.pause();
                    el.currentTime = 0.5;
                });
                await page.waitForFunction(
                    () =>
                        document.querySelector("audio").paused &&
                        document.querySelector("audio").currentTime === 0.5,
                );
            }
        }
        if (name === "icon-browser") {
            check = "find chevron";
            await main.getByPlaceholder("Search", { exact: true }).first().fill("chevron.left");
            await main.locator('[data-icon="sf:chevron.left"]:visible').first().waitFor();
        }
        if (
            ["launcher", "commands"].includes(name) &&
            (await (await page.request.get(url + "applications.json")).json()).some((entry) => entry.id === "calculator")
        ) {
            check = "launch Calculator";
            await main.locator("[data-id=query]").fill("calculator");
            if (name === "launcher")
                await main.locator('[data-id="result-0"]').filter({ hasText: "Calculator" }).click();
            else await main.getByText("Open Calculator", { exact: true }).first().click();
            await page.waitForURL(url + "calculator.html");
            await main.locator("[data-id=result]").waitFor();
        }
        if (name === "notes") {
            check = "restore note";
            await main.getByRole("button", { name: "New Note", exact: true }).first().click();
            const note = main.locator(".ProseMirror:visible").first();
            const tool = (id) => main.locator('[data-id="do-' + id + '"]');
            await note.click();
            await page.keyboard.insertText("Notes in WASIX");
            await page.keyboard.press("Enter");
            await tool("bullets").click();
            await note.locator("[data-block=bullet]").waitFor();
            await page.keyboard.insertText("First");
            await page.keyboard.press("Enter");
            await page.keyboard.insertText("Second");
            await note.locator("[data-block=bullet]").nth(1).waitFor();
            await tool("numbers").click();
            await note.locator("[data-block=number]").waitFor();
            await tool("numbers").click();
            await note.locator("[data-block=number]").waitFor({ state: "detached" });
            await tool("numbers").click();
            await note.locator("[data-block=number]").waitFor();
            for (let i = 0; i < 6; i++) await page.keyboard.press("Shift+ArrowLeft");
            await tool("link").click();
            const link = main.getByPlaceholder("Link address");
            await link.fill("example.org");
            await main.locator("[data-id=link-card]").evaluate((card) => {
                const [cancel, add] = card.querySelectorAll("button");
                if (
                    getComputedStyle(card).backgroundColor === "rgba(0, 0, 0, 0)" ||
                    add.getBoundingClientRect().left - cancel.getBoundingClientRect().right < 7
                )
                    throw Error("Missing popup background or action spacing");
            });
            await tool("link-set").click();
            const linked = note.locator('[data-link="https://example.org"]');
            if ((await linked.innerText()) !== "Second") throw Error("Incorrect linked range");
            await page.waitForTimeout(1800);
            await saveAndReload();
            await main.locator("[data-kind=list-item]").filter({ hasText: "Notes in WASIX" }).first().click();
            await note.locator("[data-block=bullet]").waitFor();
            await note.locator("[data-block=number] [data-link]").waitFor();
        }
        if (name === "about") {
            check = "version label";
            await main.getByText(/Version [0-9]/).waitFor();
        }
        if (name === "calculator") {
            check = "history and bit toggle";
            for (const key of ["7", "+", "8", "="])
                await page.getByRole("button", { name: key, exact: true }).first().click();
            await page.locator("[data-id=result]").getByText("15", { exact: true }).waitFor();
            await page.getByRole("button", { name: "AC", exact: true }).first().click();
            await main.locator("[data-id=do-tape]").click();
            const entry = main.locator("[data-id^=item-]").first();
            await entry.waitFor();
            await entry.click();
            await main.getByRole("button", { name: "Use", exact: true }).click();
            await main.locator("[data-id=result]").getByText("15", { exact: true }).waitFor();
            if (await entry.isVisible()) await main.locator("[data-id=do-tape]").click();
            await main.locator("[data-id=mode]").selectOption("programmer");
            await main.locator("[data-id=bit-0]").click();
            await main.locator("[data-id=result]").getByText("14", { exact: true }).waitFor();
        }
        if (name === "terminal") {
            check = "echo command";
            const tty = main.locator("[data-kind=tty]").first();
            await tty.getByText(/WASIX session shell/).waitFor();
            await tty.click();
            await page.keyboard.type("echo hello");
            await page.keyboard.press("Enter");
            await page.waitForFunction(() =>
                document.querySelector("[data-kind=tty]")?.textContent.includes("hello\nhello"),
            );
        }
        if (name === "browser" || name === "web-app") {
            check = "navigate and return";
            await main.locator("input").first().fill("https://example.org/");
            await page.route("https://example.org/", (route) =>
                route.fulfill({ contentType: "text/html", body: "<p>Example</p>" }),
            );
            await main.locator('a[href="https://example.org/"]').click();
            await page.getByText("Example", { exact: true }).waitFor();
            await page.goBack();
            await main.locator("input").first().waitFor();
        }
        if (name === "paint") {
            check = "stroke, undo and export";
            await main.locator('[data-id^=pic][style*="data:image/png"]').first().waitFor();
            const image = main.locator("[data-id=pic1]");
            const before = await image.evaluate((el) => el.style.backgroundImage);
            const box = await image.boundingBox();
            await page.mouse.move(box.x + 80, box.y + 80);
            await page.mouse.down();
            await page.mouse.move(box.x + 150, box.y + 100, { steps: 3 });
            await page.mouse.up();
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=pic1]").style.backgroundImage !== original,
                before,
            );
            await main.locator("[data-id=do1-undo]").click();
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=pic1]").style.backgroundImage === original,
                before,
            );
            await main.locator("[data-id=do1-redo]").click();
            await page.waitForFunction(
                (original) => document.querySelector("[data-id=pic1]").style.backgroundImage !== original,
                before,
            );
            page.once("dialog", (d) => d.accept("Drawing.png"));
            await menu(/^Save As/);
            const button = page.getByText("Download Drawing.png");
            await button.waitFor();
            await main
                .getByText(/Drawing.png/)
                .first()
                .waitFor();
            const download = page.waitForEvent("download");
            await button.click();
            const bytes = require("node:fs").readFileSync(await (await download).path());
            if (bytes.subarray(1, 4).toString() !== "PNG") throw Error("Bad PNG export");
        }
        if (name === "character-map") {
            check = "search and copy";
            await page.locator("[data-id=find]").fill("snowman");
            await page
                .getByText(/U\+2603/)
                .first()
                .waitFor();
            await main.locator("[data-id=do-copy]").click();
            await page.waitForFunction(() => window.copied?.includes("☃"));
        }
        if (fatal) throw fatal;
        if (errors.some((e) => e.includes("panicked at"))) throw Error("Guest thread panicked");
        return { ok: true, check, text: (await main.innerText()).slice(0, 100), errors };
    } catch (e) {
        return {
            check,
            layout: await page
                .locator("main [data-kind]")
                .evaluateAll((nodes) =>
                    nodes
                        .slice(-8)
                        .map((el) => [
                            el.dataset.id,
                            el.offsetWidth,
                            el.offsetHeight,
                            el.hidden,
                            getComputedStyle(el).display,
                            getComputedStyle(el).minHeight,
                            el.parentElement.tagName,
                        ]),
                )
                .catch(() => []),
            ok: false,
            reason: e.message.slice(0, 240),
            text: (
                await page
                    .locator("body")
                    .innerText({ timeout: 1000 })
                    .catch(() => "")
            ).slice(0, 280),
            errors,
        };
    } finally {
        await page.close();
    }
}

(async () => {
    const server = spawn("python3", [join(__dirname, "serve.py"), "--port", "0"], {
        stdio: ["ignore", "pipe", "ignore"],
    });
    try {
        const url = await Promise.race([
            once(server.stdout, "data").then(([data]) => String(data).trim()),
            once(server, "exit").then(() => {
                throw Error("Local server exited before starting");
            }),
        ]);
        const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
        try {
            const names = process.argv.slice(2);
            const all = names.length === 1 && names[0] === "--all";
            if (all) names.pop();
            if (!names.length) {
                const index = await browser.newPage();
                await index.goto(url);
                names.push(
                    ...(await index
                        .locator("li a")
                        .evaluateAll((links) => links.map((a) => a.getAttribute("href").split(".")[0]))),
                );
                if ((await index.locator("li").count()) !== names.length)
                    throw Error("Some apps failed to build");
                await index.close();
                if (all) {
                    const apps = join(__dirname, "../../../apps");
                    const expected = readdirSync(apps).filter((id) =>
                        existsSync(join(apps, id, "Cargo.toml")),
                    );
                    const missing = expected.filter((id) => !names.includes(id));
                    if (missing.length) throw Error("Missing apps: " + missing.join(", "));
                }
            }
            if (!names.length) throw Error("No apps built");
            const report = {};
            for (const name of names) {
                report[name] = await test(browser, url, name);
                console.log(name, JSON.stringify(report[name]));
                if (!report[name].ok) process.exitCode = 1;
            }
            if (process.env.BYO_WEB_TRACE) require("./audit.cjs").save(process.env.BYO_WEB_TRACE);
            const passed = Object.values(report).filter((result) => result.ok);
            const exercised = passed.filter((result) => result.check !== "launch");
            console.log(
                `${passed.length}/${names.length} passed. ${exercised.length} include workflow checks.`,
            );
            writeFileSync(
                join(process.env.CARGO_TARGET_DIR || "target", "wasix-logs", all ? "browser.json" : "browser-some.json"),
                JSON.stringify(report, null, 2) + "\n",
            );
        } finally {
            await browser.close();
        }
    } finally {
        server.kill();
    }
})().catch((e) => {
    console.error(e);
    process.exitCode = 1;
});
