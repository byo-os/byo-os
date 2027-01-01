import { Wasmer } from "@wasmer/sdk";

// The app, the daemons and the orchestrator are threads of one program, which `byo-native` has made. The page is on the other
// end of its stdin and stdout, as the compositor.
interface App {
    id: string;
    name: string;
    /** The file of the program */
    program: string;
    look: "byo" | "native";
    /** All that is in `share` */
    files: string[];
    /** Other names for some of them */
    links: Record<string, string>;
}

async function fetched(file: string) {
    const response = await fetch(new URL(file, document.baseURI));
    if (!response.ok) throw new Error(`${file} isn’t available (${response.status})`);
    return response;
}
const bytes = async (file: string) => new Uint8Array(await (await fetched(file)).arrayBuffer());

/** What programs read themselves. The page draws icons and letters, and programs only name them. */
const isRead = (file: string) => file.startsWith("share/byo-os/") && !/\/assets\/|\.(?:png|svg|webp|ttf|otf)$/.test(file);

async function run(root: HTMLElement) {
    const app = await (await fetched(root.dataset.app ?? "app.json")).json() as App;
    document.title = app.name;
    const files = app.files.filter(isRead);
    const [wasmer, program, ...contents] = await Promise.all([
        Wasmer.create({ cache: false }), bytes(app.program), ...files.map((file) => bytes(encodeURI(file))),
    ]);
    const made = await wasmer.packages.create({
        modules: { app: program },
        commands: { app: { module: "app" } },
        entrypoint: "app",
        files: Object.fromEntries(files.map((file, i) => ["/usr/" + file, contents[i]])),
    });
    await using sandbox = await wasmer.sandboxes.create({
        packages: [made], network: { mode: "disabled" }, env: { HOME: "/home", RUST_LOG: "warn" },
    });
    const process = await sandbox.command("app").spawn({ stdin: "pipe", stdout: "pipe", stderr: "pipe" });
    const { stdin, stdout, stderr } = process;
    if (!stdin || !stdout || !stderr) throw new Error("The app has no pipes");
    window.addEventListener("pagehide", () => void process.terminate(), { once: true });
    // It has ended then.
    window.addEventListener("pageshow", (e) => e.persisted && location.reload());

    const encoder = new TextEncoder();
    let pending = Promise.resolve();
    const { read, tree, input, send } = compositor({
        root, look: app.look, files: app.files, links: app.links, base: new URL("./", document.baseURI),
        inFragment: root.dataset.address !== "path",
        write(text) {
            pending = pending.then(() => stdin.write(encoder.encode(text))).then(() => undefined, console.error);
        },
    });
    // For tests, and for looking at it with the tools of the browser
    Object.assign(window, { byo: { tree, input, send } });
    root.dataset.process = "running";
    void (async () => {
        for await (const line of stderr.lines()) console.warn(line);
    })().catch(console.warn);
    for await (const chunk of stdout) read(chunk);
    const { exitCode } = await process.wait({ check: false });
    root.dataset.process = "exited";
    if (exitCode) throw new Error(`${app.name} has ended with status ${exitCode}`);
}

const root = document.querySelector<HTMLElement>("#byo")!;
// Until the settings say it
root.dataset.scheme = matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
run(root).catch((error: unknown) => {
    root.dataset.process = "failed";
    console.error(error);
    const text = document.createElement("p");
    text.className = "byo-error";
    text.textContent = error instanceof Error ? error.message : "This app can’t be started.";
    root.replaceChildren(text);
});
