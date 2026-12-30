// The direct RGBA subset sent by byo_kit::out. No file or URL transfers.
// Keep uploads and views independent so either can arrive first.
function kittyGraphics() {
    const images = new Map<string, { url: string; size: number }>();
    const views = new Map<HTMLElement, string>();
    const gradients = new WeakMap<HTMLElement,string>();
    const limit = 64 * 1024 * 1024;
    let used = 0;
    let partial: { id: string; width: number; height: number; chunks: string[]; length: number } | undefined;

    function paint(el: HTMLElement, id: string) {
        const image = images.get(id);
        const gradient = gradients.get(el) || "";
        el.style.backgroundImage = image ? 'url("' + image.url + '")' + (gradient ? ", " + gradient : "") : gradient;
        el.style.backgroundSize = "100% 100%";
        el.style.backgroundRepeat = "no-repeat";
    }

    function bind(el: HTMLElement, value?: Prop) {
        const match = typeof value === "string" && /^\$img\((\d+)(?:\s+@[\d.]+x)?\)$/.exec(value);
        if (match) {
            gradients.set(el,el.style.backgroundImage);
            views.set(el, match[1]);
            paint(el, match[1]);
        } else views.delete(el);
    }

    function receive(payload: string) {
        const split = payload.indexOf(";");
        const header = split < 0 ? payload : payload.slice(0, split);
        const data = split < 0 ? "" : payload.slice(split + 1);
        const fields = new Map(header.split(",").map((pair) => [pair[0], pair.slice(2)] as const));
        const id = fields.get("i");
        if (fields.has("a") || id) {
            partial = undefined;
            if (!id || !/^\d+$/.test(id)) return;
            if (fields.get("a") === "d" && fields.get("d") === "I") {
                used -= images.get(id)?.size ?? 0;
                images.delete(id);
                for (const [el, key] of views) if (key === id) paint(el, id);
                return;
            }
            if (
                fields.get("a") !== "t" ||
                fields.get("f") !== "32" ||
                fields.has("o") ||
                (fields.get("t") ?? "d") !== "d"
            )
                return;
            const width = Number(fields.get("s")),
                height = Number(fields.get("v"));
            if (![width, height].every((n) => Number.isInteger(n) && n > 0 && n <= 8192)) return;
            if (used - (images.get(id)?.size ?? 0) + width * height * 4 > limit) return;
            partial = { id, width, height, chunks: [], length: 0 };
        }
        if (!partial) return;
        const image = partial;
        const size = image.width * image.height * 4;
        image.length += data.length;
        if (!data || image.length > 4 * Math.ceil(size / 3) || image.chunks.length >= 32768) {
            partial = undefined;
            return;
        }
        image.chunks.push(data);
        if (fields.get("m") === "1") return;
        partial = undefined;
        let bytes;
        try {
            bytes = atob(image.chunks.join(""));
        } catch {
            return;
        }
        if (bytes.length !== size) return;
        const canvas = document.createElement("canvas");
        canvas.width = image.width;
        canvas.height = image.height;
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        const pixels = ctx.createImageData(image.width, image.height);
        for (let i = 0; i < size; i++) pixels.data[i] = bytes.charCodeAt(i);
        ctx.putImageData(pixels, 0, 0);
        used += size - (images.get(image.id)?.size ?? 0);
        images.set(image.id, { size, url: canvas.toDataURL() });
        for (const [el, key] of views) if (key === image.id) paint(el, key);
    }
    return { bind, receive };
}
