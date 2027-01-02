"use strict";

// Between our scripts in pages and BYO/OS, which the engine starts a small program for. Who has said something is what the
// engine knows about it, and never what is in a message. See “Apps from websites” in `WEBVIEW.md`.

(() => {
  const HOST = "org.byo.webapps";
  const LONGEST = 4096;

  // The pages that are there, by the numbers that BYO/OS knows them by
  const pages = new Map();
  let last = 0;
  let host = null;

  function connect() {
    if (host !== null) return host;
    const port = browser.runtime.connectNative(HOST);
    host = port;
    port.onMessage.addListener((message) => pages.get(message.port)?.postMessage(message.say));
    port.onDisconnect.addListener(() => {
      if (host !== port) return;
      host = null;
      const all = [...pages.values()];
      pages.clear();
      for (const page of all) page.disconnect();
    });
    return port;
  }

  browser.runtime.onConnect.addListener((page) => {
    const { tab, frameId, url } = page.sender ?? {};
    if (tab === undefined || frameId !== 0) {
      page.disconnect();
      return;
    }
    const port = ++last;
    pages.set(port, page);
    // `sight.js`, or else `bridge.js`
    const by = page.name === "sight" ? { by: "sight" } : {};
    const tell = (what) => connect().postMessage({ ...what, ...by, port, tab: tab.id, url });
    page.onMessage.addListener((says) => {
      if (typeof says === "string" && says.length <= LONGEST) tell({ says });
    });
    page.onDisconnect.addListener(() => {
      if (pages.delete(port) && host !== null) tell({ is: "closed" });
    });
    tell({ is: "opened" });
  });
})();
