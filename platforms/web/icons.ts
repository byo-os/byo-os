// Only a host-supplied base and validated catalogue filenames ever reach the
// network. Never interpret app props as URLs or insert SVG markup into the DOM.
type IconIndex = Record<string,string>;
declare const bundledIcons: Record<string,IconIndex>;
type IconService = ReturnType<typeof iconService>;
interface IconAsset {
    key: string;
    theme: string;
    file: string;
    image: HTMLImageElement;
}

function iconService(root: HTMLElement, api: WebExports) {
    const encoder = new TextEncoder(), decoder = new TextDecoder();
    const indexes = new Map<string,Promise<IconIndex>>();
    const images = new Map<string,Promise<HTMLImageElement|null>>();
    const redraw = new WeakMap<Element,() => void>();
    const base = root.dataset.iconBase;
    const directory = base ? new URL(base.replace(/\/?$/, "/"), document.baseURI) : null;
    if (directory && !["http:","https:"].includes(directory.protocol))
        throw new Error("Serve the icon directory over HTTP or HTTPS.");

    function result(length: number) {
        const offset = api.input_buffer(length);
        return decoder.decode(new Uint8Array(api.memory.buffer,offset,length)).split("\n");
    }

    function candidates(names: string, path?: string) {
        const input = encoder.encode(names.replaceAll("\0","") + (path === undefined ? "" : "\0" + path));
        const start = api.input_buffer(input.length);
        new Uint8Array(api.memory.buffer,start,input.length).set(input);
        return result(api.icon_candidates());
    }

    async function read(relative: string) {
        const response = await fetch(new URL(relative,directory!), {
            credentials:"omit", referrerPolicy:"no-referrer", signal:AbortSignal.timeout(8000),
        });
        if (!response.ok) throw new Error("Icon asset unavailable");
        return response;
    }

    async function index(group: string): Promise<IconIndex> {
        const response = await read(group+"/index.json");
        const data: unknown = await response.json();
        const entries: IconIndex = Object.create(null);
        if (data && typeof data === "object") {
            for (const [key,file] of Object.entries(data)) {
                if (typeof file === "string" && /^[a-z0-9_+-]+\.(png|svg)$/i.test(file)) entries[key] = file;
            }
        }
        return entries;
    }

    async function catalogue(group: string) {
        if (!directory) return bundledIcons[group];
        if (!indexes.has(group)) indexes.set(group,index(group).then(entries =>
            Object.assign(entries,bundledIcons[group])
        ).catch(() => {
            indexes.delete(group);
            return bundledIcons[group];
        }));
        return indexes.get(group)!;
    }

    // A desktop guest can publish a whole catalogue in one batch. Bound
    // concurrent decodes, and keep sharing a request until it finishes.
    let loading = 0;
    const waiting: (()=>void)[] = [];
    async function load(file: string) {
        if (loading >= 8) await new Promise<void>(resume=>waiting.push(resume));
        else loading++;
        try { return await decode(file); }
        finally {
            const resume = waiting.shift();
            if (resume) resume();
            else loading--;
        }
    }

    async function decode(file: string) {
        const image = new Image();
        if (file.startsWith("data:")) image.src = file;
        else {
            const response = await read(file);
            const bytes = await response.arrayBuffer();
            if (bytes.byteLength > 1024*1024) throw new Error("Icon too large");
            const type = file.endsWith(".svg") ? "image/svg+xml" : "image/png";
            image.src = await new Promise<string>((resolve,reject) => {
                const reader = new FileReader();
                reader.onload = () => resolve(String(reader.result));
                reader.onerror = () => reject(reader.error);
                reader.readAsDataURL(new Blob([bytes],{type}));
            });
        }
        await image.decode();
        return image;
    }

    function themesFor(set: string, props: Props) {
        const paper = root.dataset.theme === "paper";
        const requested = set === "sf" ? props["symbol-theme"] : props["icon-theme"];
        const theme = requested ?? (paper ? set === "sf" ? "NudgeMonochrome" : "NudgeFlat" : "Nudge");
        return theme === "NudgeFlat" || (theme === "NudgeMonochrome" && set === "sf")
            ? [theme,"Nudge"] : ["Nudge"];
    }

    async function resolve(keys: string[], props: Props): Promise<IconAsset|string|undefined> {
        for (const key of keys) {
            if (key.startsWith("emoji:")) return key;
            const [set,name] = key.split(":");
            if (!name || (set !== "sf" && set !== "fd")) continue;
            for (const theme of themesFor(set,props)) {
                const group = theme+"/"+set;
                const core = bundledIcons[group];
                const entries = Object.hasOwn(core,name) ? core : await catalogue(group);
                if (!Object.hasOwn(entries,name)) continue;
                const file = entries[name].startsWith("data:") ? entries[name] : group+"/"+entries[name];
                if (!images.has(file)) {
                    images.set(file,load(file).catch(() => null).then(image => {
                        if (images.size > 256 || !image) images.delete(file);
                        return image;
                    }));
                }
                const image = await images.get(file);
                if (image) return {key,theme,file,image};
            }
        }
        return undefined;
    }

    function accentFor(props: Props) {
        if (!flag(props.accent)) return "";
        const color = getComputedStyle(root).accentColor;
        return color === "auto" ? "" : color;
    }

    function raster(found: IconAsset, size: number, accent: string) {
        const {image,theme} = found;
        const scale = Math.min(size/Math.max(image.naturalWidth,image.naturalHeight),
            image.src.startsWith("data:image/svg+xml") ? Infinity : 1);
        const canvas = document.createElement("canvas");
        canvas.width = Math.max(1,Math.round(image.naturalWidth*scale));
        canvas.height = Math.max(1,Math.round(image.naturalHeight*scale));
        const context = canvas.getContext("2d");
        if (!context) return null;
        context.drawImage(image,0,0,canvas.width,canvas.height);
        if (theme === "NudgeMonochrome") {
            context.globalCompositeOperation = "source-in";
            context.fillStyle = accent || "#808080";
            context.fillRect(0,0,canvas.width,canvas.height);
        } else if (accent) {
            context.fillStyle = accent;
            const hex = context.fillStyle;
            if (/^#[0-9a-f]{6}$/i.test(hex)) {
                const pixels = context.getImageData(0,0,canvas.width,canvas.height);
                const length = pixels.data.byteLength;
                const offset = api.input_buffer(length);
                new Uint8Array(api.memory.buffer,offset,length).set(pixels.data);
                api.icon_tint(parseInt(hex.slice(1),16));
                pixels.data.set(new Uint8Array(api.memory.buffer,offset,length));
                context.putImageData(pixels,0,0);
            }
        }
        return canvas;
    }

    function icon(names: string, props: Props = {}, path?: string) {
        const el = document.createElement("span");
        el.className = "byo-icon";
        el.setAttribute("aria-hidden","true");
        const keys = candidates(names,path);
        let revision = 0;
        async function paint() {
            const current = ++revision;
            const found = await resolve(keys,props);
            if (current !== revision) return;
            el.replaceChildren();
            el.removeAttribute("style");
            delete el.dataset.icon;
            if (!found) return;
            if (typeof found === "string") {
                el.textContent = found.slice(6);
                el.dataset.icon = found;
                return;
            }
            const accent = accentFor(props);
            const tinted = accent && found.theme !== "NudgeMonochrome"
                ? raster(found,Math.min(1024,(Number(props.size) || 24)*2),accent) : null;
            const image = "url(" + JSON.stringify(tinted?.toDataURL() ?? found.image.src) + ")";
            if (found.theme === "NudgeMonochrome") {
                el.style.mask = image + " center / contain no-repeat";
                el.style.backgroundColor = accent || "currentColor";
            } else {
                el.style.backgroundImage = image;
            }
            el.dataset.icon = found.key;
        }
        redraw.set(el,paint);
        void paint();
        return el;
    }

    async function list(set: Prop): Promise<Reply> {
        if (set === "app") return {themes:"",count:"0",text:""};
        if (set !== "fd" && set !== "sf" && set !== "mime") return {error:"no-such-set"};
        const namespace = set === "mime" ? "fd" : set;
        const themes = themesFor(namespace,{});
        const catalogs = await Promise.all(themes.map(theme => catalogue(theme+"/"+namespace)));
        const names = set === "mime" ? result(api.icon_types()) : catalogs.flatMap(Object.keys);
        const lines = [...new Set(names)].sort().map(name => {
            const keys = set === "mime" ? candidates("mime:"+name).map(k => k.slice(3)) : [name];
            const group = set === "mime" ? name.split("/")[0] : "";
            const ids = catalogs.flatMap((c,i) => keys.some(k => Object.hasOwn(c,k)) ? [i] : []);
            return [name,group,ids.join(" ")].join("\t");
        });
        return {count:String(lines.length),themes:themes.join("\n"),text:lines.join("\n")};
    }

    icon.request = async (kind: string, props: Props): Promise<Reply> => {
        if (kind === "icons") return list(props.set);
        if (kind !== "icon" && kind !== "picture") return {error:"unsupported"};
        const found = await resolve(candidates(props.name ?? ""),props);
        if (!found || typeof found === "string") return {error:"no-such-icon"};
        const {key,theme,file} = found;
        if (kind === "icon") {
            const [set,name] = key.split(":");
            const entries = await catalogue(theme+"/"+set);
            const same = Object.keys(entries).filter(n => n !== name && entries[n] === entries[name]);
            const source = file.startsWith("data:") ? "embedded/"+theme+"/"+set+"/"+name : file;
            return {name:key,theme,found:name,file:source,files:theme+"\t"+source,same:same.sort().join(" ")};
        }
        const size = Math.max(8,Math.min(1024,Math.floor(Number(props.size) || 256)));
        const canvas = raster(found,size,accentFor(props));
        if (!canvas) return {error:"failed"};
        return {type:"image/png",width:String(canvas.width),height:String(canvas.height),
            data:canvas.toDataURL().split(",")[1]};
    };
    new MutationObserver(() => {
        for (const el of root.querySelectorAll(".byo-icon")) redraw.get(el)?.();
    }).observe(root,{attributes:true,attributeFilter:["data-theme","data-mode"]});
    return icon;
}
