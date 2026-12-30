// All decoded inputs and exported files stay inside the grant broker.
// Browser print dialogs cannot tell us whether the user actually printed.
interface PictureView {
    props: Props;
    dispose(): void;
    bitmap?: ImageBitmap;
    drawing?: ReturnType<typeof ink>;
}
function pictureService({files,grant,enabled,send,limit,fileAction}: {
    files: Map<string,Grant>;
    grant(file: File,mode: "open"): string;
    enabled(name: string): boolean;
    send: Send;
    limit: number;
    fileAction(kind: string,props: Props): Promise<Reply>;
}) {
    const views = new Map<string,PictureView>();
    const formats = ["image/png","image/jpeg","image/webp"];
    const safeSize = (w: number,h: number) => w > 0 && h > 0 && w <= 8192 && h <= 8192 && w*h <= 16777216;
    const encode = (canvas: HTMLCanvasElement,type: string) => new Promise<Blob>((resolve,reject) =>
        canvas.toBlob(blob => blob?.type === type && blob.size <= limit ? resolve(blob) :
            reject(new Error("The image is too large or the format is unavailable.")),type,0.94));

    function exportFile(blob: Blob) {
        if (files.size >= 128) throw new Error("Too many files are open.");
        const file = new File([blob],"Image."+blob.type.slice(6),{type:blob.type});
        return grant(file,"open");
    }
    async function save(target: string,props: Props): Promise<Reply> {
        const view = views.get(target);
        if (!enabled("files")) return {error:"denied"};
        if (!view?.drawing) return {error:"unsupported"};
        if (props.data !== undefined && props.data.trim() !== view.drawing.data().trim())
            return {error:"unsupported-marks"};
        const type = "image/"+(props.format || "png");
        if (!formats.includes(type)) return {error:"unsupported"};
        const blob = await encode(view.drawing.canvas,type);
        if (view !== views.get(target)) return {error:"cancelled"};
        if (!props.to) return {path:exportFile(blob),flattened:true};
        const bytes = new Uint8Array(await blob.arrayBuffer());
        let data = "";
        for (let i=0;i<bytes.length;i+=16384) data += String.fromCharCode(...bytes.subarray(i,i+16384));
        const reply = await fileAction("write",{path:props.to,base64:btoa(data)});
        return reply.error ? reply : {...reply,path:props.to,flattened:true};
    }

    function mount(el: HostElement,node: RenderNode) {
        const {kind,id,props,handle} = node;
        const picker = kind === "image-picker", print = kind === "print-dialog";
        const old = views.get(id);
        if (old?.drawing && old.props.path === props.path && old.props.modified === props.modified) {
            // Echoing the latest !change must preserve the undo stack.
            const unchanged = old.props.data === props.data || old.drawing.data() === props.data;
            if (unchanged && ["tool","color","width","read-only","tools"].every(key => old.props[key] === props[key])) {
                old.props = props;
                return;
            }
            if (unchanged) props.data = old.drawing.data();
        }
        old?.dispose();
        const entries = new Set<Grant>();
        const view: PictureView = {props,dispose};
        views.set(id,view);
        el.preview = view;
        const alive = () => views.get(id) === view;
        function dispose() {
            if (!alive()) return;
            views.delete(id);
            for (const entry of entries) entry.previews?.delete(dispose);
            view.bitmap?.close();
            el.replaceChildren();
            delete el.preview;
        }
        function button(text: string,fn: () => void) {
            const b = document.createElement("button");
            b.textContent = text;
            b.onclick = fn;
            return b;
        }
        const status = document.createElement("p");
        status.setAttribute("role","status");
        const body = document.createElement("div");
        el.replaceChildren(body,status);
        if (picker || print) {
            const title = document.createElement("strong");
            title.textContent = props.title || (picker ? "Choose Image" : "Print");
            el.setAttribute("aria-label",title.textContent);
            const cancel = () => send(handle,1);
            el.oncancel = e => { e.preventDefault(); cancel(); };
            el.prepend(title);
            el.append(button("Cancel",cancel));
        }
        const fail = (cause: unknown) => {
            const error = cause instanceof Error ? cause : new Error("Couldn’t load this image.");
            if (!alive()) return;
            status.textContent = error.message;
            if (!picker && !print) queueMicrotask(() => {
                if (alive()) send(handle,23,["",0,0,error.message]);
            });
        };
        async function read(path: string = "") {
            const entry = files.get(path);
            if (!alive() || entry?.mode !== "open") throw new Error("Choose an image to open it.");
            entries.add(entry);
            (entry.previews ??= new Set()).add(dispose);
            return "getFile" in entry.file ? entry.file.getFile() : entry.file;
        }
        async function decode(file: File) {
            if (!formats.includes(file.type) || file.size > limit)
                throw new Error("Choose a PNG, JPEG or WebP image up to 8 MB.");
            const bitmap = await createImageBitmap(file);
            if (!alive() || !safeSize(bitmap.width,bitmap.height)) {
                bitmap.close();
                throw new Error("The image exceeds the browser size limit.");
            }
            return bitmap;
        }
        async function load(file: File) {
            const bitmap = await decode(file);
            view.bitmap = bitmap;
            const canvas = document.createElement("canvas");
            canvas.width = bitmap.width;
            canvas.height = bitmap.height;
            body.replaceChildren(canvas);
            const context = canvas.getContext("2d")!;
            context.drawImage(bitmap,0,0);
            if (picker) {
                const ratio = String(props.ratio || "").split(":").map(Number);
                const aspect = (Number(props.width) / Number(props.height)) || ratio[0]/ratio[1] || bitmap.width/bitmap.height;
                let width = Number(props.width) || Math.min(bitmap.width,bitmap.height*aspect);
                let height = Number(props.height) || width/aspect;
                const scale = Math.min(1,(Number(props["max-size"]) || Infinity)/Math.max(width,height));
                width = Math.round(width*scale);
                height = Math.round(height*scale);
                if (!safeSize(width,height)) throw new Error("Choose a smaller output size.");
                canvas.width = width;
                canvas.height = height;
                if (props.shape === "round") canvas.style.borderRadius = "50%";
                const slider = (label: string,max: number,value: number) => {
                    const input = document.createElement("input");
                    input.type = "range";
                    input.min = max === 5 ? "1" : "0";
                    input.max = String(max);
                    input.step = "0.01";
                    input.value = String(value);
                    input.setAttribute("aria-label",label);
                    input.oninput = draw;
                    body.append(document.createTextNode(label),input);
                    return input;
                };
                const zoom = slider("Zoom",5,1), x = slider("Horizontal",1,0.5), y = slider("Vertical",1,0.5);
                function draw() {
                    const factor = Math.max(width/bitmap.width,height/bitmap.height)*zoom.valueAsNumber;
                    const w = width/factor, h = height/factor;
                    context.clearRect(0,0,width,height);
                    context.save();
                    if (props.shape === "round" && yes(props["cut-out"])) {
                        context.beginPath();
                        context.ellipse(width/2,height/2,width/2,height/2,0,0,2*Math.PI);
                        context.clip();
                    }
                    context.drawImage(bitmap,(bitmap.width-w)*x.valueAsNumber,(bitmap.height-h)*y.valueAsNumber,w,h,0,0,width,height);
                    context.restore();
                }
                draw();
                const accept = button(props.accept || "Choose",async () => {
                    accept.disabled = true;
                    try {
                        const type = "image/"+(props.format || "png");
                        if (!formats.includes(type)) throw new Error("Unsupported image format.");
                        const blob = await encode(canvas,type);
                        if (alive()) send(handle,24,[exportFile(blob),type,width,height]);
                    } catch (error) { fail(error); accept.disabled = false; }
                });
                body.append(accept);
            } else {
                view.drawing = ink(canvas,bitmap,node,body,send);
                send(handle,23,[file.type,bitmap.width,bitmap.height,""]);
            }
        }
        async function pages() {
            const paths = (props.paths || props.path || "").split("\n");
            if (paths.length > 32) throw new Error("Choose up to 32 pictures.");
            const frame = document.createElement("iframe");
            frame.title = "Print Preview";
            body.append(frame);
            // A frame only has a document after attachment.
            await Promise.resolve();
            if (!alive()) return;
            const doc = frame.contentDocument!;
            const style = doc.createElement("style");
            style.textContent = "canvas { display:block; max-width:100%; max-height:98vh; break-after:page; margin:auto; } canvas:last-child { break-after:auto; }";
            doc.head.append(style);
            let pixels = 0;
            for (const path of paths) {
                const bitmap = await decode(await read(path));
                pixels += bitmap.width*bitmap.height;
                if (pixels > 32000000) { bitmap.close(); throw new Error("Choose fewer pictures to print."); }
                const page = doc.createElement("canvas");
                page.width = bitmap.width;
                page.height = bitmap.height;
                page.getContext("2d")!.drawImage(bitmap,0,0);
                bitmap.close();
                doc.body.append(page);
            }
            body.append(button("Print…",() => {
                frame.contentWindow?.print();
                if (alive()) send(handle,1);
            }));
        }
        if (!enabled("files")) return fail(new Error("File access is disabled."));
        if (print) pages().catch(fail);
        else if (picker && !props.path) {
            const input = document.createElement("input");
            input.type = "file";
            input.accept = formats.join(",");
            input.onchange = () => {
                if (input.files?.length) load(input.files[0]).catch(fail);
            };
            body.append(input);
        } else read(props.path).then(load).catch(fail);
    }
    return {mount,save};
}

// Round-trip the single-page pen subset of the desktop marks format. Refuse
// unsupported markup instead of silently dropping it from a flattened export.
interface Stroke {points: [number,number][]; color: string; width: number}
function ink(canvas: HTMLCanvasElement,bitmap: ImageBitmap,{props,handle}: RenderNode,body: HTMLElement,send: Send) {
    const ctx = canvas.getContext("2d")!;
    const page = "+page _ number=1";
    const strokes: Stroke[] = [], undone: Stroke[] = [];
    const initial = (props.data || "").trim();
    if (initial) {
        const rows = initial.split("\n");
        if (rows.shift() !== page) throw new Error("This view supports single-page pen marks.");
        for (const row of rows) {
            const match = /^\+pen _ at="([0-9., ]+)" color="(#[a-f0-9]{6})" width="([0-9.]+)"$/i.exec(row);
            if (!match || !(+match[3]>0)) throw new Error("Unsupported annotation data.");
            const points = match[1].split(" ").map(p => p.split(",").map(Number));
            if (!points.every((p): p is [number,number] => p.length === 2 && p.every(Number.isFinite))) throw new Error("Invalid pen coordinates.");
            strokes.push({points,color:match[2],width:+match[3]});
        }
    }
    const data = () => [page,...strokes.map(s => '+pen _ at="'+s.points.join(" ")+'" color="'+s.color+'" width="'+s.width+'"')].join("\n");
    function draw(s: Stroke) {
        ctx.strokeStyle = s.color;
        ctx.lineWidth = s.width;
        ctx.lineCap = ctx.lineJoin = "round";
        ctx.beginPath();
        ctx.moveTo(...s.points[0]);
        for (const point of s.points) ctx.lineTo(...point);
        ctx.stroke();
    }
    function render() {
        ctx.clearRect(0,0,canvas.width,canvas.height);
        ctx.drawImage(bitmap,0,0);
        for (const stroke of strokes) draw(stroke);
    }
    render();
    if (yes(props["read-only"])) return {data,canvas};
    if (props.tool && props.tool !== "pen") throw new Error("Only the pen is available in this view.");
    const color = document.createElement("input");
    color.type = "color";
    color.setAttribute("aria-label","Pen Color");
    color.value = props.color || "#165dd8";
    const undo = document.createElement("button"), redo = document.createElement("button");
    undo.textContent = "Undo";
    redo.textContent = "Redo";
    if (yes(props.tools)) body.prepend(color,undo,redo);
    let active: Stroke|null = null;
    function change() {
        undo.disabled = !strokes.length;
        redo.disabled = !undone.length;
        send(handle,25,[data(),!!strokes.length,!!undone.length]);
    }
    undo.disabled = !strokes.length;
    redo.disabled = true;
    undo.onclick = () => { if (strokes.length) { undone.push(strokes.pop()!); render(); change(); } };
    redo.onclick = () => { if (undone.length) { strokes.push(undone.pop()!); render(); change(); } };
    const point = (e: PointerEvent): [number,number] => {
        const box = canvas.getBoundingClientRect();
        const axis = (v: number,n: number) => Math.round(Math.min(n,Math.max(0,v*n))*10)/10;
        return [axis((e.clientX-box.left)/box.width,canvas.width),axis((e.clientY-box.top)/box.height,canvas.height)];
    };
    canvas.style.touchAction = "none";
    canvas.onpointerdown = e => {
        if (active || e.button !== 0) return;
        canvas.setPointerCapture(e.pointerId);
        active = {points:[point(e)],width:Math.max(1,Math.min(512,Number(props.width)||4)),color:color.value};
    };
    canvas.onpointermove = e => {
        if (!active || !canvas.hasPointerCapture(e.pointerId)) return;
        const previous = active.points.at(-1)!;
        const next = point(e);
        active.points.push(next);
        draw({...active,points:[previous,next]});
    };
    canvas.onpointerup = e => {
        if (!active || !canvas.hasPointerCapture(e.pointerId)) return;
        active.points.push(point(e));
        draw(active);
        strokes.push(active);
        active = null;
        undone.length = 0;
        change();
    };
    canvas.onlostpointercapture = () => { if (active) {active = null; render();} };
    return {data,canvas};
}
