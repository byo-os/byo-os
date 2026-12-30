// The guest asks the capture service to show its controls and exits.
// Only the subsequent user gesture can invoke the browser's source picker.
export function capture(root: HTMLElement) {
    const button = document.createElement("button");
    button.textContent = "Take Screenshot…";
    button.dataset.kind = "button";
    const message = document.createElement("p");
    const preview = document.createElement("div");
    const video = document.createElement("video");
    video.muted = true;
    button.onclick = async () => {
        let stream: MediaStream | undefined;
        button.disabled = true;
        message.textContent = "";
        try {
            if (!navigator.mediaDevices?.getDisplayMedia) {
                message.textContent = "This browser doesn’t support screen capture.";
                return;
            }
            stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: false });
            video.srcObject = stream;
            await video.play();
            const canvas = document.createElement("canvas");
            canvas.width = video.videoWidth;
            canvas.height = video.videoHeight;
            const ctx = canvas.getContext("2d");
            if (!ctx || !canvas.width || !canvas.height) throw Error("Missing frame");
            ctx.drawImage(video, 0, 0);
            const save = document.createElement("a");
            save.href = canvas.toDataURL();
            save.download = "Screenshot.png";
            save.textContent = "Download Screenshot";
            canvas.style.maxWidth = "100%";
            preview.replaceChildren(save, canvas);
        } catch (e) {
            message.textContent =
                e instanceof DOMException && e.name === "NotAllowedError"
                    ? "Screen capture was canceled or denied."
                    : "The browser couldn’t capture this screen.";
        } finally {
            stream?.getTracks().forEach((track) => track.stop());
            video.srcObject = null;
            button.disabled = false;
        }
    };
    root.dataset.process = "capture";
    root.replaceChildren(button, message, preview);
}
