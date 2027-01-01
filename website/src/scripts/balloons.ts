// Letters that float. Each is a mass on a soft spring to its place, and the page drags it along when someone scrolls. The pictures
// are from balloons/render.sh: 25 views of each letter, from the left to the right. Without this script, there are plain pictures.
import knots from "../data/knots.json";

type Point = { x: number; y: number; px: number; py: number };
type Letter = keyof typeof knots;

const views = 25, middle = 12;
const pictures = new Map<string, HTMLImageElement>();

function picture(base: string, letter: string, view: number) {
  const key = `${letter}-${String(view).padStart(2, "0")}`;
  let image = pictures.get(key);
  if (!image) {
    image = new Image();
    image.decoding = "async";
    image.src = `${base}${key}.webp`;
    pictures.set(key, image);
  }
  return image;
}
const ready = (i: HTMLImageElement) => i.complete && i.naturalWidth > 0;

class Balloon {
  x = 0; y = 0; vx = 0; vy = 0;          // away from its place, in px
  roll = 0; vroll = 0; yaw = 0; vyaw = 0; // in radians, and from -1 to 1
  home = { x: 0, y: 0 }; size = 0; scale = 1;
  string: Point[] = [];
  held = false;
  constructor(public letter: Letter, public image: HTMLElement, public phase: number, public heavy: number) {}
}

class Balloons extends HTMLElement {
  canvas = document.createElement("canvas");
  all: Balloon[] = [];
  base = this.getAttribute("base")!;
  over = Number(this.getAttribute("over") ?? 160); // how far they may go out of their box
  width = 0; height = 0; dots = 1; last = 0; time = 0; scroll = 0; shown = false; paused = false; frame = 0;
  pointer = { x: -1e4, y: -1e4, vx: 0, vy: 0, at: 0 };
  held: Balloon | null = null;
  color = "";

  connectedCallback() {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    this.all = [...this.querySelectorAll<HTMLElement>("img")].map((image, i) =>
      new Balloon(image.dataset.letter as Letter, image, i * 2.1 + 0.4, [1.12, 0.86, 1][i % 3]));
    const first = this.all.map((b) => picture(this.base, b.letter, middle));
    Promise.all(first.map((i) => i.decode())).then(() => this.begin(), () => {});
  }

  begin() {
    this.canvas.setAttribute("aria-hidden", "true");
    this.append(this.canvas);
    this.measure();
    for (const b of this.all) this.hang(b);
    this.classList.add("floats");
    new ResizeObserver(() => this.measure()).observe(this);
    new MutationObserver(() => this.ink()).observe(document.documentElement, { attributeFilter: ["data-look"] });
    this.ink();
    // The other views are only needed once they turn.
    const rest = () => { for (let d = 1; d <= middle; d++) for (const b of this.all) { picture(this.base, b.letter, middle - d); picture(this.base, b.letter, middle + d); } };
    "requestIdleCallback" in window ? requestIdleCallback(rest, { timeout: 2500 }) : setTimeout(rest, 800);

    this.scroll = scrollY;
    new IntersectionObserver(([e]) => {
      this.shown = e.isIntersecting;
      if (this.shown) { this.scroll = scrollY; this.run(); }
    }, { rootMargin: "120px" }).observe(this);
    document.addEventListener("visibilitychange", () => this.run());
    document.addEventListener("byo-pause", (e) => { this.paused = (e as CustomEvent).detail; this.run(); });

    addEventListener("pointermove", (e) => {
      const r = this.getBoundingClientRect(), p = this.pointer, now = e.timeStamp;
      const x = e.clientX - r.left, y = e.clientY - r.top, dt = Math.max(now - p.at, 8) / 1000;
      const far = now - p.at > 120;
      p.vx = far ? 0 : (x - p.x) / dt; p.vy = far ? 0 : (y - p.y) / dt;
      p.x = x; p.y = y; p.at = now;
      if (!this.held && e.pointerType === "mouse") this.style.cursor = this.hit(x, y) ? "grab" : "";
    }, { passive: true });
    this.addEventListener("pointerdown", (e) => {
      if (e.button || e.pointerType === "touch") return; // fingers scroll
      const r = this.getBoundingClientRect(), b = this.hit(e.clientX - r.left, e.clientY - r.top);
      if (!b) return;
      this.held = b; this.style.cursor = "grabbing";
      this.setPointerCapture(e.pointerId);
      e.preventDefault();
    });
    const release = () => { this.held = null; this.style.cursor = ""; };
    this.addEventListener("pointerup", release);
    this.addEventListener("pointercancel", release);
  }

  ink() { this.color = getComputedStyle(this).getPropertyValue("--string").trim() || "90 96 108"; }

  measure() {
    const r = this.getBoundingClientRect();
    this.width = r.width; this.height = r.height;
    this.dots = Math.min(devicePixelRatio || 1, 2);
    const o = this.over;
    this.canvas.width = Math.round((r.width) * this.dots);
    this.canvas.height = Math.round((r.height + 2 * o) * this.dots);
    this.canvas.style.cssText = `top:${-o}px;height:${r.height + 2 * o}px`;
    for (const b of this.all) {
      b.size = b.image.offsetWidth;
      b.home = { x: b.image.offsetLeft + b.size / 2, y: b.image.offsetTop + b.size / 2 };
    }
  }

  hit(x: number, y: number) {
    return this.all.find((b) => Math.hypot(x - b.home.x - b.x, y - b.home.y - b.y) < b.size * 0.34) ?? null;
  }

  /** Where the string is tied: it turns with the letter. */
  knot(b: Balloon) {
    const at = Math.max(0, Math.min(views - 1, middle + b.yaw * middle)), a = Math.floor(at), t = at - a;
    const k = knots[b.letter] as number[][], p = k[a], q = k[Math.min(a + 1, views - 1)];
    const x = (p[0] + (q[0] - p[0]) * t - 0.5) * b.size, y = (p[1] + (q[1] - p[1]) * t - 0.5) * b.size;
    const c = Math.cos(b.roll), s = Math.sin(b.roll);
    return { x: b.home.x + b.x + x * c - y * s, y: b.home.y + b.y + x * s + y * c };
  }

  hang(b: Balloon) {
    const k = this.knot(b);
    b.string = Array.from({ length: 16 }, (_, i) => { const y = k.y + i * b.size * 0.031; return { x: k.x, y, px: k.x, py: y }; });
  }

  run() {
    cancelAnimationFrame(this.frame);
    if (!this.shown || this.paused || document.hidden) return;
    this.last = performance.now();
    this.scroll = scrollY;
    const next = (now: number) => {
      this.frame = requestAnimationFrame(next);
      const dt = Math.min((now - this.last) / 1000, 1 / 20);
      this.last = now;
      const moved = scrollY - this.scroll;
      this.scroll = scrollY;
      // In small steps, so that it is the same with any display.
      const steps = Math.max(1, Math.ceil(dt * 120));
      for (let i = 0; i < steps; i++) this.step(dt / steps, moved / steps);
      this.draw();
    };
    this.frame = requestAnimationFrame(next);
  }

  step(dt: number, moved: number) {
    this.time += dt;
    const t = this.time, p = this.pointer, limit = this.size();
    for (const b of this.all) {
      // The page goes by, and they stay behind a bit, the lighter ones more.
      const drag = Math.max(-26, Math.min(26, moved));
      b.y += drag * 0.3 / b.heavy;
      b.vy += drag * 3.2 / b.heavy;
      b.vroll += drag * 0.0055 * Math.sin(b.phase * 3) / b.heavy;
      b.vyaw += drag * 0.012 * Math.cos(b.phase * 2);

      if (b === this.held) {
        b.vx += ((p.x - b.home.x - b.x) * 90 - b.vx * 14) * dt;
        b.vy += ((p.y - b.home.y - b.y) * 90 - b.vy * 14) * dt;
      } else {
        // Air is never still.
        const ax = Math.sin(t * 0.53 + b.phase) * 9 + Math.sin(t * 0.91 + b.phase * 1.7) * 5;
        const ay = Math.sin(t * 0.71 + b.phase * 1.3) * 13;
        b.vx += (-b.x * 5.2 / b.heavy - b.vx * 1.25 + ax) * dt;
        b.vy += (-b.y * 6.4 / b.heavy - b.vy * 1.15 + ay) * dt;
        // A pointer that comes by pushes them, and the air that it moves does, too.
        const dx = b.home.x + b.x - p.x, dy = b.home.y + b.y - p.y, d = Math.hypot(dx, dy) || 1, near = b.size * 0.42;
        if (!this.held && d < near && performance.now() - p.at < 120) {
          const push = (1 - d / near) * 5;
          const speed = Math.min(Math.hypot(p.vx, p.vy), 1400);
          b.vx += (dx / d * speed * 0.5 + Math.max(-900, Math.min(900, p.vx)) * 0.5) * push * dt;
          b.vy += (dy / d * speed * 0.5 + Math.max(-900, Math.min(900, p.vy)) * 0.5) * push * dt;
          b.vyaw += Math.max(-900, Math.min(900, p.vx)) * 0.006 * push * dt;
        }
      }
      b.vroll += (-b.roll * 7 - b.vroll * 1.3 + b.vx * 0.0045 + Math.sin(t * 0.47 + b.phase * 2.3) * 0.16) * dt;
      b.vyaw += (-b.yaw * 3 - b.vyaw * 0.9 + b.vx * 0.006 + Math.sin(t * 0.39 + b.phase) * 1.15) * dt;
      b.x += b.vx * dt; b.y += b.vy * dt;
      b.roll += b.vroll * dt; b.yaw += b.vyaw * dt;
      if (Math.abs(b.yaw) > 0.98) { b.yaw = Math.sign(b.yaw) * 0.98; b.vyaw *= -0.25; }
      if (Math.abs(b.y) > limit) { b.y = Math.sign(b.y) * limit; b.vy *= -0.35; }
    }
    // Foil is firm: they bounce off each other.
    for (let i = 0; i < this.all.length; i++) for (let j = i + 1; j < this.all.length; j++) {
      const a = this.all[i], b = this.all[j];
      const dx = b.home.x + b.x - a.home.x - a.x, dy = b.home.y + b.y - a.home.y - a.y, d = Math.hypot(dx, dy) || 1;
      const deep = (a.size + b.size) * 0.315 - d;
      if (deep <= 0) continue;
      const nx = dx / d, ny = dy / d, f = deep * 95 * dt, v = ((b.vx - a.vx) * nx + (b.vy - a.vy) * ny) * 1.4 * dt;
      a.vx -= nx * (f - v); a.vy -= ny * (f - v); b.vx += nx * (f - v); b.vy += ny * (f - v);
      const spin = ((b.vx - a.vx) * -ny + (b.vy - a.vy) * nx) * 0.0016;
      a.vroll += spin * dt * 60 * 0.1; b.vroll += spin * dt * 60 * 0.1;
    }
    for (const b of this.all) {
      const k = this.knot(b), s = b.string, piece = b.size * 0.031;
      for (let i = 1; i < s.length; i++) {
        const q = s[i], slow = 1 - 2.2 * dt, vx = (q.x - q.px) * slow, vy = (q.y - q.py) * slow;
        q.px = q.x; q.py = q.y;
        q.x += vx + Math.sin(t * 1.3 + b.phase + i * 0.35) * 26 * dt * dt * i / 4;
        q.y += vy + 620 * dt * dt + moved * 0.12 * (i / s.length);
      }
      s[0].x = k.x; s[0].y = k.y;
      for (let n = 0; n < 7; n++) for (let i = 1; i < s.length; i++) {
        const u = s[i - 1], w = s[i], dx = w.x - u.x, dy = w.y - u.y, d = Math.hypot(dx, dy) || 1, off = (d - piece) / d;
        if (i === 1) { w.x -= dx * off; w.y -= dy * off; }
        else { u.x += dx * off / 2; u.y += dy * off / 2; w.x -= dx * off / 2; w.y -= dy * off / 2; }
      }
    }
  }
  size() { return this.over + this.height * 0.2; }

  draw() {
    const c = this.canvas.getContext("2d")!;
    c.setTransform(this.dots, 0, 0, this.dots, 0, this.over * this.dots);
    c.clearRect(0, -this.over, this.width, this.height + 2 * this.over);
    c.imageSmoothingQuality = "high";
    for (const b of this.all) {
      // The thread is fine, and one sees through it. A bit of light runs along it.
      const s = b.string;
      c.beginPath(); c.moveTo(s[0].x, s[0].y);
      for (let i = 1; i < s.length - 1; i++) c.quadraticCurveTo(s[i].x, s[i].y, (s[i].x + s[i + 1].x) / 2, (s[i].y + s[i + 1].y) / 2);
      c.lineTo(s[s.length - 1].x, s[s.length - 1].y);
      c.lineWidth = Math.max(0.7, b.size * 0.0024); c.lineCap = "round"; c.strokeStyle = `rgb(${this.color} / .42)`;
      c.stroke();

      const at = Math.max(0, Math.min(views - 1, middle + b.yaw * middle));
      let a = Math.floor(at), t = at - a;
      const near = (v: number) => { for (let d = 0; d < views; d++) for (const w of [v - d, v + d]) if (w >= 0 && w < views && ready(picture(this.base, b.letter, w))) return w; return middle; };
      const one = picture(this.base, b.letter, a), two = picture(this.base, b.letter, Math.min(a + 1, views - 1));
      c.save();
      c.translate(b.home.x + b.x, b.home.y + b.y); c.rotate(b.roll);
      const h = b.size / 2;
      if (ready(one) && ready(two)) {
        c.drawImage(one, -h, -h, b.size, b.size);
        if (t > 0.02) { c.globalAlpha = t; c.drawImage(two, -h, -h, b.size, b.size); }
      } else c.drawImage(picture(this.base, b.letter, near(Math.round(at))), -h, -h, b.size, b.size);
      c.restore();
    }
  }
}
customElements.define("byo-balloons", Balloons);
