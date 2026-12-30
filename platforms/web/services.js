// One broker per mount. A path is a session-local capability, never a system
// pathname. Open handles cannot be written, even after a successful read.
function browserServices(root, send) {
    const files = new Map();
    const dialogs = new Map();
    const limit = 8 * 1024 * 1024;
    const enabled = name => root.hasAttribute("data-allow-" + name);
    const active = () => navigator.userActivation?.isActive === true;
    const validName = s => s && s !== "." && s !== ".." && !/[\x00-\x1f/\\]/.test(s);

    function formats(props) {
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

    function inputFiles(accept, multiple, signal) {
        return new Promise((resolve, reject) => {
            const input = document.createElement("input");
            input.type = "file";
            input.hidden = true;
            input.accept = accept;
            input.multiple = multiple;
            const finish = result => {
                input.remove();
                resolve(result);
            };
            input.onchange = () => finish([...input.files]);
            input.oncancel = () => finish([]);
            signal.addEventListener("abort", () => finish([]), {once:true});
            root.append(input);
            try { input.click(); }
            catch (e) { input.remove(); reject(e); }
        });
    }

    async function choose(props, signal) {
        if (!enabled("files")) return {error:"denied"};
        if (!active()) return {error:"gesture-required"};
        const {mode = "open"} = props;
        const {label, types, accept} = formats(props);
        const multiple = [true,"true","1"].includes(props.multiple);
        let chosen;
        if (mode === "open") {
            if (window.showOpenFilePicker) {
                try { chosen = await window.showOpenFilePicker({multiple, types}); }
                catch (e) {
                    if (e.name !== "SecurityError" && e.name !== "NotSupportedError") throw e;
                }
            }
            if (signal.aborted) return {};
            chosen ??= await inputFiles(accept, multiple, signal);
        } else if (mode === "save") {
            const suggestedName = validName(props.name) ? props.name : "Untitled";
            if (window.showSaveFilePicker) {
                try { chosen = [await window.showSaveFilePicker({suggestedName, types})]; }
                catch (e) {
                    if (e.name !== "SecurityError" && e.name !== "NotSupportedError") throw e;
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
        const paths = chosen.map(file => {
            const key = crypto.getRandomValues(new Uint32Array(4)).join("-");
            const path = "byo-file://" + key + "/" + encodeURIComponent(file.name);
            files.set(path, {mode,file});
            return path;
        });
        return {paths:paths.join("\n"), filter:label};
    }

    async function fileAction(kind, props) {
        if (!enabled("files")) return {error:"denied"};
        if (!["read","write","release"].includes(kind)) return {error:"unsupported"};
        const entry = files.get(props.path);
        if (!entry) return {error:"no-such-file"};
        const {mode,file} = entry;
        if (kind === "release") {
            files.delete(props.path);
            return {};
        }
        if (kind === "read" && mode === "open") {
            const data = file.getFile ? await file.getFile() : file;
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
            files.delete(props.path);
            if (("base64" in props) === ("text" in props)) return {error:"invalid-data"};
            if ((props.base64 ?? props.text).length > 4*Math.ceil(limit/3)) return {error:"too-large"};
            const bytes = "base64" in props
                ? Uint8Array.from(atob(props.base64), c => c.charCodeAt(0))
                : new TextEncoder().encode(props.text);
            if (bytes.byteLength > limit) return {error:"too-large"};
            if (file.download) {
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

    async function run({target,kind,props,id}, signal) {
        if (kind === "file-dialog" && id !== undefined) return choose(props, signal);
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
        return {error:"unsupported"};
    }

    return ({removed = [],nodes = [],services = []}) => {
        for (const id of [...removed,...nodes.map(n => n.id)]) {
            dialogs.get(id)?.abort();
            dialogs.delete(id);
        }
        for (const task of services) {
            const controller = new AbortController();
            if (task.id !== undefined) dialogs.set(task.id, controller);
            // Start the picker while user activation is still live. Deliver even
            // immediate results asynchronously, outside the Rust commit callback.
            run(task,controller.signal).catch(error => {
                if (error.name === "AbortError") return {};
                if (error.name === "NotAllowedError") return {error:"denied"};
                if (["TypeError","InvalidCharacterError"].includes(error.name)) return {error:"invalid-data"};
                return {error:"io"};
            }).then(reply => {
                if (controller.signal.aborted) {
                    for (const path of reply.paths?.split("\n") || []) files.delete(path);
                    return;
                }
                dialogs.delete(task.id);
                send(task.ticket,40,JSON.stringify(reply));
            });
        }
    };
}
