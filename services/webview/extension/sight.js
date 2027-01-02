"use strict";

// Runs next to every page, where the page can't see or change anything of it. It measures what BYO/OS draws on top of the
// page by itself: the scroll bars, and the grips of what fingers have selected. What is selected is never told, only where.
//
// All numbers are as one sees them: in pixels of CSS, from the corner of what is visible, also if a pinch has made it larger.

(() => {
  if (window !== window.top) return;

  // How often it is tried again, and how long after the first time, in milliseconds, as in `bridge.js`
  const TRIES = 10;
  const SOON = 100;
  // How close to an edge a finger scrolls, how often, and how far each time
  const ZONE = 24;
  const AGAIN = 30;
  const STEP = 12;
  // How far from a word a finger may be
  const NEAR = 12;
  // More text than this in one field or paragraph would take too long.
  const LONGEST = 50000;
  // How long after a page has changed it is measured again
  const SETTLES = 250;

  const SHAPES = [
    "direction", "font-family", "font-feature-settings", "font-kerning", "font-size", "font-stretch", "font-style",
    "font-variant", "font-variation-settings", "font-weight", "letter-spacing", "line-height", "tab-size", "text-align",
    "text-indent", "text-transform", "unicode-bidi", "word-break", "word-spacing", "writing-mode",
  ];

  let port = null;
  let tries = 0;
  const say = (message) => port?.postMessage(JSON.stringify(message));

  const view = window.visualViewport;
  const round = (value) => Math.round(value * 10) / 10;
  const seenX = (x) => (x - view.offsetLeft) * view.scale;
  const seenY = (y) => (y - view.offsetTop) * view.scale;
  const pageX = (x) => x / view.scale + view.offsetLeft;
  const pageY = (y) => y / view.scale + view.offsetTop;

  // -- How far the page is scrolled -------------------------------------------------

  let scrolled = "";

  function scrolls() {
    const root = document.scrollingElement;
    if (root === null || !document.body) return null;
    // What the page says about itself is that of `html`, or else of `body`.
    const [html, body] = [document.documentElement, document.body].map((e) => getComputedStyle(e));
    const is = html.overflowX === "visible" && html.overflowY === "visible" ? body : html;
    const isFixed = (way) => way === "hidden" || way === "clip";
    const size = (fixed, all, seen) => round((fixed ? seen : Math.max(all, seen)) * view.scale);
    const [width, height] = [view.width, view.height];
    return [
      view.pageLeft * view.scale,
      view.pageTop * view.scale,
      size(isFixed(is.overflowX), root.scrollWidth, width),
      size(isFixed(is.overflowY), root.scrollHeight, height),
      width * view.scale,
      height * view.scale,
    ].map(round);
  }

  function tellScroll() {
    const at = scrolls();
    if (at === null || port === null) return;
    // The first page of all may be there before `bars.css`, and has the bar of the engine then.
    const ours = getComputedStyle(document.documentElement).scrollbarWidth === "none";
    const message = { kind: "scroll", at, ours };
    const text = JSON.stringify(message);
    if (text === scrolled) return;
    scrolled = text;
    say(message);
  }

  // -- Texts ------------------------------------------------------------------------

  const IS_LETTER = /[\p{L}\p{N}]/u;
  const IS_RTL = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/u;
  const isRtl = (letter, element) =>
    IS_LETTER.test(letter) ? IS_RTL.test(letter) : getComputedStyle(element).direction === "rtl";

  /// The unit of a text around a place, or null if there is none. 1 is a word, 2 a sentence, 3 a line or paragraph, 4 all.
  function unit(text, at, size) {
    if (size >= 4) return [0, text.length];
    if (size === 3) {
      const end = text.indexOf("\n", at);
      return [text.lastIndexOf("\n", at - 1) + 1, end < 0 ? text.length : end];
    }
    const granularity = size === 2 ? "sentence" : "word";
    const language = document.documentElement.lang || undefined;
    let segments;
    try {
      segments = new Intl.Segmenter(language, { granularity }).segment(text);
    } catch {
      segments = new Intl.Segmenter(undefined, { granularity }).segment(text);
    }
    const range = (found) => [found.index, found.index + found.segment.trimEnd().length];
    const here = segments.containing(at);
    if (size === 2) return here ? range(here) : null;
    if (here?.isWordLike) return range(here);
    // Right after a word is still at it.
    const before = at > 0 ? segments.containing(at - 1) : undefined;
    return before?.isWordLike ? range(before) : null;
  }

  /// The caret at one side of a letter. `isEnd` is for the end of something that is selected, which is after the letter
  /// before it, and not at the start of the next line.
  function caret(node, at, isEnd, element) {
    const range = document.createRange();
    const text = node.data;
    const from = isEnd && at > 0 ? at - 1 : at;
    if (from < text.length) {
      range.setStart(node, from);
      range.setEnd(node, from + 1);
      const rects = range.getClientRects();
      const rect = isEnd ? rects[rects.length - 1] : rects[0];
      if (rect !== undefined && rect.height > 0) {
        const rtl = isRtl(text.slice(from, from + 1), element);
        const isAfter = from !== at;
        return { x: isAfter !== rtl ? rect.right : rect.left, y: rect.top, height: rect.height, rtl };
      }
    }
    range.setStart(node, at);
    range.collapse(true);
    const rect = range.getClientRects()[0];
    if (rect === undefined) return null;
    const rtl = getComputedStyle(element).direction === "rtl";
    return { x: rect.left, y: rect.top, height: rect.height, rtl };
  }

  /// A field. Nothing says where a letter in one is, so a copy of it is laid out at the same place for a moment, in a tree
  /// that the page can't look into, and that nobody sees. A place in it is a number.
  class Field {
    constructor(element) {
      this.element = element;
      this.isSecret = element.type === "password";
      this.canChange = !element.readOnly && !element.disabled;
    }

    get text() {
      return this.element.value;
    }

    get() {
      const { selectionStart: from, selectionEnd: to, selectionDirection: way } = this.element;
      return way === "backward" ? [to, from] : [from, to];
    }

    set(anchor, head) {
      const way = head < anchor ? "backward" : "forward";
      this.element.setSelectionRange(Math.min(anchor, head), Math.max(anchor, head), way);
    }

    compare(a, b) {
      return a - b;
    }

    unit(at, size) {
      return this.isSecret ? [0, this.text.length] : unit(this.text, at, size);
    }

    isAt() {
      return true;
    }

    isAll() {
      const [anchor, head] = this.get();
      return Math.abs(anchor - head) === this.text.length;
    }

    copied(work) {
      const { element } = this;
      const style = getComputedStyle(element);
      const host = document.createElement("div");
      const box = document.createElement("div");
      const text = document.createTextNode(this.isSecret ? "\u2022".repeat(this.text.length) : this.text);
      const own = (view, values) => {
        for (const [name, value] of Object.entries(values)) view.style.setProperty(name, value, "important");
      };
      const side = (name) => parseFloat(style.getPropertyValue(name)) || 0;
      const around = element.getBoundingClientRect();
      const left = around.left + element.clientLeft + side("padding-left");
      const top = around.top + element.clientTop + side("padding-top");
      const width = element.clientWidth - side("padding-left") - side("padding-right");
      const height = element.clientHeight - side("padding-top") - side("padding-bottom");
      const isArea = element.localName === "textarea";
      own(host, { all: "initial", position: "fixed", left: "0", top: "0", width: "0", height: "0" });
      own(host, { opacity: "0", "pointer-events": "none", contain: "layout style" });
      for (const name of SHAPES) box.style.setProperty(name, style.getPropertyValue(name));
      own(box, { position: "absolute", width: `${width}px`, left: `${left - element.scrollLeft}px` });
      own(box, { top: `${top - element.scrollTop}px` });
      own(box, isArea ? { "white-space": "pre-wrap", "overflow-wrap": "break-word" } : { "white-space": "pre" });
      // So that an empty last line, or an empty field, has a height
      box.append(text, "\u200b");
      host.attachShadow({ mode: "closed" }).append(box);
      document.documentElement.append(host);
      try {
        let moved = 0;
        if (!isArea) {
          // One line is in the middle of its field.
          moved = (height - box.getBoundingClientRect().height) / 2;
          own(box, { top: `${top + moved}px` });
        }
        return work(text, box);
      } finally {
        host.remove();
      }
    }

    hit(x, y) {
      return this.copied((node) => {
        const all = node.data.length;
        const at = (i) => caret(node, i, false, this.element);
        const first = at(0);
        if (first === null) return null;
        // Above all of it is its first line.
        const down = Math.max(y, first.y);
        // The last place whose line begins above the point
        const search = (is) => {
          let [low, high] = [0, all];
          while (low < high) {
            const half = (low + high + 1) >> 1;
            const rect = at(half);
            if (rect !== null && is(rect)) low = half;
            else high = half - 1;
          }
          return low;
        };
        const end = search((rect) => rect.y <= down);
        const line = at(end);
        if (line === null) return null;
        const before = search((rect) => rect.y < line.y - 1);
        const start = before === 0 && first.y >= line.y - 1 ? 0 : before + 1;
        const text = node.data.slice(start, end);
        const places = [start, end];
        for (const { index } of new Intl.Segmenter().segment(text.slice(0, 5000))) places.push(start + index);
        const far = (i) => Math.abs((at(i)?.x ?? Infinity) - x);
        return places.reduce((best, i) => (far(i) < far(best) ? i : best));
      });
    }

    rects(ends) {
      const box = this.element.getBoundingClientRect();
      return this.copied((node) =>
        ends.map(([at, isEnd]) => {
          const rect = caret(node, at, isEnd, this.element);
          if (rect === null) return null;
          const isIn = (at, from, to) => at >= from - 2 && at <= to + 2;
          const isSeen = isIn(rect.x, box.left, box.right) && isIn(rect.y + rect.height / 2, box.top, box.bottom);
          return { ...rect, isSeen };
        }),
      );
    }

    /// Scroll it if a finger is beyond its edges. Returns whether it does.
    pull(x, y) {
      const { element } = this;
      const box = element.getBoundingClientRect();
      const way = (at, from, to) => (at < from ? -STEP : at > to ? STEP : 0);
      const before = [element.scrollLeft, element.scrollTop];
      if (element.localName === "textarea") element.scrollTop += way(y, box.top + 4, box.bottom - 4);
      else element.scrollLeft += way(x, box.left + 4, box.right - 4);
      return element.scrollLeft !== before[0] || element.scrollTop !== before[1];
    }
  }

  /// Everything else. A place is a node and how far into it.
  class Prose {
    constructor(root) {
      // What can be typed into ends where it ends.
      this.root = root;
      this.canChange = root !== null;
      this.isSecret = false;
    }

    get() {
      const own = document.getSelection();
      if (own === null || own.rangeCount === 0) return null;
      const all = [[own.anchorNode, own.anchorOffset], [own.focusNode, own.focusOffset]];
      return all.every(([node]) => node !== null) ? all : null;
    }

    set([anchor, from], [head, to]) {
      document.getSelection().setBaseAndExtent(anchor, from, head, to);
    }

    compare([a, i], [b, j]) {
      if (a === b) return i - j;
      const range = document.createRange();
      range.setStart(a, i);
      return -range.comparePoint(b, j);
    }

    hit(x, y) {
      const at = document.caretPositionFromPoint(x, y);
      if (at === null || at.offsetNode === null) return null;
      if (this.root !== null && !this.root.contains(at.offsetNode)) return null;
      // At the edge of an element, the end of a text is closer than the element itself.
      return at.offsetNode.nodeType === Node.TEXT_NODE ? [at.offsetNode, at.offset] : null;
    }

    unit([node, at], size) {
      if (node.nodeType !== Node.TEXT_NODE) return null;
      let block = node.parentElement;
      const isInside = (e) => getComputedStyle(e).display.startsWith("inline") || getComputedStyle(e).display === "contents";
      while (block?.parentElement && block !== this.root && isInside(block)) block = block.parentElement;
      if (size >= 4) block = this.root ?? document.body;
      if (block === null) return null;
      const texts = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
      const parts = [];
      let [length, here] = [0, null];
      while (texts.nextNode()) {
        const part = texts.currentNode;
        if (part === node) here = length + at;
        parts.push([part, length]);
        length += part.data.length;
        if (length > LONGEST && size < 4) return null;
      }
      if (here === null || parts.length === 0) return null;
      const text = parts.map(([part]) => part.data).join("");
      const isBroken = getComputedStyle(block).whiteSpace.startsWith("pre");
      // Lines of the source aren't those that one sees.
      let range = unit(isBroken ? text : text.replaceAll("\n", " "), here, size);
      if (range === null) return null;
      if (size > 1) {
        // Spaces around a paragraph aren't shown.
        const inside = text.slice(...range);
        range = [range[0] + inside.length - inside.trimStart().length, range[1] - inside.length + inside.trimEnd().length];
        if (range[0] >= range[1]) return null;
      }
      const place = (at, isEnd) => {
        const is = ([, start]) => (isEnd ? start < at : start <= at);
        const [part, start] = parts.findLast(is) ?? parts[0];
        return [part, at - start];
      };
      return [place(range[0], false), place(range[1], true)];
    }

    /// Whether it is where someone points, as the engine finds the closest one, however far away that is
    isAt([from, to], x, y) {
      const range = document.createRange();
      range.setStart(...from);
      range.setEnd(...to);
      const isIn = (r) => x >= r.left - NEAR && x <= r.right + NEAR && y >= r.top - NEAR && y <= r.bottom + NEAR;
      return [...range.getClientRects()].some(isIn);
    }

    isAll() {
      return false;
    }

    rects(ends) {
      return ends.map(([[node, at], isEnd]) => {
        let rect = null;
        if (node.nodeType === Node.TEXT_NODE) {
          rect = caret(node, at, isEnd, node.parentElement ?? document.body);
        } else {
          // An element is selected, such as a picture, or everything.
          const own = document.getSelection();
          const all = own.rangeCount > 0 ? [...own.getRangeAt(0).getClientRects()].filter((r) => r.height > 0) : [];
          const one = isEnd ? all.at(-1) : all[0];
          if (one !== undefined) rect = { x: isEnd ? one.right : one.left, y: one.top, height: one.height, rtl: false };
        }
        return rect === null ? null : { ...rect, isSeen: true };
      });
    }

    pull(_, y) {
      const top = window.scrollY;
      const way = y < ZONE ? -STEP : y > window.innerHeight - ZONE ? STEP : 0;
      if (way !== 0) window.scrollBy({ top: way, behavior: "instant" });
      return window.scrollY !== top;
    }
  }

  /// What someone selects in now
  function current() {
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    const isField = active?.localName === "textarea" || active?.localName === "input";
    if (isField && typeof active.selectionStart === "number") {
      return active.value.length > LONGEST ? null : new Field(active);
    }
    if (!active?.isContentEditable) return new Prose(null);
    while (active.parentElement?.isContentEditable) active = active.parentElement;
    return new Prose(active);
  }

  // -- What fingers do --------------------------------------------------------------

  /// BYO/OS shows grips.
  let isWatching = false;
  /// What a finger moves: `{ in, end }`, or `{ in, from }` if it selects whole words, beginning with these
  let held = null;
  /// Where it is, as it goes on scrolling while it doesn't move
  let finger = null;
  let timer = null;
  let told = "";

  function marks(n) {
    const place = held?.in ?? current();
    const ends = place?.get() ?? null;
    if (ends === null) return { kind: "marks", n };
    const [anchor, head] = ends;
    const order = place.compare(anchor, head);
    const isEmpty = order === 0;
    const rects = place.rects([
      [anchor, !isEmpty && order > 0],
      [head, !isEmpty && order < 0],
    ]);
    const isIn = (x, y) => x >= -2 && y >= -2 && x <= view.width * view.scale + 2 && y <= view.height * view.scale + 2;
    const at = rects.map((rect) => {
      if (rect === null) return null;
      const [x, y, height] = [seenX(rect.x), seenY(rect.y), rect.height * view.scale];
      return [round(x), round(y), round(height), Number(rect.rtl), Number(rect.isSeen && isIn(x, y + height / 2))];
    });
    if (at.includes(null)) return { kind: "marks", n };
    const is = {
      some: !isEmpty,
      back: order > 0,
      edits: place.canChange,
      secret: place.isSecret,
      all: place.isAll(),
      held: held !== null,
    };
    const flags = Object.keys(is).filter((name) => is[name]);
    return { kind: "marks", n, at: at.flat(), flags };
  }

  function tellMarks(n) {
    const message = marks(n);
    const text = JSON.stringify({ ...message, n: 0 });
    if (n === 0 && text === told) return;
    told = text;
    say(message);
  }

  function select(place, x, y) {
    const at = place.hit(x, y);
    if (at === null) return;
    if (held.from !== undefined) {
      const [start, end] = held.from;
      const [first, last] = place.unit(at, 1) ?? [at, at];
      if (place.compare(at, start) < 0) place.set(end, first);
      else place.set(start, place.compare(last, end) > 0 ? last : end);
      return;
    }
    const ends = place.get();
    if (ends === null) return;
    const [anchor, head] = ends;
    if (held.end === "caret") place.set(at, at);
    // There is always something selected, once there was.
    else if (held.end === "anchor" && place.compare(at, head) !== 0) place.set(at, head);
    else if (held.end === "head" && place.compare(at, anchor) !== 0) place.set(anchor, at);
  }

  function rest() {
    held = null;
    finger = null;
    clearInterval(timer);
    timer = null;
  }

  function goOn() {
    if (held === null || finger === null) return rest();
    if (held.in.pull(...finger)) {
      select(held.in, ...finger);
      tellMarks(0);
    }
  }

  const ACTIONS = {
    /// Scroll the page, or to an element in it.
    go({ x, y, to: id }) {
      if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", () => ACTIONS.go({ x, y, to: id }), { once: true });
        return;
      }
      if (typeof id === "string") {
        document.getElementById(id)?.scrollIntoView({ behavior: "instant", block: "start" });
        return;
      }
      const to = { behavior: "instant" };
      if (typeof x === "number") to.left = x / view.scale;
      if (typeof y === "number") to.top = y / view.scale;
      window.scrollTo(to);
    },
    watch({ on, n }) {
      isWatching = on === true;
      if (isWatching) tellMarks(n ?? 0);
      else rest();
    },
    /// Select the word at a point, or so much more, and go on with words from there.
    unit({ x, y, size, n }) {
      rest();
      isWatching = true;
      const place = current();
      const at = place?.hit(pageX(x), pageY(y)) ?? null;
      const word = at === null ? null : place.unit(at, size);
      const from = word !== null && place.isAt(word, pageX(x), pageY(y)) ? word : null;
      if (from !== null) {
        place.set(...from);
        held = { in: place, from };
      } else if (at !== null && place.canChange) {
        // Between words, or where nothing was written yet
        place.set(at, at);
        held = { in: place, end: "caret" };
      }
      tellMarks(n);
    },
    /// Only the caret is left, where that is.
    deselect({ n }) {
      rest();
      const place = current();
      const ends = place?.get() ?? null;
      if (ends !== null) place.set(ends[1], ends[1]);
      tellMarks(n);
    },
    /// A finger takes one end of what is selected, or the caret.
    take({ end, n }) {
      rest();
      const place = current();
      if (place !== null) held = { in: place, end };
      tellMarks(n);
    },
    move({ x, y, n }) {
      if (held !== null) {
        finger = [pageX(x), pageY(y)];
        select(held.in, ...finger);
        timer ??= setInterval(goOn, AGAIN);
      }
      tellMarks(n);
    },
    rest({ n }) {
      rest();
      tellMarks(n);
    },
  };

  function hear(message) {
    const act = Object.hasOwn(ACTIONS, message?.kind) ? ACTIONS[message.kind] : null;
    try {
      act?.(message);
    } catch (error) {
      // BYO/OS waits for an answer.
      if (typeof message.n === "number") say({ kind: "marks", n: message.n });
      console.debug("BYO/OS:", error);
    }
  }

  // -- When something is different --------------------------------------------------

  let isComing = false;
  function soon() {
    if (isComing) return;
    isComing = true;
    requestAnimationFrame(() => {
      isComing = false;
      tellScroll();
      if (isWatching) {
        try {
          tellMarks(0);
        } catch (error) {
          console.debug("BYO/OS:", error);
        }
      }
    });
  }

  let settling = null;
  const later = () => {
    settling ??= setTimeout(() => {
      settling = null;
      soon();
    }, SETTLES);
  };

  function connect() {
    if (tries >= TRIES) return;
    tries += 1;
    const own = browser.runtime.connect({ name: "sight" });
    port = own;
    own.onMessage.addListener(hear);
    own.onDisconnect.addListener(() => {
      if (port !== own) return;
      port = null;
      setTimeout(connect, SOON * 2 ** tries);
    });
    scrolled = told = "";
    soon();
  }

  const often = { passive: true, capture: true };
  for (const name of ["scroll", "resize", "load"]) window.addEventListener(name, soon, often);
  for (const name of ["scroll", "resize"]) view.addEventListener(name, soon, often);
  for (const name of ["selectionchange", "input", "focusin", "focusout"]) document.addEventListener(name, soon, often);
  // It was left, and is there again as it was.
  window.addEventListener("pageshow", () => {
    scrolled = told = "";
    soon();
  });
  document.addEventListener("DOMContentLoaded", () => {
    const sizes = new ResizeObserver(soon);
    for (const element of [document.documentElement, document.body]) if (element) sizes.observe(element);
    // What sticks out of the body doesn't make that larger.
    new MutationObserver(later).observe(document, { childList: true, subtree: true });
    soon();
  });
  connect();
})();
