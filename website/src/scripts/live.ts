// The apps that run in this page. Each is in a frame of its own, and begins only when someone asks for it, as it is a few megabytes.
interface Item { id: string; props: Record<string, string | true | undefined> }
interface Inside extends Window { byo?: { send(text: string): void; tree?: { items: Map<string, Item> } } }

const PAD = "playground-pad";

class Live extends HTMLElement {
  frame?: HTMLIFrameElement;
  count = 0;

  connectedCallback() {
    const button = this.querySelector<HTMLButtonElement>("[data-start]")!;
    button.addEventListener("click", () => this.start(button.dataset.start!));
    for (const b of this.querySelectorAll<HTMLButtonElement>("[data-app]")) b.addEventListener("click", () => this.choose(b));
    const code = this.querySelector("textarea")!;
    let wait = 0;
    code.addEventListener("input", () => { clearTimeout(wait); wait = window.setTimeout(() => this.draw(), 250); });
    for (const b of this.querySelectorAll<HTMLButtonElement>("[data-code]")) b.addEventListener("click", () => { code.value = b.dataset.code!; this.draw(); });
    const given = new URLSearchParams(location.hash.slice(1)).get("code");
    if (given) code.value = given;
    // After the page was loaded again for the headers
    const again = sessionStorage.getItem("live");
    sessionStorage.removeItem("live");
    if (again && crossOriginIsolated) this.start(again);
  }

  choose(button: HTMLButtonElement) {
    for (const b of this.querySelectorAll("[data-app]")) b.setAttribute("aria-pressed", String(b === button));
    const { app, size, about } = button.dataset;
    this.dataset.shown = app;
    this.querySelector<HTMLElement>("[data-start]")!.dataset.start = app;
    this.querySelector("[data-size]")!.textContent = size!;
    this.querySelector("[data-about]")!.textContent = about!;
    if (this.frame) this.start(app!);
  }

  async start(app: string) {
    if (!crossOriginIsolated) {
      if (!navigator.serviceWorker) return this.say("error", this.dataset.old!);
      sessionStorage.setItem("live", app);
      await navigator.serviceWorker.register(this.dataset.worker!);
      await navigator.serviceWorker.ready;
      return location.reload();
    }
    const button = [...this.querySelectorAll<HTMLButtonElement>("[data-app]")].find((b) => b.dataset.app === app);
    if (button && this.dataset.shown !== app) this.choose(button);
    this.frame?.remove();
    const frame = this.frame = document.createElement("iframe");
    frame.title = button?.textContent ?? app;
    frame.src = `${this.dataset.at}${app}.html`;
    this.querySelector(".screen")!.append(frame);
    this.classList.add("loading");
    this.count = 0;
    let said = "";
    const look = window.setInterval(() => {
      if (this.frame !== frame) return clearInterval(look);
      const inside = frame.contentWindow as Inside, root = frame.contentDocument?.querySelector<HTMLElement>("#byo");
      if (root?.dataset.process === "failed") { this.classList.remove("loading"); return clearInterval(look); }
      const items = inside.byo?.tree && [...inside.byo.tree.items.values()]; // Before, `byo` is the element with that ID
      if (!items?.length) return;
      const pad = items.find((i) => i.id.endsWith(":" + PAD));
      if (this.classList.contains("loading")) {
        this.classList.remove("loading");
        if (app !== "playground") return clearInterval(look);
        if (!pad) { this.classList.add("loading"); return; }
        this.draw();
      }
      if (!pad) return;
      const { error, said: now, count } = pad.props;
      this.say("error", typeof error === "string" ? error : "");
      if (typeof now === "string" && now + count !== said) { said = now + count; this.say("event", now); }
    }, 120);
  }

  draw() {
    const byo = (this.frame?.contentWindow as Inside | undefined)?.byo;
    const pad = byo?.tree && [...byo.tree.items.values()].find((i) => i.id.endsWith(":" + PAD));
    if (!pad) return;
    const text = this.querySelector("textarea")!.value.replace(/[\x00-\x08\x0b-\x1f\x7f]/g, "").replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n");
    byo.send(`!run ${this.count++} ${pad.id} text="${text}"`);
  }

  say(kind: "error" | "event", text: string) {
    const line = this.querySelector(`[data-${kind}]`)!;
    if (line.textContent !== text) line.textContent = text;
  }
}
customElements.define("byo-live", Live);
