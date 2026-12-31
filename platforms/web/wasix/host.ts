import { live } from "./live.js";
import { meter } from "./meter.js";
import { capture } from "./capture.js";
import { workspace } from "./files.js";
import { Wasmer } from "@wasmer/sdk";

// The same DOM host handles the in-process examples and process output.
declare function mount(root: HTMLElement, wasm: BufferSource, pipes: GuestPipes): Promise<void>;

async function binary(path: string) {
    const response = await fetch(path);
    if (!response.ok) throw new Error(`Could not load ${path} (HTTP ${response.status})`);
    return response.arrayBuffer();
}

async function run(root: HTMLElement, app: string) {
    if (!crossOriginIsolated)
        throw new Error("WASIX needs cross-origin isolation. Use the supplied local server.");
    const [wasmer, bytes, bridge] = await Promise.all([
        Wasmer.create({ cache: false }),
        binary("apps/" + app + ".wasm"),
        binary("pipe.wasm"),
    ]);
    const pkg = await wasmer.packages.load(new Uint8Array(bytes));
    const service = root.dataset.daemon;
    const provider = service
        ? await wasmer.packages.load(new Uint8Array(await binary("services/" + service + ".wasm")))
        : undefined;
    const sandbox = await wasmer.sandboxes.create({
        network: { mode: "disabled" },
        packages: provider ? [pkg, provider] : [pkg],
        env: {
            HOME: "/workspace/home",
            XDG_DATA_DIRS: "/workspace/share",
            BYO_CLIENT: app,
            BYO_MAPS_RENDERER: "cpu",
            LANG: navigator.language.replace("-", "_") + ".UTF-8",
        },
    });
    try {
        await sandbox.fs.mkdir("/workspace/home", { recursive: true });
        const files = await workspace(sandbox.fs, root);
        if (app === "photos") await sandbox.fs.mkdir("/workspace/home/Pictures", { recursive: true });
        const share = "/workspace/share/byo-os";
        if (app === "help" || service === "settings") {
            const folder = app === "help" ? "help" : "themes";
            const ext = app === "help" ? ".md" : ".toml";
            const texts: unknown = JSON.parse(new TextDecoder().decode(await binary(folder + ".json")));
            if (!texts || typeof texts !== "object") throw Error("Invalid resource index");
            await sandbox.fs.mkdir(share + "/" + folder, { recursive: true });
            for (const [name, text] of Object.entries(texts)) {
                if (!/^[a-z0-9_-]+$/.test(name) || typeof text !== "string")
                    throw Error("Invalid resource name");
                await sandbox.fs.writeFile(
                    share + "/" + folder + "/" + name + ext,
                    new TextEncoder().encode(text),
                );
            }
        }
        if (app === "lexicon") {
            const dict = "/workspace/share/dictd";
            await sandbox.fs.mkdir(dict, { recursive: true });
            for (const file of ["computing.dict", "computing.index"])
                await sandbox.fs.writeFile(dict + "/" + file, new Uint8Array(await binary(file)));
        }
        if (app === "licenses") {
            await sandbox.fs.mkdir(share, { recursive: true });
            await sandbox.fs.writeFile(
                share + "/licenses.json",
                new Uint8Array(await binary("licenses.json")),
            );
        }
        const picker = app === "launcher" || app === "commands";
        const available: unknown = picker ? await (await fetch("applications.json")).json() : [];
        if (
            !Array.isArray(available) ||
            !available.every((entry) => entry && /^[a-z][a-z0-9-]*$/.test(String(entry.id)))
        )
            throw Error("Invalid application catalog");
        const applications = new Map<string, Record<string, unknown>>(available.map((entry) => [entry.id, entry]));
        const worker = provider
            ? await sandbox.command(provider).spawn({ stdin: "pipe", stdout: "pipe", stderr: "pipe" })
            : undefined;
        const process = await sandbox.command(pkg).spawn({ stdin: "pipe", stdout: "pipe", stderr: "pipe" });
        const { stdin, stdout, stderr } = process;
        if (!stdin || !stdout || !stderr) throw new Error("Missing WASIX pipes");
        root.dataset.process = "running";
        const stop = () => {
            void process.terminate();
            void worker?.terminate();
        };
        window.addEventListener("pagehide", stop, { once: true });
        // Back/forward cache can restore a document after its guest has stopped.
        window.addEventListener("pageshow", (event) => {
            if (event.persisted) location.reload();
        });
        try {
            let requestedCapture = false;
            function writer(stream: NonNullable<typeof stdin>) {
                let pending = Promise.resolve();
                return (chunk: Uint8Array) => {
                    pending = pending
                        .then(() => stream.write(chunk))
                        .catch((error) => {
                            console.error(error);
                            stop();
                        });
                };
            }
            const write = writer(stdin);
            const daemon =
                worker?.stdout && worker.stdin
                    ? { stdout: worker.stdout, write: writer(worker.stdin) }
                    : undefined;
            const connected = mount(root, bridge, {
                stdout,
                daemon,
                files,
                live: app === "camera" || app === "audio-recorder" ? live : undefined,
                launch(target) {
                    if (applications.has(target) && navigator.userActivation.isActive)
                        location.assign(target + ".html");
                },
                capture() {
                    if (app === "screenshot") {
                        requestedCapture = true;
                        capture(root);
                    }
                },
                characters: app === "character-map",
                write,
                pixels: app === "color-meter" ? meter(root) : undefined,
            });
            if (app === "color-meter")
                await stdin.write(new TextEncoder().encode("\x1b_B+capture-tool web:capture pixels\x1b\\"));
            if (app === "icon-browser") {
                await stdin.write(
                    new TextEncoder().encode("\x1b_B+icons icons:all version=1 theme=Nudge\x1b\\"),
                );
            }
            if (picker) {
                const commands = app === "commands";
                // Quoted strings are the same as in JSON, but for what isn't text.
                const text = (value: unknown) =>
                    JSON.stringify(String(value ?? "").replace(/[\p{Cc}\\]/gu, " "));
                const entries = [...applications]
                    .filter(([, entry]) => entry.listed)
                    .map(([id, entry]) =>
                        commands
                            ? `+command apps:${id} label=${text(`Open ${entry.name}`)} icon=${text(entry.icon && `fd:${entry.icon} fd:application-x-executable`)}`
                            : `+application apps:${id} name=${text(entry.name)} icon=${text(entry.icon && `fd:${entry.icon} fd:application-x-executable`)}` +
                              ` app-id=${text(entry.appId || id)} generic-name=${text(entry.genericName)}` +
                              ` comment=${text(entry.comment)} keywords=${text(entry.keywords)}` +
                              ` categories=${text(entry.categories)} native`,
                    )
                    .join("\n");
                const catalog = commands ? `+commands apps:all { ${entries} }` : entries;
                await stdin.write(
                    new TextEncoder().encode(`\x1b_B${catalog} !activate 0 key seat=web:seat\x1b\\`),
                );
            }
            if (app === "screenshot") {
                await stdin.write(new TextEncoder().encode("\x1b_B+capture-tool web:capture\x1b\\"));
                await stdin.close();
            }
            const diagnostics = async (channel: NonNullable<typeof stderr>) => {
                for await (const line of channel.lines()) console.warn(app, line);
            };
            if (worker?.stderr) void diagnostics(worker.stderr).catch(console.warn);
            const [exit] = await Promise.all([
                process.wait({ check: false }),
                connected,
                diagnostics(stderr),
            ]);
            if (requestedCapture) return;
            root.dataset.process = "exited";
            if (exit.exitCode !== 0) throw new Error(`${app} exited with status ${exit.exitCode}`);
            const reopen = document.createElement("button");
            reopen.textContent = "Reopen Application";
            reopen.onclick = () => location.reload();
            root.replaceChildren(reopen);
        } finally {
            window.removeEventListener("pagehide", stop);
        }
    } finally {
        await sandbox.close();
    }
}

const root = document.querySelector("main")!;
run(root, root.dataset.app!).catch((error: unknown) => {
    root.dataset.process = "failed";
    root.textContent = error instanceof Error ? error.message : "Couldn’t start this application.";
    console.error(error);
});
