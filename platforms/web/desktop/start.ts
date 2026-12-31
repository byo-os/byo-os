import { Wasmer } from "@wasmer/sdk";

// The programs are ordinary processes of one sandbox, with pipes between them. The orchestrator starts the others.
const marks: Record<string, number> = {};
const mark = (name: string) => (marks[name] = Math.round(performance.now()));
Object.assign(window, { marks });

async function fetched(url: string) {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`${url} isn’t available (${response.status})`);
    return response;
}
const bytes = async (url: string) => new Uint8Array(await (await fetched(url)).arrayBuffer());

async function run(root: HTMLElement) {
    const { programs, icons: iconsFile } = await (await fetched("programs.json")).json() as { programs: string[]; icons: string };
    const app = root.dataset.app!;
    const [wasmer, config, bridge, ...modules] = await Promise.all([
        Wasmer.create({ cache: false }),
        fetched(`${app}.toml`).then((r) => r.text()),
        WebAssembly.compileStreaming(fetched(iconsFile)),
        ...[...programs, app].map((name) => bytes(`bin/${name}.wasm`)),
    ]);
    mark("fetched");
    // Only which icon a name stands for comes from this one.
    const imports: Record<string, Record<string, () => number>> = {};
    for (const { module, name } of WebAssembly.Module.imports(bridge)) (imports[module] ??= {})[name] = () => 0;
    const icons = (await WebAssembly.instantiate(bridge, imports)).exports as unknown as WebExports;

    const names = [...programs, app];
    const desktop = await wasmer.packages.create({
        modules: Object.fromEntries(names.map((name, i) => [name, modules[i]])),
        commands: Object.fromEntries(names.map((name) => [name, { module: name }])),
        entrypoint: "orchestrator",
        files: { "/etc/byo-os/system.toml": config },
    });
    await using sandbox = await wasmer.sandboxes.create({
        packages: [desktop], network: { mode: "disabled" }, env: { HOME: "/home", PATH: "/bin:/usr/bin", RUST_LOG: "warn" },
    });
    const process = await sandbox.command("orchestrator").spawn({ stdin: "pipe", stdout: "pipe", stderr: "pipe" });
    const { stdin, stdout, stderr } = process;
    if (!stdin || !stdout || !stderr) throw new Error("Missing pipes");
    mark("started");
    window.addEventListener("pagehide", () => void process.terminate(), { once: true });
    window.addEventListener("pageshow", (e) => e.persisted && location.reload());

    const encoder = new TextEncoder();
    let pending = Promise.resolve();
    const { read, tree, input, send } = compositor(root, icons, (text) => {
        pending = pending.then(() => stdin.write(encoder.encode(text))).catch(console.error);
    });
    Object.assign(window, { desktop: { tree, input, send } });
    root.dataset.process = "running";
    void (async () => {
        for await (const line of stderr.lines()) console.warn(line);
    })().catch(console.warn);
    for await (const chunk of stdout) {
        if (!marks.first) mark("first");
        read(chunk);
        if (!marks.shown && tree.items.size > 20) {
            const isThere = [...tree.items.keys()].some((id) => id.startsWith(`app-${app}:`));
            if (isThere) mark("shown");
        }
    }
    const { exitCode } = await process.wait({ check: false });
    root.dataset.process = "exited";
    if (exitCode) throw new Error(`${app} ended with status ${exitCode}`);
}

const root = document.querySelector<HTMLElement>("#desktop")!;
watchScheme(root);
run(root).catch((error: unknown) => {
    root.dataset.process = "failed";
    console.error(error);
    const text = document.createElement("p");
    text.textContent = error instanceof Error ? error.message : "Couldn’t start this app.";
    root.replaceChildren(text);
});
