// Serve ?pixels from an image chosen by the user. Hold the next request until
// the sample changes, just as the desktop capture daemon does.
export function meter(root: HTMLElement) {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/png,image/jpeg,image/webp";
    input.setAttribute("aria-label", "Choose an Image");
    const preview = document.createElement("canvas");
    preview.hidden = true;
    preview.style.cssText = "max-width:100%;max-height:32vh;cursor:crosshair";
    const context = preview.getContext("2d", { willReadFrequently: true })!;
    const status = document.createElement("span");
    const panel = document.createElement("section");
    panel.append(input, status, preview);
    root.before(panel);
    let request:
        { resolve: (result: Record<string, string>) => void; size: number; x: number; y: number } | undefined;
    let x = 0,
        y = 0,
        revision = 0,
        last = "";
    function sample() {
        if (!request || preview.hidden) return;
        const { resolve, size } = request;
        const cx = Number.isFinite(request.x) ? request.x : x;
        const cy = Number.isFinite(request.y) ? request.y : y;
        const key = [revision, cx, cy, size].join("/");
        if (last === key) return;
        last = key;
        request = undefined;
        const half = Math.floor(size / 2);
        const data = context.getImageData(cx - half, cy - half, size, size).data;
        let pixels = "";
        for (let i = 0; i < data.length; i += 4) {
            pixels +=
                data[i + 3] === 0
                    ? "------"
                    : [data[i], data[i + 1], data[i + 2]]
                          .map((v) => v.toString(16).padStart(2, "0"))
                          .join("");
        }
        resolve({ x: String(cx), y: String(cy), time: String(revision), pixels });
    }
    input.onchange = async () => {
        const file = input.files?.[0];
        if (!file) return;
        try {
            if (file.size > 64 * 1024 * 1024) throw Error();
            const image = await createImageBitmap(file);
            try {
                if (image.width * image.height > 16 * 1024 * 1024) throw Error();
                preview.width = image.width;
                preview.height = image.height;
                context.fillStyle = "white";
                context.fillRect(0, 0, image.width, image.height);
                context.drawImage(image, 0, 0);
                x = Math.floor(image.width / 2);
                y = Math.floor(image.height / 2);
                preview.hidden = false;
                status.textContent = "Click a pixel to sample it.";
                revision++;
                sample();
            } finally {
                image.close();
            }
        } catch {
            status.textContent = "Choose a valid image up to 16 megapixels and 64 MiB.";
        }
    };
    preview.onclick = (event) => {
        const rect = preview.getBoundingClientRect();
        x = Math.floor(((event.clientX - rect.left) * preview.width) / rect.width);
        y = Math.floor(((event.clientY - rect.top) * preview.height) / rect.height);
        sample();
    };
    return (size: number, lockX: number, lockY: number) =>
        new Promise<Record<string, string>>((resolve) => {
            if (!Number.isInteger(size) || size < 1 || size > 65) return resolve({ error: "invalid-size" });
            request?.resolve({ error: "canceled" });
            request = { resolve, size, x: lockX, y: lockY };
            sample();
        });
}
