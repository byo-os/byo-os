"use strict";

// Two sheets are written by BYO/OS next to this file: how controls look, and that the page itself has no scroll bar, if
// BYO/OS draws that. What scrolls in a page keeps the one of the engine. New documents get them before anything is drawn, as
// the engine keeps the registrations. Those that are open get the first one from here, when BYO/OS says that it is different.
// The second one would change nothing there, as the engine only looks at it when a page begins.

const SHEETS = [
  { id: "byo-style", file: "style.css", allFrames: true },
  { id: "byo-bars", file: "bars.css", allFrames: false },
];

const registration = ({ id, file, allFrames }) => ({
  id,
  allFrames,
  matches: ["<all_urls>"],
  css: [file],
  cssOrigin: "user",
  matchOriginAsFallback: true,
  runAt: "document_start",
});

// What open pages have from us
let worn = null;
let hasChanged = false;

async function change(tab, old, sheets) {
  const target = { tabId: tab.id, allFrames: true };
  const [sheet, before] = [sheets[0], old?.[0]];
  await browser.scripting.insertCSS({ target, origin: "USER", css: sheet });
  if (before !== undefined && before !== sheet) {
    await browser.scripting.removeCSS({ target, origin: "USER", css: before });
  }
}

function read() {
  return Promise.all(
    SHEETS.map(async ({ file }) => {
      const answer = await fetch(browser.runtime.getURL(file), { cache: "no-store" });
      return answer.text();
    }),
  );
}

const isSame = (a, b) => a !== null && b !== null && a.every((sheet, i) => sheet === b[i]);

async function dress() {
  const sheets = await read();
  // The files are read again when a registration is made or updated.
  const known = await browser.scripting.getRegisteredContentScripts({ ids: SHEETS.map(({ id }) => id) });
  const isKnown = ({ id }) => known.some((one) => one.id === id);
  const old = SHEETS.filter(isKnown).map(registration);
  const fresh = SHEETS.filter((sheet) => !isKnown(sheet)).map(registration);
  if (old.length > 0) await browser.scripting.updateContentScripts(old);
  if (fresh.length > 0) await browser.scripting.registerContentScripts(fresh);
  const before = worn;
  worn = sheets;
  hasChanged ||= before !== null && !isSame(before, sheets);
  const tabs = await browser.tabs.query({});
  // Some can't be changed, such as error pages of the engine.
  await Promise.allSettled(tabs.map((tab) => change(tab, before, sheets)));
}

// A tab is only known a while after it was made, and may have missed a change until then.
async function welcome(tab) {
  if (!isSame(await read(), worn)) {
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
