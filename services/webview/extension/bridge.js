"use strict";

// Runs next to a page, where the page can't change anything. It passes on what `app.js` or `offer.js` says in the page, and
// only that. Both are in the hands of the page, so this could be from the page as well.

(() => {
  const IS_APP = "@ROLE@" === "app";
  const UP = "byo-to-desktop";
  const DOWN = "byo-from-desktop";
  // How often a badge can change, in milliseconds
  const PACE = 250;
  // How often it is tried again in a page, and how long after the first time, in milliseconds. The first pages are often
  // there before `relay.js` is, and it takes twice as long each time.
  const TRIES = 10;
  const SOON = 100;

  let port = null;
  let tries = 0;
  // What the page has last said about its badge, for whoever comes after a connection that is gone
  let shown = null;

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
    if (port === null && connect() !== null && shown !== null) tell(shown);
  }

  function tell(message) {
    const own = connect();
    if (own === null) hear({ kind: "gone" });
    else own.postMessage(JSON.stringify(message));
  }

  // Only the last one counts.
  let badge = null;
  let isWaiting = false;
  function showBadge() {
    isWaiting = badge !== null;
    if (!isWaiting) return;
    shown = badge;
    badge = null;
    tell(shown);
    setTimeout(showBadge, PACE);
  }

  document.addEventListener(UP, (event) => {
    if (typeof event.detail !== "string" || event.detail.length > 200) return;
    let said;
    try {
      said = JSON.parse(event.detail);
    } catch {
      return;
    }
    if (IS_APP && said?.kind === "badge") {
      const { count } = said;
      if (count !== undefined && !(Number.isSafeInteger(count) && count >= 0)) return;
      badge = count === undefined ? { kind: "badge" } : { kind: "badge", count };
      if (!isWaiting) showBadge();
    } else if (!IS_APP && said?.kind === "install") {
      tell({ kind: "install" });
    }
  });

  // BYO/OS may have something for the page of an app.
  if (IS_APP) connect();
})();
