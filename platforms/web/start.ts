// The HTML templates contain only data and a call to this entry point.
async function start(app: string, encoded: string) {
    const root = document.querySelector("main");
    if (!root) throw new Error("Missing app mount");
    if (app === "tally" || app === "calculator") {
        const desktop = new URLSearchParams(location.search).get("screen") === "desktop";
        root.dataset.screen = desktop ? "desktop" : "web";
    }
    try {
        const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
        await mount(root,bytes);
        if (app === "tally") {
            root.querySelector("[data-id=count]")?.setAttribute("aria-live","polite");
            root.querySelector("[data-id=minus]")?.setAttribute("aria-label","Decrease");
            root.querySelector("[data-id=plus]")?.setAttribute("aria-label","Increase");
        }
        if (app === "calculator" || app === "compact")
            root.querySelector("[data-id=result]")?.setAttribute("aria-live","polite");
    } catch (error) {
        root.textContent = "The app couldn’t start. Check that WebAssembly is enabled in your browser.";
        throw error;
    }
}
