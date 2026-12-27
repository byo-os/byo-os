"use strict";

// `style.css` is written by BYO/OS next to this file. New documents get it before anything is drawn, as the engine
// keeps the registration. Those that are open get it from here, when BYO/OS says that it is different.

const STYLE = {
  id: "byo-style",
  matches: ["<all_urls>"],
  css: ["style.css"],
  cssOrigin: "user",
  allFrames: true,
  matchOriginAsFallback: true,
  runAt: "document_start",
};

// What open pages have from us
let worn = null;
let hasChanged = false;

async function change(tab, old, sheet) {
  const target = { tabId: tab.id, allFrames: true };
  await browser.scripting.insertCSS({ target, origin: "USER", css: sheet });
  if (old !== null && old !== sheet) {
    await browser.scripting.removeCSS({ target, origin: "USER", css: old });
  }
}

async function read() {
  const answer = await fetch(browser.runtime.getURL("style.css"), { cache: "no-store" });
  return answer.text();
}

async function dress() {
  const sheet = await read();
  // The files are read again when a registration is made or updated.
  const known = await browser.scripting.getRegisteredContentScripts({ ids: [STYLE.id] });
  if (known.length > 0) {
    await browser.scripting.updateContentScripts([STYLE]);
  } else {
    await browser.scripting.registerContentScripts([STYLE]);
  }
  const old = worn;
  worn = sheet;
  hasChanged ||= old !== null && old !== sheet;
  const tabs = await browser.tabs.query({});
  // Some can't be changed, such as error pages of the engine.
  await Promise.allSettled(tabs.map((tab) => change(tab, old, sheet)));
}

// A tab is only known a while after it was made, and may have missed a change until then.
async function welcome(tab) {
  if ((await read()) !== worn) {
    await dress();
  } else if (hasChanged) {
    await change(tab, null, worn);
  }
}

// One after the other, so that the last one counts
let last = Promise.resolve();
function begin(work) {
  last = last.then(work).catch((error) => console.error("BYO/OS:", error));
}

browser.commands.onCommand.addListener(() => begin(dress));
browser.tabs.onCreated.addListener((tab) => begin(() => welcome(tab)));
begin(dress);
