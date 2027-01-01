// Pictures that programs send as in the graphics protocol of kitty, for `background-image="$img(5)"`. Each is a custom property of the page with its
// address, so what shows one needs to know nothing else, and sees another one right away.
function pictures(root: HTMLElement, answer: (text: string) => void) {
    interface Sending { keys: Map<string, string>; parts: string[] }
    const shown = new Map<string, string>();
    /** The newest upload of each, as they aren't always done in that order */
    const newest = new Map<string, number>();
    let sending: Sending | undefined, count = 0;

    function put(id: string, url?: string) {
        const old = shown.get(id);
        if (url) {
            shown.set(id, url);
            root.style.setProperty("--img-" + id, `url("${url}")`);
        } else {
            shown.delete(id);
            root.style.removeProperty("--img-" + id);
        }
        if (old) URL.revokeObjectURL(old);
    }

    async function made({ keys, parts }: Sending) {
        let bytes = Uint8Array.from(atob(parts.join("")), (c) => c.charCodeAt(0));
        if (keys.get("o") === "z") bytes = new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate"))).arrayBuffer());
        const format = keys.get("f") ?? "32";
        if (format === "100") return new Blob([bytes], { type: "image/png" });
        const width = Number(keys.get("s")), height = Number(keys.get("v"));
        const pixels = new ImageData(width, height);
        if (format === "24") {
            for (let i = 0, to = 0; to < pixels.data.length; i += 3, to += 4) pixels.data.set([bytes[i], bytes[i + 1], bytes[i + 2], 255], to);
        } else pixels.data.set(bytes.subarray(0, pixels.data.length));
        const canvas = new OffscreenCanvas(width, height);
        canvas.getContext("2d")!.putImageData(pixels, 0, 0);
        return canvas.convertToBlob();
    }

    return (payload: string) => {
        const cut = payload.indexOf(";"), control = cut < 0 ? payload : payload.slice(0, cut);
        const keys = new Map(control.split(",").map((pair) => pair.split("=", 2) as [string, string]));
        const id = keys.get("i") ?? "", action = keys.get("a") ?? "t";
        if (sending) {
            // The others only say whether there are more.
            sending.parts.push(payload.slice(cut + 1));
        } else if (action === "d") {
            if (!/^\d+$/.test(id)) return;
            newest.delete(id);
            return put(id);
        } else if (!"tT".includes(action) || !/^\d+$/.test(id)) return;
        // It is in a file, which a page can't open. The orchestrator sends the data instead.
        else if ((keys.get("t") ?? "d") !== "d") return answer(`\x1b_Gi=${id};EBADF:no files\x1b\\`);
        else sending = { keys, parts: [payload.slice(cut + 1)] };
        if (keys.get("m") === "1") return;
        const one = sending, name = one.keys.get("i")!, number = ++count;
        sending = undefined;
        newest.set(name, number);
        made(one).then((blob) => newest.get(name) === number && put(name, URL.createObjectURL(blob)), console.error);
    };
}
