// One broker per mount. A path is a session-local capability, never a system
// pathname. Open handles cannot be written, even after a successful read.
function browserServices(root: HTMLElement, send: Send, icon?: IconService, guest?: GuestFiles, pixels?: GuestPipes["pixels"], live?: GuestPipes["live"]) {
    const files = new Map<string,Grant>();
    const dialogs = new Map<string,AbortController>();
    const waiting = new WeakMap<HTMLElement,{count:number,wasInert:boolean}>();
    const limit = 8 * 1024 * 1024;
    const enabled = (name: string) => root.hasAttribute("data-allow-" + name);
    const active = () => navigator.userActivation?.isActive === true;
    const validName = (s?: string): s is string => !!s && s !== "." && s !== ".." && !/[\x00-\x1f/\\]/.test(s);

    function formats(props: Props) {
        const filters = (props.filters || "").split(";").map(item => {
            const [label, patterns = ""] = item.split(":");
            const extensions = patterns.split(/\s+/).filter(s => /^\*\.[a-z0-9._-]{1,15}$/i.test(s))
                .map(s => s.slice(1));
            return {label, extensions};
        });
        const preferred = filters.find(f => f.label === props.filter) || filters[0];
        const extensions = preferred.extensions;
        const types = extensions.length ? [{
            description:preferred.label, accept:{"application/octet-stream":extensions},
        }] : [];
        return {label:preferred.label, types, accept:extensions.join(",")};
    }

    function inputFiles(accept: string, multiple: boolean, signal: AbortSignal) {
        return new Promise<File[]>((resolve, reject) => {
            const input = document.createElement("input");
            input.type = "file";
            input.hidden = true;
            input.accept = accept;
            input.multiple = multiple;
            const finish = (result: File[]) => {
                input.remove();
                resolve(result);
            };
            input.onchange = () => finish(Array.from(input.files ?? []));
            input.oncancel = () => finish([]);
            signal.addEventListener("abort", () => finish([]), {once:true});
            root.append(input);
            try { input.click(); }
            catch (e) { input.remove(); reject(e); }
        });
    }

    // A picker may outlive its requesting window or be replaced before
    // completion. Only block the specified parent, and release it on abort
    // even if the OS still has a native picker open.
    async function fileDialog(props:Props, signal:AbortSignal):Promise<Reply> {
        const parent = typeof props.parent === "string" && !flag(props.modeless)
            ? root.querySelector<HTMLElement>(`[data-kind=app-window][data-id="${CSS.escape(props.parent)}"]`) : null;
        if (!parent) return choose(props,signal);
        const state = waiting.get(parent) ?? {count:0,wasInert:parent.inert};
        state.count++;
        waiting.set(parent,state);
        parent.inert = true;
        let done = false;
        const release = () => {
            if (done) return;
            done = true;
            if (--state.count === 0) {
                parent.inert = state.wasInert;
                waiting.delete(parent);
            }
        };
        signal.addEventListener("abort",release,{once:true});
        try { return await choose(props,signal); }
        finally { signal.removeEventListener("abort",release); release(); }
    }

    async function choose(props: Props, signal: AbortSignal, continued=false): Promise<Reply> {
        if (!enabled("files")) return {error:"denied"};
        const {mode = "open"} = props;
        if (guest && !continued && (!active() || !root.querySelector('[data-kind="app-window"]'))) {
            return new Promise((resolve,reject) => {
                const dialog = document.createElement("dialog");
                const title = document.createElement("h3");
                title.textContent = props.title || (mode === "folder" ? "Choose Folder" : mode === "open" ? "Choose File" : "Save File");
                dialog.setAttribute("aria-label",title.textContent);
                const button = document.createElement("button");
                const cancel = document.createElement("button");
                cancel.textContent = "Cancel";
                button.textContent = props.accept || (mode === "folder" ? "Import Folder…" : mode === "open" ? "Open File…" : "Save a Copy…");
                const dismiss = () => {
                    signal.removeEventListener("abort",close);
                    dialog.close();
                    dialog.remove();
                };
                const close = () => { dismiss(); resolve({}); };
                cancel.onclick = close;
                dialog.onkeydown = e => { if (e.key === "Escape") close(); };
                button.onclick = () => {
                    if (!active()) return;
                    dismiss();
                    choose(props,signal,true).then(resolve,reject);
                };
                signal.addEventListener("abort",close,{once:true});
                button.dataset.kind = cancel.dataset.kind = "button";
                button.dataset.primary = "";
                const actions=document.createElement("div");
                actions.style.gap="8px";
                actions.style.display="flex";
                actions.style.justifyContent="end";
                actions.append(cancel,button);
                dialog.append(title,actions);
                root.append(dialog);
                dialog.show();
                button.focus();
            });
        }
        if (!active()) return {error:"gesture-required"};
        // The guest can suggest a previously granted directory, never a
        // filesystem path or a handle from another session.
        const folder=typeof props.folder==="string" ? files.get(props.folder) : undefined;
        const start=folder?.mode==="folder" ? {startIn:folder.file} : {};
        const {label, types, accept} = formats(props);
        const multiple = yes(props.multiple);
        let chosen: FileChoice[]|undefined;
        if (mode === "open") {
            if (window.showOpenFilePicker) {
                try { chosen = await window.showOpenFilePicker({multiple, types,...start}); }
                catch (e) {
                    if (!(e instanceof Error) || e.name !== "SecurityError" && e.name !== "NotSupportedError") throw e;
                }
            }
            if (signal.aborted) return {};
            chosen ??= await inputFiles(accept, multiple, signal);
        } else if (mode === "folder") {
            if (!window.showDirectoryPicker) return {error:"unsupported"};
            chosen = [await window.showDirectoryPicker({mode:"read",...start})];
        } else if (mode === "save") {
            const suggestedName = validName(props.name) ? props.name : "Untitled";
            if (guest) {
                const name = window.prompt("Save in Session Files", suggestedName);
                if (name === null) return {};
                return validName(name) ? {paths:await guest.savePath(name),filter:label} : {error:"invalid-name"};
            }
            if (window.showSaveFilePicker) {
                try { chosen = [await window.showSaveFilePicker({suggestedName, types,...start})]; }
                catch (e) {
                    if (!(e instanceof Error) || e.name !== "SecurityError" && e.name !== "NotSupportedError") throw e;
                }
            }
            if (signal.aborted) return {};
            if (!chosen) {
                const name = window.prompt(props.title || "Download as", suggestedName);
                if (name === null) return {};
                chosen = [{name, download:true}];
            }
        } else return {error:"unsupported"};
        if (signal.aborted || !chosen.length) return {};
        if (chosen.length + files.size > 128) return {error:"too-many-files"};
        if (chosen.some(file => !validName(file.name))) return {error:"invalid-name"};
        const paths = [];
        for (const file of chosen) {
            if (!guest) paths.push(grant(file,mode));
            else if ("kind" in file && file.kind === "directory") {
                if (!confirm("Copy this folder and its subfolders into the app? Hidden files are skipped. The limit is 1,024 entries and 64 MiB.")) return {};
                const path = await guest.importFolder(file,(path,data)=>{
                    if (root.dataset.app==="photos") files.set(path,{file:data,mode:"open"});
                });
                files.set(path,{file,mode:"folder"});
                paths.push(path);
            } else if (file instanceof File || "getFile" in file) {
                const data = file instanceof File ? file : await file.getFile();
                const path = await guest.importFile(data);
                files.set(path,{file:data,mode:"open"});
                paths.push(path);
            }
        }
        return {paths:paths.join("\n"), filter:label};
    }

    function grant(file: FileChoice,mode: Grant["mode"],parent?: string) {
        const key = crypto.getRandomValues(new Uint32Array(4)).join("-");
        const path = "byo-file://" + key + "/" + encodeURIComponent(file.name);
        if (mode === "folder" && "kind" in file && file.kind === "directory")
            files.set(path,{file,mode,parent});
        else if (mode === "open" && (file instanceof File || ("getFile" in file)))
            files.set(path,{file,mode,parent});
        else if (mode === "save" && ("download" in file || "createWritable" in file))
            files.set(path,{file,mode,parent});
        else throw new TypeError("Invalid file grant");
        return path;
    }

    function release(path: string) {
        const entry = files.get(path);
        if (!entry) return;
        files.delete(path);
        for (const dispose of entry.previews ?? []) dispose();
        for (const [child,record] of files) if (record.parent === path) release(child);
    }

    // Explorer can only navigate the copy selected in this view. The path
    // stack is built from the sandbox listing, never from a guest prop.
    function explorer(el: HostElement, handle: Handle, workspace: GuestFiles) {
        function makeButton(text: string) {
            const button = document.createElement("button");
            button.textContent = text;
            return button;
        }
        if (el.preview) return;
        const panel = document.createElement("section");
        const header = document.createElement("header");
        const chooseRoot = makeButton("Import Folder…");
        const up = makeButton("Up");
        up.disabled = true;
        const title = document.createElement("strong");
        const status = document.createElement("p");
        status.role = "status";
        const list = document.createElement("div");
        list.className = "file-list";
        header.append(chooseRoot, up, title);
        panel.append(header, status, list);
        el.append(panel);
        const controller = new AbortController();
        el.preview = {
            dispose() {
                controller.abort();
                panel.remove();
                delete el.preview;
            },
        };
        const stack: string[] = [];
        async function show() {
            const path = stack.at(-1);
            if (!path) return;
            up.disabled = stack.length <= 1;
            title.textContent = path.split("/").pop()!;
            list.replaceChildren();
            status.textContent = "";
            try {
                const files = await workspace.list(path);
                if (controller.signal.aborted || stack.at(-1) !== path) return;
                if (!files.length) status.textContent = "This folder is empty.";
                for (const { name, directory } of files) {
                    const line = document.createElement("div");
                    const button = makeButton(name);
                    if (icon) button.prepend(icon("", {}, directory ? "/" : name));
                    const child = path + "/" + name;
                    button.onclick = () => {
                        if (directory) {
                            stack.push(child);
                            send(handle, 21, ["navigate", child, name]);
                            void show();
                        } else send(handle, 21, ["select", child, ""]);
                    };
                    line.append(button);
                    if (!directory) {
                        const rename = makeButton("Rename…");
                        rename.onclick = async () => {
                            const next = prompt("Rename the session copy", name);
                            if (next === null || next === name) return;
                            if (!validName(next)) {
                                status.textContent = "Invalid file name.";
                                return;
                            }
                            rename.disabled = true;
                            try {
                                await workspace.rename(path, name, next);
                                await show();
                            } catch {
                                status.textContent = "Couldn’t rename the copy. Choose an unused file name.";
                            } finally {
                                rename.disabled = false;
                            }
                        };
                        line.append(rename);
                    }
                    list.append(line);
                }
            } catch {
                status.textContent = "Couldn’t read the session folder.";
            }
        }
        up.onclick = () => {
            if (stack.length <= 1) return;
            stack.pop();
            const path = stack.at(-1)!;
            send(handle, 21, ["navigate", path, path.split("/").pop()!]);
            void show();
        };
        chooseRoot.onclick = async () => {
            chooseRoot.disabled = true;
            try {
                const result = await choose({ mode: "folder" }, controller.signal, true);
                if (result.paths) {
                    stack.splice(0, stack.length, result.paths);
                    await show();
                } else if (result.error)
                    status.textContent = "Folder selection is unavailable in this browser.";
            } catch (error) {
                if (!(error instanceof DOMException && error.name === "AbortError"))
                    status.textContent = "Couldn’t import the folder. Check access and the size limit.";
            } finally {
                chooseRoot.disabled = false;
            }
        };
    }

    // Enumerating a folder doesn't allocate a grant for every file. Only
    // expose paths the user selects, and keep them until explicit release.
    function folder(el: HostElement,{kind,props,handle}: Pick<RenderNode,"kind"|"props"|"handle">) {
        const has = (key: string) => yes(props[key]);
        if (el.rootPath !== props.path) {
            el.rootPath = props.path;
            el.directory = props.path;
        }
        const path = el.directory;
        const entry = enabled("files") && path ? files.get(path) : undefined;
        el.preview?.dispose();
        const panel = document.createElement("div");
        el.append(panel);
        let disposed = false;
        function dispose() {
            disposed = true;
            entry?.previews?.delete(dispose);
            panel.remove();
            delete el.preview;
        }
        el.preview = {dispose};
        if (entry?.mode !== "folder") {
            panel.textContent = "Choose a folder to browse its files.";
            return;
        }
        (entry.previews ??= new Set()).add(dispose);
        const message = document.createElement("p");
        message.setAttribute("role","status");
        function navigate(next?: string) {
            if (disposed || !next || !files.has(next)) return;
            el.directory = next;
            folder(el,{kind,props,handle});
            send(handle,21,["navigate",next,files.get(next)!.file.name]);
        }
        function pathOf(file: DirectoryEntry) {
            if (disposed) return;
            for (const [id,record] of files)
                if (record.parent === path && record.file.name === file.name && "kind" in record.file && record.file.kind === file.kind) return id;
            if (files.size >= 128) {
                message.textContent = "Too many open files. Release a file before opening another.";
                return;
            }
            return grant(file,file.kind === "directory" ? "folder" : "open",path);
        }
        const header = document.createElement("header");
        const up = document.createElement("button");
        up.textContent = "Up";
        up.disabled = path === props.path || !entry.parent;
        up.onclick = () => navigate(entry.parent);
        header.append(up,document.createTextNode(entry.file.name));
        const list = document.createElement("div");
        list.className = has("multiple") ? "file-list multiple" : "file-list";
        list.toggleAttribute("data-grid",props.view === "grid");
        const selected = new Set<string>();
        const buttons = new Map<HTMLButtonElement,DirectoryEntry>();
        let filter = "";
        function select(file: DirectoryEntry,toggle: boolean) {
            const id = pathOf(file);
            if (!id) return;
            if (!has("multiple") || !toggle) selected.clear();
            if (selected.has(id)) selected.delete(id);
            else selected.add(id);
            const names = new Set(Array.from(selected,p => files.get(p)?.file.name));
            for (const [button,record] of buttons) {
                button.setAttribute("aria-pressed",String(names.has(record.name)));
            }
            send(handle,21,["select",[...selected].join("\n"),""]);
        }
        function open(file: DirectoryEntry) {
            const id = pathOf(file);
            if (!id) return;
            if (file.kind === "directory") navigate(id);
            else send(handle,21,["open",id,""]);
        }
        if (kind === "file-browser") {
            const search = document.createElement("input");
            search.type = "search";
            search.placeholder = "Filter Files";
            search.oninput = () => {
                filter = search.value.toLowerCase();
                for (const [button,file] of buttons) button.hidden = !file.name.toLowerCase().includes(filter);
            };
            header.append(search);
        }
        panel.append(header,message,list);
        const patterns = String(props.filter || "*").toLowerCase().split(/\s+/);
        const directory = entry.file;
        async function populate() {
            const entries = [];
            for await (const file of directory.values()) {
                if (disposed) return;
                if (!validName(file.name) || (!has("show-hidden") && file.name.startsWith("."))) continue;
                if (file.kind !== "directory" && (has("only-folders") || !patterns.some(pattern =>
                    pattern === "*" || (pattern.startsWith("*.") && file.name.toLowerCase().endsWith(pattern.slice(1)))
                    || file.name.toLowerCase() === pattern))) continue;
                if (entries.length === 4096) {
                    message.textContent = "Showing the first 4,096 entries.";
                    break;
                }
                entries.push(file as DirectoryEntry);
            }
            if (disposed) return;
            if (!entries.length) message.textContent = "No matching files.";
            const sort = new Intl.Collator(undefined,{numeric:true});
            entries.sort((a,b) => (has("descending") ? -1 : 1)*sort.compare(a.name,b.name));
            for (const file of entries) {
                const button = document.createElement("button");
                button.textContent = file.name;
                if (icon) button.prepend(icon("",{},file.kind === "directory" ? "/" : file.name));
                button.hidden = !file.name.toLowerCase().includes(filter);
                button.toggleAttribute("data-folder",file.kind === "directory");
                button.setAttribute("aria-pressed","false");
                button.onclick = e => {
                    if (e.detail === 0 || e.detail === 2 || e.pointerType === "touch") open(file);
                    else select(file,e.ctrlKey || e.metaKey);
                };
                button.onkeydown = e => {
                    if (e.key === " ") {
                        e.preventDefault();
                        select(file,true);
                    }
                };
                buttons.set(button,file);
                list.append(button);
            }
        }
        populate().catch(() => { message.textContent = "The browser couldn’t read this folder."; });
    }

    async function fileAction(kind: string, props: Props): Promise<Reply> {
        if (!enabled("files")) return {error:"denied"};
        if (!["read","write","release"].includes(kind)) return {error:"unsupported"};
        const entry = files.get(props.path ?? "");
        if (!entry) return {error:"no-such-file"};
        const {mode,file} = entry;
        if (kind === "release") {
            release(props.path!);
            return {};
        }
        if (kind === "read" && mode === "open") {
            const data = "getFile" in file ? await file.getFile() : file;
            if (data.size > limit) return {error:"too-large"};
            const meta = {name:file.name,type:data.type,size:String(data.size)};
            if (props.encoding === "base64") {
                const bytes = new Uint8Array(await data.arrayBuffer());
                let binary = "";
                for (let i = 0; i < bytes.length; i += 16384)
                    binary += String.fromCharCode(...bytes.subarray(i,i+16384));
                return {...meta,base64:btoa(binary)};
            }
            if (props.encoding && props.encoding !== "utf8") return {error:"unsupported"};
            const text = new TextDecoder("utf-8",{fatal:true}).decode(await data.arrayBuffer());
            return {...meta,text};
        }
        if (kind === "write" && mode === "save") {
            // Consume a save grant even on malformed data or a failed write.
            files.delete(props.path!);
            if (("base64" in props) === ("text" in props)) return {error:"invalid-data"};
            if ((props.base64 ?? props.text ?? "").length > 4*Math.ceil(limit/3)) return {error:"too-large"};
            const bytes = "base64" in props
                ? Uint8Array.from(atob(props.base64!), c => c.charCodeAt(0))
                : new TextEncoder().encode(props.text);
            if (bytes.byteLength > limit) return {error:"too-large"};
            if ("download" in file) {
                const link = document.createElement("a");
                link.download = file.name;
                link.href = URL.createObjectURL(new Blob([bytes],{type:"application/octet-stream"}));
                try { link.click(); }
                finally { setTimeout(() => URL.revokeObjectURL(link.href), 30000); }
                return {name:file.name, download:"true"};
            }
            const writer = await file.createWritable();
            try {
                await writer.write(bytes);
                await writer.close();
            } catch (error) {
                await writer.abort().catch(() => {});
                throw error;
            }
            return {name:file.name};
        }
        return {error:"denied"};
    }

    let pictures: ReturnType<typeof pictureService>|undefined;
    async function run({target,kind,props,id}: ServiceRequest, signal: AbortSignal): Promise<Reply> {
        if (target === "web:capture" && kind === "pixels" && pixels)
            return pixels(Number(props.size),Number(props.x),Number(props.y));
        if (target === "icons:all" && icon) return icon.request(kind,props);
        if (kind === "save" && target && pictures) return pictures.save(target,props);
        if (kind === "file-dialog" && id !== undefined) return fileDialog(props, signal);
        if (guest && kind === "write" && target && typeof props.data === "string") {
            const tty = root.querySelector<HTMLElement>(`[data-kind="tty"][data-id="${CSS.escape(target)}"]`);
            if (!tty || props.data.length > 1024*1024) return {error:"invalid-data"};
            const data = Uint8Array.from(atob(props.data),c=>c.charCodeAt(0));
            const text = new TextDecoder().decode(data).replaceAll("\r","");
            let result = tty.textContent || "";
            for (const part of text.split(/(\x1b\[2J|\x08)/)) {
                if (part === "\x1b[2J") result = "";
                else if (part === "\b") result = result.slice(0,-1);
                else result += part;
            }
            tty.textContent = result.slice(-262144);
            tty.scrollTop = tty.scrollHeight;
            return {};
        }
        if (target === "host:files") return fileAction(kind,props);
        if (target === "apps:opener" && kind === "open") {
            if (!enabled("links")) return {error:"denied"};
            if (!props.url) return {error:"no-app"};
            let url;
            try { url = new URL(props.url); } catch { return {error:"invalid-url"}; }
            if (!["https:","http:"].includes(url.protocol) || url.username || url.password)
                return {error:"denied"};
            if (!active()) return {error:"gesture-required"};
            const tab = window.open("about:blank","_blank");
            if (!tab) return {error:"blocked"};
            tab.opener = null;
            tab.location.replace(url.href);
            return {app:"browser"};
        }
        if (target === "web:clipboard" && kind === "paste") {
            if (!enabled("clipboard")) return {error:"failed"};
            const wanted = String(props.type || "*/*").split(",").map(t => t.split(";")[0].trim());
            if (!wanted.some(t => ["text/plain","text/*","*/*"].includes(t))) return {error:"no-such-type"};
            return {type:"text/plain;charset=utf-8",text:await navigator.clipboard.readText()};
        }
        const view = target && root.querySelector<HTMLElement>(`[data-id="${CSS.escape(target)}"]`);
        if (view && kind === "text-hit") return textHit(view,Number(props["client-x"]),Number(props["client-y"]));
        if (view && kind === "measure" && props.index === undefined) {
            const {x,y,width,height} = view.getBoundingClientRect();
            const number = (n: number) => String(Math.round(n*100)/100);
            return {x:number(x),y:number(y),width:number(width),height:number(height)};
        }
        return {error:"unhandled"};
    }

    // Count characters as the protocol does, not in UTF-16.
    function textHit(view: HTMLElement, x: number, y: number): Reply {
        if (!Number.isFinite(x) || !Number.isFinite(y)) return {error:"nothing"};
        const at = document.caretPositionFromPoint?.(x,y);
        const old = at ? undefined : document.caretRangeFromPoint?.(x,y);
        const node = at?.offsetNode ?? old?.startContainer;
        const text = (node instanceof Element ? node : node?.parentElement)?.closest<HTMLElement>("[data-kind=text]");
        if (!node || !text?.dataset.id || !view.contains(text)) return {error:"nothing"};
        const before = document.createRange();
        before.setStart(text,0);
        before.setEnd(node,at?.offset ?? old?.startOffset ?? 0);
        return {target:text.dataset.id,index:String([...before.toString()].length)};
    }

    // The same open grant used by ?read is required here. Never give an app
    // string to img.src or video.src, even if it looks like a URL.
    function preview(el: HostElement,node: RenderNode) {
        const {kind,props,handle} = node;
        if (["image-picker","annotation-view","print-dialog"].includes(kind)) {
            pictures ??= pictureService({files,grant,enabled,send,limit,fileAction});
            return pictures.mount(el,node);
        }
        if (kind==="file-browser" && guest && root.dataset.app==="explorer") return explorer(el,handle,guest);
        if (kind === "file-view" || kind === "file-browser") return folder(el,node);
        if (kind === "file-preview") {
            const turn=Number(props.turn);
            el.style.transform=[90,180,270].includes(turn) ? "rotate("+turn+"deg)" : "";
        }
        const thumb = kind === "thumbnail";
        const media = kind === "media-view";
        if (media && live && props.capture && (
            root.dataset.app === "camera" && props.capture === "camera" ||
            root.dataset.app === "audio-recorder" && props.capture === "microphone")) {
            el.preview ??= live(el,props.capture);
            return;
        }
        const entry = enabled("files") ? files.get(props.path ?? "") : undefined;
        if (kind === "font") {
            el.preview?.dispose();
            if (entry?.mode !== "open" || !(entry.file instanceof File) || !/^font[0-9]+$/.test(node.id))
                return;
            let face: FontFace | undefined,
                disposed = false;
            el.preview = {
                dispose() {
                    disposed = true;
                    if (face) document.fonts.delete(face);
                    delete el.preview;
                },
            };
            entry.file
                .arrayBuffer()
                .then(async (bytes) => {
                    if (disposed) return;
                    face = new FontFace("BYO-" + node.id, bytes);
                    document.fonts.add(face);
                    await face.load();
                })
                .catch(() => {
                    if (disposed) return;
                    el.hidden = false;
                    el.textContent = "The browser couldn’t display this font.";
                });
            return;
        }
        const previous = el.preview;
        if (previous?.update && previous.path === props.path && previous.modified === props.modified && previous.entry === entry) {
            previous.update(props);
            return;
        }
        previous?.dispose();
        const content = document.createElement("div");
        el.append(content);
        const body = el.body!;
        let url: string|undefined, player: HTMLMediaElement|undefined, last: Props = {}, current = props,disposed = false;
        function report(state: string,error = "") {
            if (!media || disposed) return;
            const events = (current.events || "").split(",").map(e => e.trim());
            if (!events.includes(state === "position" ? "position" : "state")) return;
            const payload: MediaReport = [state,player?.currentTime || 0,player && Number.isFinite(player.duration) ? player.duration : 0,error];
            queueMicrotask(() => {
                if (!disposed && el.isConnected) send(handle,20,payload);
            });
        }
        function reveal() {
            body.hidden = true;
            content.hidden = false;
        }
        function fail(message: string) {
            if (disposed) return;
            report("error",message);
            if (body.childElementCount || thumb) {
                body.hidden = false;
                content.hidden = true;
            } else {
                content.textContent = message;
                reveal();
            }
        }
        function update(next: Props) {
            current = next;
            el.mediaProps = next;
            if (!player || disposed) return;
            player.controls = !media || yes(next.controls);
            if (next.muted !== last.muted) player.muted = yes(next.muted);
            player.loop = yes(next.loop);
            if (next.volume !== last.volume && Number.isFinite(Number(next.volume)))
                player.volume = Math.max(0,Math.min(1,Number(next.volume)));
            if (next.speed !== last.speed && Number(next.speed) >= 0.25 && Number(next.speed) <= 4)
                player.playbackRate = Number(next.speed);
            if (next.position !== last.position && Number.isFinite(Number(next.position)))
                player.currentTime = Math.max(0,Number(next.position));
            if (next.playing !== last.playing || next.autoplay !== last.autoplay) {
                if (yes(next.playing ?? next.autoplay))
                    player.play().catch(e => {
                        if (e.name === "NotAllowedError") {
                            if (player) player.controls = true;
                            report("paused");
                        }
                    });
                else player.pause();
            }
            last = next;
        }
        function dispose() {
            disposed = true;
            entry?.previews?.delete(dispose);
            if (player) {
                player.pause();
                player.removeAttribute("src");
                player.load();
            }
            if (url) URL.revokeObjectURL(url);
            content.remove();
            body.hidden = false;
            delete el.preview;
        }
        el.preview = {path:props.path, modified:props.modified,entry,update,dispose};
        content.hidden = true;
        if (entry?.mode !== "open") return fail("Choose a file to preview it.");
        (entry.previews ??= new Set()).add(dispose);
        const source = entry.file;
        async function load() {
            const file = "getFile" in source ? await source.getFile() : source;
            if (disposed) return;
            if (!media && !thumb && file.type.startsWith("text/")) {
                if (file.size > limit) return fail("This text file exceeds the preview limit.");
                const text = await file.text();
                if (disposed) return;
                const pre = document.createElement("pre");
                pre.textContent = text;
                content.append(pre);
                reveal();
                return;
            }
            if (!media && /^image\/(png|jpeg|gif|webp|avif|bmp|x-icon)$/.test(file.type)) {
                const image = new Image();
                image.alt = file.name;
                image.onload = () => {
                    if (disposed) return;
                    reveal();
                    if (kind === "file-preview" && current.events?.split(",").includes("load"))
                        send(handle,23,[file.type,image.naturalWidth,image.naturalHeight,""]);
                };
                image.onerror = () => fail("The browser couldn’t decode this image.");
                image.src = url = URL.createObjectURL(file);
                content.append(image);
                return;
            }
            if (thumb || !/^(audio|video)\//.test(file.type)) return fail("This file type has no browser preview.");
            player = document.createElement(file.type.startsWith("audio/") ? "audio" : "video");
            if (!player.canPlayType(file.type)) return fail("This browser can’t play this format.");
            player.onerror = () => fail("The browser couldn’t play this file.");
            player.onloadedmetadata = () => report(player?.paused ? "paused" : "playing");
            player.onplaying = () => report("playing");
            player.onpause = () => report("paused");
            player.onended = () => report("ended");
            player.ontimeupdate = () => report("position");
            player.src = url = URL.createObjectURL(file);
            content.append(player);
            reveal();
            report("loading");
            update(current);
        }
        load().catch(() => fail("The browser couldn’t read this file."));
    }

    const commit = ({removed = [],nodes = [],services = []}: Batch) => {
        for (const id of [...removed,...nodes.map(n => n.id)]) {
            dialogs.get(id)?.abort();
            dialogs.delete(id);
        }
        for (const task of services) {
            const controller = new AbortController();
            if (task.id !== undefined) dialogs.set(task.id, controller);
            // Start the picker while user activation is still live. Deliver even
            // immediate results asynchronously, outside the Rust commit callback.
            run(task,controller.signal).catch((error: unknown): Reply => {
                if (!(error instanceof Error)) return {error:"io"};
                if (error.name === "AbortError") return {};
                if (error.name === "NotAllowedError") return {error:"denied"};
                if (["TypeError","InvalidCharacterError"].includes(error.name)) return {error:"invalid-data"};
                return {error:"io"};
            }).then(reply => {
                if (controller.signal.aborted) {
                    for (const path of reply.paths?.split("\n") || []) files.delete(path);
                    return;
                }
                if (task.id !== undefined) dialogs.delete(task.id);
                send(task.ticket,40,reply);
            });
        }
    };
    commit.preview = preview;
    return commit;
}
