import type { SandboxFileSystem } from "@wasmer/sdk";

// A snapshot contains one app's private home only. Never automatically
// include Session Files. Books explicitly added to Reader live in its home.
type Entry = { path: string; bytes?: Uint8Array };
const home = "/workspace/home";
const maximum = 16 * 1024 * 1024;

function valid(path: string) {
    const parts = path.split("/");
    return (
        parts.length <= 32 &&
        parts.every((part) => part && part !== "." && part !== ".." && !/[\x00-\x1f\\]/.test(part))
    );
}

async function snapshot(fs: SandboxFileSystem) {
    let total = 0;
    const entries: Entry[] = [];
    async function walk(path: string) {
        for (const item of await fs.readDir(home + path)) {
            const relative = path.slice(1) + item.name;
            if (relative === ".cache") continue;
            if (!valid(relative) || entries.length >= 1024 || (total += item.size) > maximum)
                throw Error("App data exceeds the snapshot limits.");
            if (item.kind === "directory") {
                entries.push({ path: relative });
                await walk("/" + relative + "/");
            } else entries.push({ path: relative, bytes: await fs.readFile(home + "/" + relative) });
        }
    }
    await walk("");
    return entries;
}

async function database(app: string, action: "read" | "save" | "forget", entries?: Entry[]) {
    const db = await new Promise<IDBDatabase>((resolve, reject) => {
        const open = indexedDB.open("byo-wasix", 1);
        open.onupgradeneeded = () => open.result.createObjectStore("homes");
        open.onsuccess = () => resolve(open.result);
        open.onerror = () => reject(open.error);
    });
    try {
        return await new Promise<Entry[] | undefined>((resolve, reject) => {
            const tx = db.transaction("homes", action === "read" ? "readonly" : "readwrite");
            const store = tx.objectStore("homes");
            const read = action === "read" ? store.get(app) : undefined;
            if (action === "forget") store.delete(app);
            else if (action === "save") store.put(entries, app);
            tx.oncomplete = () => resolve(read?.result);
            tx.onabort = () => reject(tx.error);
        });
    } finally {
        db.close();
    }
}

export async function restore(fs: SandboxFileSystem, app: string, panel: HTMLElement) {
    if (
        ![
            "notes",
            "reminders",
            "calculator",
            "config-editor",
            "minefield",
            "solitaire",
            "preferences",
            "agenda",
            "contacts",
            "reader",
        ].includes(app)
    )
        return;
    const save = document.createElement("button");
    save.textContent = "Save App Data in This Browser";
    const forget = document.createElement("button");
    forget.textContent = "Forget Saved Data";
    const message = document.createElement("p");
    panel.append(save, forget, message);
    panel.hidden = false;
    async function update(action: "save" | "forget") {
        save.disabled = forget.disabled = true;
        try {
            await database(app, action, action === "save" ? await snapshot(fs) : undefined);
            message.textContent =
                action === "save"
                    ? "Saved a copy of this app’s data. Save again after making changes."
                    : "Removed the saved copy. This session is still open.";
        } catch {
            message.textContent =
                "Couldn’t update browser storage. Check available space and the 16 MiB app data limit.";
        } finally {
            save.disabled = forget.disabled = false;
        }
    }
    save.onclick = () => update("save");
    forget.onclick = () => {
        if (confirm("Forget this app’s saved data in this browser?")) void update("forget");
    };
    let saved;
    try {
        saved = await database(app, "read");
    } catch {
        message.textContent = "Browser storage is unavailable. This session is temporary.";
        return;
    }
    if (!saved) return;
    for (const { path, bytes } of saved) {
        if (!valid(path)) throw Error("Invalid path in saved app data.");
        if (bytes) await fs.writeFile(home + "/" + path, bytes);
        else await fs.mkdir(home + "/" + path, { recursive: true });
    }
    message.textContent = "Restored the saved copy. Save again after making changes.";
}
