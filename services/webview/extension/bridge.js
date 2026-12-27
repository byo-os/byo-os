"use strict";

// Runs next to a page, where the page can't change anything. It passes on what `app.js` or `offer.js` says in the page, and
// only that. Both are in the hands of the page, so this could be from the page as well.

(() => {
  const IS_APP = "@ROLE@" === "app";
  const UP = "byo-to-desktop";
  const DOWN = "byo-from-desktop";
  // How many numbers say where a window can be dragged
  const PLACES = 32;
  // How often a badge and so on can change, in milliseconds
  const PACE = 250;
  // How often it is tried again in a page, and how long after the first time, in milliseconds. The first pages are often
  // there before `relay.js` is, and it takes twice as long each time.
  const TRIES = 10;
  const SOON = 100;

  let port = null;
  let tries = 0;
  // What the page has last said about each of these, for whoever comes after a connection that is gone
  const shown = new Map();

  const hear = (message) =>
    document.dispatchEvent(new CustomEvent(DOWN, { detail: JSON.stringify(message) }));

  function connect() {
    if (port !== null || tries >= TRIES) return port;
    tries += 1;
    const own = browser.runtime.connect();
    port = own;
    own.onMessage.addListener(hear);
    own.onDisconnect.addListener(() => {
      if (port !== own) return;
      port = null;
      hear({ kind: "gone" });
      if (IS_APP) setTimeout(again, SOON * 2 ** tries);
    });
    return own;
  }

  function again() {
    if (port === null && connect() !== null) shown.forEach(tell);
  }

  function tell(message) {
    const own = connect();
    if (own === null) hear({ kind: "gone" });
    else own.postMessage(JSON.stringify(message));
  }

  // Only the last one of a kind counts.
  const next = new Map();
  const waiting = new Set();
  function show(kind) {
    const message = next.get(kind);
    if (message === undefined) return waiting.delete(kind);
    next.delete(kind);
    shown.set(kind, message);
    waiting.add(kind);
    tell(message);
    setTimeout(show, PACE, kind);
  }

  function take(message) {
    next.set(message.kind, message);
    if (!waiting.has(message.kind)) show(message.kind);
  }

  const isNumber = (value) => Number.isSafeInteger(value) && value >= 0;

  document.addEventListener(UP, (event) => {
    if (typeof event.detail !== "string" || event.detail.length > 500) return;
    let said;
    try {
      said = JSON.parse(event.detail);
    } catch {
      return;
    }
    if (IS_APP && said?.kind === "badge") {
      const { count } = said;
      if (count !== undefined && !isNumber(count)) return;
      take(count === undefined ? { kind: "badge" } : { kind: "badge", count });
    } else if (IS_APP && said?.kind === "drag") {
      const { at } = said;
      if (!Array.isArray(at) || at.length > PLACES || !at.every(isNumber)) return;
      take({ kind: "drag", at });
    } else if (!IS_APP && said?.kind === "install") {
      tell({ kind: "install" });
    }
  });

  // BYO/OS may have something for the page of an app.
  if (IS_APP) connect();
})();
