// Pictures of the same size on top of each other, and an edge that wipes from one to the other.
//
//   buttons   each picture has a button, and the edge runs across once
//   scroll    the edge goes with the page, from one picture to the next
//   two       there are only two, and people drag the edge
//
// One can always take the edge and move it. With `exact`, each pixel of a picture is a whole number of pixels of the display, so
// nothing is blurred, and what doesn't fit is cut off.
class Wipe extends HTMLElement {
  stage = this.querySelector<HTMLElement>(".stage")!;
  shots = [...this.querySelectorAll<HTMLElement>(".shot")];
  edge = this.querySelector<HTMLInputElement>(".edge")!;
  buttons = [...this.querySelectorAll<HTMLButtonElement>("[data-show]")];
  how = this.dataset.how ?? "buttons";
  under = 0; over = 0; part = 1; frame = 0;
  still = matchMedia("(prefers-reduced-motion: reduce)");

  connectedCallback() {
    if (this.hasAttribute("exact")) { this.fit(); new ResizeObserver(() => this.fit()).observe(this.stage.parentElement!); }
    this.buttons.forEach((b, i) => b.addEventListener("click", () => this.how === "scroll" ? this.go(i) : this.show(i)));
    this.edge.addEventListener("input", () => {
      cancelAnimationFrame(this.frame);
      if (this.how === "two" && this.under === this.over) { this.under = 0; this.over = 1; }
      this.draw(Number(this.edge.value) / 1000);
    });
    if (this.how === "two") { this.under = 0; this.over = 1; this.draw(0.5); this.hint(); }
    else if (this.how === "scroll") {
      const follow = () => { this.frame = 0; this.follow(); };
      addEventListener("scroll", () => { this.frame ||= requestAnimationFrame(follow); }, { passive: true });
      addEventListener("resize", follow);
      this.follow();
    } else this.draw(1);
    // The others can come a bit later, but before someone wants them.
    new IntersectionObserver((all, me) => {
      if (!all.some((e) => e.isIntersecting)) return;
      me.disconnect();
      this.querySelectorAll<HTMLImageElement>("img[loading=lazy]").forEach((i) => { i.loading = "eager"; });
    }, { rootMargin: "900px" }).observe(this);
  }

  fit() {
    const dots = devicePixelRatio || 1, place = this.stage.parentElement!.clientWidth;
    const width = Number(this.dataset.width), height = Number(this.dataset.height);
    const size = Math.max(Math.floor(place * dots / width + 1e-3), Math.round(dots * 0.6), 1) / dots;
    const shown = Math.floor(Math.min(place, width * size) * dots) / dots;
    this.stage.style.width = `${shown}px`;
    this.stage.style.height = `${height * size}px`;
    this.style.setProperty("--w", `${width * size}px`);
    this.style.setProperty("--h", `${height * size}px`);
    // It starts at a whole pixel, too.
    this.stage.style.marginLeft = "0";
    const left = this.stage.parentElement!.getBoundingClientRect().left, free = (place - shown) / 2;
    this.stage.style.marginLeft = `${Math.round((left + free) * dots) / dots - left}px`;
    this.draw(this.part);
  }

  /** The edge of `over` is at `part` of the width, and `under` is at its right. */
  draw(part: number) {
    this.part = part;
    const dots = devicePixelRatio || 1, width = this.stage.clientWidth, x = Math.round(part * width * dots) / dots;
    this.shots.forEach((s, i) => {
      const on = i === this.under || i === this.over;
      s.style.visibility = on ? "visible" : "hidden";
      s.style.zIndex = i === this.over ? "2" : "1";
      s.style.clipPath = i === this.over && this.under !== this.over ? `inset(0 ${width - x}px 0 0)` : "none";
    });
    this.stage.style.setProperty("--x", `${x}px`);
    this.stage.classList.toggle("parted", part > 0 && part < 1 && this.under !== this.over);
    if (document.activeElement !== this.edge || this.how !== "two") this.edge.value = String(Math.round(part * 1000));
    const main = part >= 0.5 ? this.over : this.under;
    if (this.how !== "two") this.mark(main);
  }

  mark(i: number) {
    this.buttons.forEach((b, n) => b.setAttribute("aria-pressed", String(n === i)));
    this.querySelectorAll<HTMLElement>("[data-about]").forEach((a, n) => { a.hidden = n !== i; });
    this.dispatchEvent(new CustomEvent("shown", { detail: i }));
  }

  async show(i: number) {
    const now = this.part >= 0.5 ? this.over : this.under;
    if (i === now && (this.part === 0 || this.part === 1)) return;
    cancelAnimationFrame(this.frame);
    await Promise.all([...this.shots[i].querySelectorAll("img")].filter((m) => m.offsetParent).map((m) => { m.loading = "eager"; return m.decode().catch(() => {}); }));
    this.under = now; this.over = i;
    if (this.still.matches) return this.draw(1);
    this.run(0, 1, 850);
  }

  run(from: number, to: number, time: number, then?: () => void) {
    const begin = performance.now();
    const next = (t: number) => {
      const p = Math.min(1, Math.max(0, (t - begin) / time)), e = p < 0.5 ? 4 * p ** 3 : 1 - (-2 * p + 2) ** 3 / 2;
      this.draw(from + (to - from) * e);
      if (p < 1) this.frame = requestAnimationFrame(next); else then?.();
    };
    this.frame = requestAnimationFrame(next);
  }

  /** The edge moves a little once, so that one sees that it can be moved. */
  hint() {
    if (this.still.matches) return;
    new IntersectionObserver((all, me) => {
      if (!all.some((e) => e.isIntersecting)) return;
      me.disconnect();
      this.run(0.86, 0.5, 1300);
    }, { threshold: 0.55 }).observe(this.stage);
  }

  // With `scroll`, this element is high, and what is in it stays while it goes by. Each picture is there for a while, and then wiped.
  follow() {
    const r = this.getBoundingClientRect(), inner = this.querySelector<HTMLElement>(".stays")!;
    const way = r.height - inner.offsetHeight, steps = this.shots.length - 1;
    const top = parseFloat(getComputedStyle(inner).top) || 0;
    const at = Math.max(0, Math.min(1, (top - r.top) / Math.max(way, 1))) * (steps + 0.45) - 0.1;
    const i = Math.max(0, Math.min(steps - 1, Math.floor(at)));
    let p = Math.max(0, Math.min(1, (at - i - 0.32) / 0.68));
    if (this.still.matches) p = Math.round(p);
    this.under = i; this.over = i + 1;
    this.draw(p * p * (3 - 2 * p));
  }

  go(i: number) {
    const inner = this.querySelector<HTMLElement>(".stays")!, way = this.offsetHeight - inner.offsetHeight, steps = this.shots.length - 1;
    const top = parseFloat(getComputedStyle(inner).top) || 0;
    const at = i === 0 ? 0 : (i + 0.15 + 0.1) / (steps + 0.45);
    scrollTo({ top: this.getBoundingClientRect().top + scrollY - top + way * Math.min(at, 1), behavior: this.still.matches ? "auto" : "smooth" });
  }
}
customElements.define("byo-wipe", Wipe);
