"use strict";

// Has a page of an installed app fill its window, with the buttons of the window on top of it, as in
// <https://wicg.github.io/window-controls-overlay/>. The engine knows nothing of that, so this adds what pages expect:
// `navigator.windowControlsOverlay`, the variables of style sheets, and where someone can drag the window.
//
// It is a part of the page, as `app.js`. All that BYO/OS hears from it is where the page has nothing to click on.

(() => {
  const DISPLAY = "@DISPLAY@";
  const OVERLAY = "window-controls-overlay";
  const UP = "byo-to-desktop";
  const DOWN = "byo-from-desktop";
  // Where the last one is kept, as the next page would jump otherwise until it hears about it
  const SAVED = "byo-title-bar";
  const NAMES = ["x", "y", "width", "height"];

  // How far those points are from each other where the page is asked what is there, and in which parts of the height
  const STEP = 12;
  const ROWS = [0.3, 0.7];
  // Space next to what one can click on, and how wide a place to drag has to be
  const ASIDE = 4;
  const LEAST = 16;
  const MOST = 16;
  // How long to wait before looking again, in milliseconds. It gets longer while everything stays as it is.
  const SOON = 400;
  const LATE = 3200;

  const TAKES_CLICKS =
    "a[href], area, button, input, select, textarea, label, summary, option, iframe, object, embed, canvas, video, audio, " +
    "[role=button], [role=link], [role=tab], [role=menuitem], [role=option], [role=checkbox], [role=switch], [role=slider], " +
    "[role=combobox], [role=textbox], [tabindex]:not([tabindex='-1']), [contenteditable]:not([contenteditable=false]), " +
    "[draggable=true], [onclick], [onmousedown], [onpointerdown]";

  const VARIABLE = /env\(\s*titlebar-area-(x|y|width|height)(?![\w-])/gi;
  const REGION = /(^|[;{\s/])(?:-webkit-)?app-region\s*:/gi;
  const MODE = /\(\s*display-mode\s*:\s*([a-z-]+)\s*\)/gi;
  const YES = "(min-width: 0px)";
  const NO = "(min-width: 9999999px)";

  const KEY = {};
  const { parse, stringify } = JSON;
  const { defineProperty } = Object;
  const { max, min, round } = Math;
  const detailOf = Object.getOwnPropertyDescriptor(CustomEvent.prototype, "detail").get;
  const storage = (() => {
    try {
      return sessionStorage;
    } catch {
      return null;
    }
  })();

  // How high it is, and how much our buttons take at its left and right. `null` if there is a title bar as usual.
  let bar = null;

  const area = () => {
    if (bar === null) return new DOMRect(0, 0, 0, 0);
    return new DOMRect(bar.left, 0, max(innerWidth - bar.left - bar.right, 0), bar.height);
  };

  // What scripts see

  class WindowControlsOverlayGeometryChangeEvent extends Event {
    #rect;
    #visible;
    constructor(type, init) {
      super(type, init);
      this.#rect = init?.titlebarAreaRect ?? new DOMRect();
      this.#visible = init?.visible === true;
    }
    get titlebarAreaRect() {
      return this.#rect;
    }
    get visible() {
      return this.#visible;
    }
  }

  class WindowControlsOverlay extends EventTarget {
    #handler = null;
    constructor(key) {
      if (key !== KEY) throw new TypeError("Illegal constructor");
      super();
    }
    get visible() {
      return bar !== null;
    }
    getTitlebarAreaRect() {
      return area();
    }
    get ongeometrychange() {
      return this.#handler;
    }
    set ongeometrychange(handler) {
      if (this.#handler !== null) this.removeEventListener("geometrychange", this.#handler);
      this.#handler = typeof handler === "function" ? handler : null;
      if (this.#handler !== null) this.addEventListener("geometrychange", this.#handler);
    }
  }

  const overlay = new WindowControlsOverlay(KEY);
  for (const kind of [WindowControlsOverlay, WindowControlsOverlayGeometryChangeEvent]) {
    defineProperty(window, kind.name, { value: kind, writable: true, configurable: true });
  }
  defineProperty(Navigator.prototype, "windowControlsOverlay", {
    get: () => overlay,
    enumerable: true,
    configurable: true,
  });

  // `app.js` knows all other modes.
  const ordinary = window.matchMedia;
  defineProperty(window, "matchMedia", {
    value: function matchMedia(query) {
      if (bar === null || arguments.length === 0) return ordinary.apply(window, arguments);
      const text = `${query}`;
      const list = ordinary.call(window, modeOf(text));
      defineProperty(list, "media", { value: text, configurable: true });
      return list;
    },
    writable: true,
    enumerable: true,
    configurable: true,
  });

  function modeOf(text) {
    const now = bar === null ? DISPLAY : OVERLAY;
    return text.replace(MODE, (_, mode) => (mode.toLowerCase() === now ? YES : NO));
  }

  // What style sheets see. The engine keeps `env(titlebar-area-x, 0px)` as it is written, though it doesn't know it. So this
  // makes it `var(--titlebar-area-x, 0px)`, right in the rule, and nothing else about the sheet changes. Of a sheet from
  // another website, no script can see the rules.

  const variables = new CSSStyleSheet();
  let regions = [];
  // Whose text each of these is from
  const owners = new WeakMap();
  const looked = new WeakSet();
  const counts = new WeakMap();
  const texts = new WeakMap();
  // Conditions with a `display-mode`, which the engine has only one answer for
  const modes = [];

  function wear() {
    // The page may have put other ones in their place.
    const worn = [...document.adoptedStyleSheets];
    const own = [variables, ...regions];
    const others = worn.filter((sheet) => !own.includes(sheet) && !owners.has(sheet));
    if (others.length + own.length === worn.length && own.every((sheet) => worn.includes(sheet))) return;
    document.adoptedStyleSheets = [...others, ...own];
  }

  function showVariables() {
    const rect = area();
    const lines = NAMES.map((name) => `--titlebar-area-${name}: ${rect[name]}px;`);
    variables.replaceSync(bar === null ? "" : `:root { ${lines.join(" ")} }`);
    for (const { media, text } of modes) media.mediaText = modeOf(text);
  }

  function adaptRule(rule) {
    if (!looked.has(rule)) {
      looked.add(rule);
      const { style } = rule;
      if (style) {
        const text = style.cssText;
        const other = text.replace(VARIABLE, "var(--titlebar-area-$1");
        if (other !== text) style.cssText = other.replace(/--titlebar-area-\w+/g, (name) => name.toLowerCase());
      }
      const text = rule.media?.mediaText ?? "";
      if (text.search(MODE) >= 0) {
        modes.push({ media: rule.media, text });
        rule.media.mediaText = modeOf(text);
      }
    }
    if (rule.styleSheet) adaptSheet(rule.styleSheet);
    else if (rule.cssRules) for (const inner of rule.cssRules) adaptRule(inner);
  }

  function adaptSheet(sheet) {
    let rules;
    try {
      rules = sheet.cssRules;
    } catch {
      return;
    }
    // Some websites add thousands of rules, one at a time.
    if (counts.get(sheet) === rules.length) return;
    counts.set(sheet, rules.length);
    for (const rule of rules) adaptRule(rule);
  }

  // `app-region` isn't there any more once a sheet was read, so it is taken from the text, as `--app-region`.

  function keepRegions(parent) {
    for (let i = parent.cssRules.length - 1; i >= 0; i -= 1) {
      const rule = parent.cssRules[i];
      if (rule.cssRules) keepRegions(rule);
      const value = rule.style?.getPropertyValue("--app-region").trim() ?? "";
      if (rule.style) rule.style.cssText = /^(no-)?drag$/.test(value) ? `--app-region: ${value}` : "";
      if (!rule.style?.length && !rule.cssRules?.length) parent.deleteRule(i);
    }
  }

  function readRegions(owner, media, text) {
    if (texts.get(owner) === text) return;
    texts.set(owner, text);
    regions = regions.filter((sheet) => owners.get(sheet) !== owner);
    const other = text.replace(REGION, "$1--app-region:");
    if (other === text) return;
    const sheet = new CSSStyleSheet({ media });
    owners.set(sheet, owner);
    sheet.replaceSync(other);
    keepRegions(sheet);
    regions.push(sheet);
  }

  const asked = new Set();
  function adapt() {
    for (const sheet of document.adoptedStyleSheets) adaptSheet(sheet);
    for (const sheet of document.styleSheets) {
      adaptSheet(sheet);
      const { ownerNode: owner, href } = sheet;
      if (owner instanceof HTMLStyleElement) {
        readRegions(owner, sheet.media.mediaText, owner.textContent);
      } else if (href?.startsWith(`${location.origin}/`) && !asked.has(href)) {
        asked.add(href);
        fetch(href)
          .then((answer) => answer.text())
          .then((text) => {
            readRegions(owner, sheet.media.mediaText, text);
            later(SOON);
          })
          // Then the page can only be dragged where nothing is.
          .catch(() => {});
      }
    }
    wear();
  }

  // Where the window can be dragged: where the page says so, or else where it has nothing that takes clicks

  // Returns `drag` or `no-drag` if the page says so, `free`, or `taken`.
  function look(x, y, known) {
    let element = document.elementFromPoint(x, y);
    if (element === null) return "free";
    const first = element;
    if (known.has(first)) return known.get(first);
    let isTaken = element.closest(TAKES_CLICKS) !== null;
    while (element.shadowRoot) {
      const inner = element.shadowRoot.elementFromPoint(x, y);
      if (inner === null || inner === element) break;
      element = inner;
      isTaken ||= element.closest(TAKES_CLICKS) !== null;
    }
    const style = getComputedStyle(element);
    const region = style.getPropertyValue("--app-region").trim();
    isTaken ||= !["auto", "default"].includes(style.cursor);
    const found = isTaken ? "taken" : region === "drag" || region === "no-drag" ? region : "free";
    // What is in a shadow is another thing at another place.
    if (!first.shadowRoot) known.set(first, found);
    return found;
  }

  function places() {
    const { x, width, height } = area();
    const known = new Map();
    const columns = [];
    for (let at = x; at + STEP <= x + width; at += STEP) {
      columns.push(ROWS.map((row) => look(at + STEP / 2, height * row, known)));
    }
    const says = columns.some((all) => all.includes("drag"));
    const isFree = (all) => all.every((found) => found === "drag" || (!says && found === "free"));
    const found = [];
    let from = null;
    for (let i = 0; i <= columns.length; i += 1) {
      const is = i < columns.length && isFree(columns[i]);
      if (is && from === null) from = i;
      if (is || from === null) continue;
      const start = x + from * STEP + (from === 0 ? 0 : ASIDE);
      const end = x + i * STEP - (i === columns.length ? 0 : ASIDE);
      if (end - start >= LEAST) found.push([round(start), round(end - start)]);
      from = null;
    }
    // The widest ones, if there are too many
    found.sort((a, b) => b[1] - a[1]);
    return found.slice(0, MOST).flat();
  }

  let said = null;
  let timer = null;
  let due = 0;
  let wait = SOON;

  function report() {
    timer = null;
    if (bar === null || document.hidden) return;
    adapt();
    const text = stringify({ kind: "drag", at: places() });
    wait = text === said ? min(wait * 2, LATE) : SOON;
    if (text === said) return;
    said = text;
    document.dispatchEvent(new CustomEvent(UP, { detail: text }));
  }

  function later(time) {
    if (bar === null) return;
    const at = performance.now() + time;
    if (timer !== null && due <= at) return;
    clearTimeout(timer);
    due = at;
    timer = setTimeout(report, time);
  }

  // What changes it

  const observer = new MutationObserver(() => later(wait));
  function watch() {
    observer.disconnect();
    if (bar === null) return;
    const attributes = ["class", "style", "hidden", "href", "media"];
    observer.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: attributes });
  }

  function change() {
    showVariables();
    const init = { titlebarAreaRect: area(), visible: bar !== null };
    overlay.dispatchEvent(new WindowControlsOverlayGeometryChangeEvent("geometrychange", init));
  }

  function set(next) {
    const isSame = stringify(next) === stringify(bar);
    bar = next;
    // Whoever tells us that has forgotten what we said.
    said = null;
    if (!isSame) {
      if (bar !== null) adapt();
      change();
      watch();
      try {
        if (bar === null) storage?.removeItem(SAVED);
        else storage?.setItem(SAVED, stringify(bar));
      } catch {
        // It is full, or not allowed.
      }
    }
    later(0);
  }

  function read(from) {
    const side = (name) => (Number.isFinite(from?.[name]) ? min(max(from[name], 0), 1000) : 0);
    const [height, left, right] = ["height", "left", "right"].map(side);
    return height > 0 ? { height, left, right } : null;
  }

  document.addEventListener(DOWN, (event) => {
    let message;
    try {
      message = parse(detailOf.call(event));
    } catch {
      return;
    }
    if (message?.kind === "title-bar") set(read(message));
  });
  addEventListener("resize", () => {
    if (bar === null) return;
    change();
    later(SOON);
  });
  for (const kind of ["load", "DOMContentLoaded"]) {
    document.addEventListener(kind, () => later(100), true);
  }
  // Someone is about to press there.
  document.addEventListener("pointerover", (event) => {
    if (bar !== null && event.clientY < bar.height) later(60);
  }, true);
  for (const kind of ["scroll", "visibilitychange", "transitionend"]) {
    document.addEventListener(kind, () => later(wait), true);
  }

  try {
    const saved = read(parse(storage?.getItem(SAVED) ?? "null"));
    if (saved !== null) set(saved);
  } catch {
    // Then it hears about it soon.
  }
})();
