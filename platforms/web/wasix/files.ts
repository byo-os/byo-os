import { restore } from "./storage.js";
import type { SandboxFileSystem } from "@wasmer/sdk";

// Only copies cross this boundary. Applications can change files inside
// /workspace but never retain a handle to a user's original file.
export async function workspace(fs: SandboxFileSystem, root: HTMLElement): Promise<GuestFiles> {
    const dir = "/workspace/files";
    const max = 64 * 1024 * 1024;
    const panel = document.createElement("details");
    const title = document.createElement("summary");
    title.textContent = "Session Files";
    const hint = document.createElement("p");
    hint.textContent = "Changes stay in this tab. Download saved copies before closing or reloading.";
    const list = document.createElement("div");
    const refresh = document.createElement("button");
    refresh.textContent = "Refresh";
    panel.append(title, hint, refresh, list);
    panel.hidden = true;
    root.before(panel);
    await restore(fs, root.dataset.app!, panel);

    panel.className = "session-files";
    async function show() {
        list.replaceChildren();
        for (const path of paths) {
            const button = document.createElement("button");
            button.textContent = "Download " + path.split("/").pop();
            button.onclick = async () => {
                try {
                    if ((await fs.stat(path)).size > max) throw Error();
                    const data = await fs.readFile(path);
                    const link = document.createElement("a");
                    link.download = path.split("/").pop()!;
                    link.href = URL.createObjectURL(new Blob([data.slice()]));
                    link.click();
                    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
                } catch {
                    button.textContent = "Couldn’t read this file. Save it in the app and refresh.";
                }
            };
            list.append(button);
        }
    }
    refresh.onclick = show;
    panel.ontoggle = () => {
        if (panel.open) void show();
    };
    const paths = new Set<string>();
    const check = (name: string) => {
        if (!name || name === "." || name === ".." || /[\x00-\x1f/\\]/.test(name))
            throw Error("Invalid file name");
        return name;
    };
    async function destination(name: string) {
        const folder = dir + "/" + crypto.randomUUID();
        await fs.mkdir(folder, { recursive: true });
        return folder + "/" + check(name);
    }
    async function copy(file: File, path: string) {
        if (file.size > max) throw Error("File exceeds 64 MiB");
        await fs.writeFile(path, new Uint8Array(await file.arrayBuffer()));
        panel.hidden = false;
        paths.add(path);
    }
    return {
        async importFile(file) {
            const path = await destination(file.name);
            await copy(file, path);
            return path;
        },
        async importFolder(folder, copied) {
            const path = await destination(folder.name);
            let left = max,
                count = 0;
            async function visit(directory: FileSystemDirectoryHandle, base: string, depth: number) {
                await fs.mkdir(base, { recursive: true });
                for await (const entry of directory.values()) {
                    if (entry.name.startsWith(".")) continue;
                    if (++count > 1024 || depth > 32) throw Error("Too many entries");
                    const child = base + "/" + check(entry.name);
                    if (entry.kind === "directory") {
                        await visit(entry as FileSystemDirectoryHandle, child, depth + 1);
                    } else {
                        const file = await (entry as FileSystemFileHandle).getFile();
                        if ((left -= file.size) < 0) throw Error("Folder exceeds 64 MiB");
                        await copy(file, child);
                        copied(child, file);
                    }
                }
            }
            await visit(folder, path, 0);
            return path;
        },
        async list(path) {
            const entries = await fs.readDir(path);
            return entries
                .map((entry) => ({ name: check(entry.name), directory: entry.kind === "directory" }))
                .sort((a, b) => a.name.localeCompare(b.name));
        },
        async rename(path, oldName, newName) {
            const from = path + "/" + check(oldName);
            const to = path + "/" + check(newName);
            if (!paths.has(from) || paths.has(to) || (await fs.readDir(path)).some((e) => e.name === newName))
                throw Error("Invalid destination");
            await fs.rename(from, to);
            paths.delete(from);
            paths.add(to);
            await show();
        },
        async savePath(name) {
            const path = await destination(name);
            panel.hidden = false;
            paths.add(path);
            panel.open = true;
            await show();
            return path;
        },
    };
}
