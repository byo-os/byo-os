// Keep the source in memory for non-destructive trimming. Export signed
// 16-bit PCM so selection boundaries do not depend on compressed packets.
function wav(buffer: AudioBuffer, from: number, to: number) {
    const rate = buffer.sampleRate;
    const start = Math.round(from * rate);
    const end = Math.min(buffer.length, Math.round(to * rate));
    if (!Number.isFinite(start + end) || start < 0 || start >= end) throw Error("Invalid range");
    const channels = Array.from({ length: buffer.numberOfChannels }, (_, i) => buffer.getChannelData(i));
    const stride = channels.length * 2;
    const size = (end - start) * stride;
    const bytes = new Uint8Array(44 + size);
    const view = new DataView(bytes.buffer);
    const tag = (at: number, text: string) => bytes.set(new TextEncoder().encode(text), at);
    tag(0, "RIFF");
    view.setUint32(4, 36 + size, true);
    tag(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, channels.length, true);
    view.setUint32(24, rate, true);
    view.setUint32(28, rate * stride, true);
    view.setUint16(32, stride, true);
    view.setUint16(34, 16, true);
    tag(36, "data");
    view.setUint32(40, size, true);
    let offset = 44;
    for (let i = start; i < end; i++)
        for (const channel of channels) {
            view.setInt16(offset, Math.max(-32768, Math.min(32767, Math.round(channel[i] * 32768))), true);
            offset += 2;
        }
    return new Blob([bytes], { type: "audio/wav" });
}

export function live(element: HTMLElement, source: string) {
    const camera = source === "camera";
    const panel = document.createElement("section");
    const start = document.createElement("button");
    const finish = document.createElement("button");
    const cancel = document.createElement("button");
    const status = document.createElement("p");
    status.role = "status";
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.style.maxHeight = "45vh";
    const output = document.createElement("section");
    panel.append(start, finish, cancel, status, video, output);
    element.append(panel);
    start.textContent = camera ? "Start Camera" : "Record";
    finish.textContent = camera ? "Take Photo" : "Stop Recording";
    cancel.textContent = "Turn Off Camera";
    let stream: MediaStream | undefined, recorder: MediaRecorder | undefined, timer: number | undefined;
    let url: string | undefined;
    let disposed = false;
    function state(active: boolean) {
        start.disabled = false;
        start.hidden = active;
        finish.hidden = !active;
        video.hidden = cancel.hidden = !camera || !active;
    }
    state(false);
    function release() {
        clearTimeout(timer);
        stream?.getTracks().forEach((track) => track.stop());
        stream = undefined;
        video.srcObject = null;
        state(false);
    }
    function dispose() {
        disposed = true;
        window.removeEventListener("pagehide", dispose);
        if (recorder?.state === "recording") recorder.stop();
        release();
        if (url) URL.revokeObjectURL(url);
        panel.remove();
    }
    window.addEventListener("pagehide", dispose);
    function download(blob: Blob) {
        if (url) URL.revokeObjectURL(url);
        url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.download = camera ? "Photo.png" : "Recording.wav";
        link.textContent = camera ? "Download Photo" : "Download Recording";
        link.href = url;
        output.replaceChildren(link);
        return url;
    }
    function listen(buffer: AudioBuffer, from = 0, to = buffer.duration) {
        const audio = document.createElement("audio");
        audio.controls = true;
        audio.src = download(wav(buffer, from, to));
        const input = (name: string, value: number) => {
            const field = document.createElement("input");
            field.type = "number";
            field.min = "0";
            field.max = String(buffer.duration);
            field.step = "any";
            field.value = String(value);
            const label = document.createElement("label");
            label.append(name, field);
            output.append(label);
            return field;
        };
        output.append(audio);
        const a = input("Start (seconds)", from);
        const b = input("End (seconds)", to);
        const trim = document.createElement("button");
        trim.textContent = "Trim";
        trim.onclick = () => {
            try {
                if (!a.validity.valid || !b.validity.valid) throw Error();
                listen(buffer, a.valueAsNumber, b.valueAsNumber);
                status.textContent = "Recording trimmed.";
            } catch {
                status.textContent = "Choose a start before the end of the recording.";
            }
        };
        output.append(trim);
    }
    function record(input: MediaStream) {
        const chunks: Blob[] = [];
        const session = (recorder = new MediaRecorder(input));
        session.ondataavailable = (event) => chunks.push(event.data);
        session.onstop = async () => {
            release();
            if (disposed) return;
            start.disabled = true;
            status.textContent = "Preparing recording…";
            try {
                const data = await new Blob(chunks).arrayBuffer();
                const context = new OfflineAudioContext(1, 1, 44100);
                const buffer = await context.decodeAudioData(data);
                if (!disposed) listen(buffer);
                status.textContent = "";
            } catch {
                status.textContent = "This browser couldn’t decode the recording.";
            } finally {
                start.disabled = false;
            }
        };
        session.start();
        status.textContent = "Recording…";
        timer = window.setTimeout(() => finish.click(), 300000);
    }
    start.onclick = async () => {
        start.disabled = true;
        status.textContent = "";
        try {
            if (!navigator.mediaDevices?.getUserMedia || (!camera && typeof MediaRecorder === "undefined"))
                throw Error();
            const input = await navigator.mediaDevices.getUserMedia({ video: camera, audio: !camera });
            if (disposed) {
                input.getTracks().forEach((track) => track.stop());
                return;
            }
            stream = input;
            if (camera) {
                input.getVideoTracks()[0].onended = release;
                video.srcObject = input;
                await video.play();
            } else record(input);
            state(true);
        } catch (error) {
            release();
            status.textContent =
                error instanceof DOMException && error.name === "NotAllowedError"
                    ? "Access was canceled or denied."
                    : "Couldn’t start the " + source + ". Check your device and browser settings.";
        }
    };
    cancel.onclick = release;
    finish.onclick = async () => {
        if (!camera) {
            if (recorder?.state === "recording") recorder.stop();
            start.disabled = true;
            return;
        }
        try {
            const canvas = document.createElement("canvas");
            canvas.width = video.videoWidth;
            canvas.height = video.videoHeight;
            canvas.getContext("2d")!.drawImage(video, 0, 0);
            release();
            start.disabled = true;
            const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve));
            if (!blob) throw Error();
            if (disposed) return;
            download(blob);
            canvas.style.maxWidth = "100%";
            canvas.style.maxHeight = "45vh";
            output.append(canvas);
        } catch {
            release();
            status.textContent = "Couldn’t capture a photo.";
        } finally {
            start.disabled = false;
        }
    };
    return { dispose };
}
