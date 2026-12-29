// The page for people without BYO/OS. What is after the # in the address is the drop and its key, and is never sent to anyone.
// All that is in a drop is from someone else: it only gets into the page as text.
"use strict";

const PART = 4 * 1024 * 1024;
const $ = (id) => document.getElementById(id);
const UNITS = ["bytes", "KB", "MB", "GB", "TB"];
const PROBLEMS = {
  gone: "This link has expired, or was used as often as it can be.",
  full: "There isn’t enough space for these files.",
  changed: "These files were changed since the link was made. Ask for a new link.",
};

class Problem extends Error {}

function size(bytes) {
  let unit = 0;
  while (bytes >= 1000 && unit < 4) { bytes /= 1000; unit++; }
  return `${unit && bytes < 99.95 ? bytes.toFixed(1) : Math.round(bytes)} ${UNITS[unit]}`;
}

function show(title, text = "", hint = "") {
  $("title").textContent = title;
  $("text").textContent = text;
  $("hint").textContent = hint;
}

function button(label, press, kind = "") {
  const new_ = document.createElement("button");
  new_.type = "button";
  new_.textContent = label;
  new_.className = kind;
  new_.addEventListener("click", press);
  return new_;
}

function failed(e) {
  $("progress").hidden = true;
  show("That didn’t work", e instanceof Problem ? e.message : "The files couldn’t be read. Check that you have the whole link.");
}

/** A name of a file from someone else, which can't get out of a folder */
const clean = (name) => String(name).replace(/[\/\\\0]/g, "_").replace(/^\.{0,2}$/, "_");

const pause = (seconds) => new Promise((done) => setTimeout(done, seconds * 1000));

/** Ask the server. A connection that was lost is tried again for about two minutes. */
async function ask(method, what, query, { key, body } = {}) {
  const url = `/drop/${what}?${new URLSearchParams(query)}`;
  const headers = key ? { "X-Drop-Key": key } : {};
  for (let tries = 0; ; tries++) {
    try {
      const reply = await fetch(url, { method, headers, body, cache: "no-store", credentials: "omit", referrerPolicy: "no-referrer" });
      if (reply.headers.get("Content-Type") === "application/octet-stream") {
        return new Uint8Array(await reply.arrayBuffer());
      }
      if (reply.status >= 500) throw new Error("busy");
      const answer = await reply.json();
      if (answer.error === "failed") throw new Error("busy");
      if (answer.error) throw new Problem(PROBLEMS[answer.error] ?? "The server refused this.");
      return answer;
    } catch (e) {
      if (e instanceof Problem) throw e;
      if (tries >= 7) throw new Problem("The connection was lost. Check your network, then reload this page.");
      await pause(2 ** Math.min(tries, 5));
    }
  }
}

function progress(total) {
  let done = 0;
  $("progress").value = 0;
  $("progress").hidden = total < PART;
  return (more) => { done += more; $("progress").value = total ? done / total : 1; };
}

function save(blob, name) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}

/** The ticket is good for a day, so that loading the page again isn't another use. */
async function ticketFor(id) {
  const name = `ticket-${id}`;
  const known = sessionStorage.getItem(name);
  if (known) return known;
  const { ticket } = await ask("POST", "take", { id });
  sessionStorage.setItem(name, ticket);
  return ticket;
}

async function receive(id, cipher) {
  const key = await ticketFor(id);
  const part = async (n) => cipher.open(id, n, await ask("GET", "part", { id, n }, { key }));
  const list = JSON.parse(new TextDecoder().decode(await part(0)));
  const files = list.files ?? [];
  const all = files.reduce((sum, f) => sum + f.size, 0);
  const text = list.url ?? list.text;
  const what = files.length === 1 ? "a file" : files.length ? `${files.length} files` : list.url ? "a link" : "a text";
  show(list.from ? `${list.from} sent you ${what}` : `You received ${what}`, files.length ? size(all) : "",
    files.length ? "Only open files from people you know." : "");
  $("note").textContent = list.note ?? "";
  $("note").hidden = !list.note;
  $("buttons").replaceChildren();
  if (text) {
    $("message").hidden = false;
    $("message").textContent = text;
    if (/^https?:\/\//i.test(list.url ?? "")) {
      const link = document.createElement("a");
      Object.assign(link, { href: list.url, rel: "noopener noreferrer", className: "button", textContent: "Open Link" });
      $("buttons").append(link);
    }
    const field = $("message");
    $("buttons").append(button("Copy", async (e) => {
      const shown = e.target;
      if (navigator.clipboard) {
        await navigator.clipboard.writeText(text);
      } else {
        getSelection().selectAllChildren(field);
        document.execCommand("copy");
      }
      shown.textContent = "Copied";
    }, "second"));
  }

  let busy = false;
  const buttons = [];
  /** Get files, one part after the other. What has come goes into blobs, which don't have to stay in memory. */
  const get = async (some, done) => {
    if (busy) return;
    busy = true;
    buttons.forEach((b) => { b.disabled = true; });
    try {
      const step = progress(some.reduce((sum, f) => sum + f.size, 0));
      for (const file of some) {
        const blobs = [];
        let sum = 0;
        for (let i = 0; i * PART < file.size; i++) {
          const data = await part(file.first + i);
          if (data.length !== Math.min(PART, file.size - i * PART)) throw new Error("a part is wrong");
          sum = crc(sum, data);
          blobs.push(new Blob([data]));
          step(data.length);
        }
        done(file, blobs, sum);
      }
    } catch (e) {
      failed(e);
      throw e;
    } finally {
      busy = false;
      $("progress").hidden = true;
      buttons.forEach((b) => { b.disabled = false; });
    }
  };
  const nameOf = (file) => clean(file.path.at(-1));
  const one = (file) => get([file], (_, blobs) => save(new Blob(blobs, { type: "application/octet-stream" }), nameOf(file))).catch(() => {});
  if (files.length === 1) {
    const save_ = button("Save", () => one(files[0]));
    buttons.push(save_);
    $("buttons").append(save_);
  } else if (files.length && all < LARGEST_ZIP && files.length < 60000) {
    const whole = button("Save All", async () => {
      const made = zip();
      try {
        await get(files, (file, blobs, sum) => made.add(file.path.map(clean).join("/"), blobs, sum));
        save(made.end(), "Files.zip");
      } catch { /* It says so already. */ }
    });
    buttons.push(whole);
    $("buttons").append(whole);
  }
  for (const file of files) {
    const row = document.createElement("li"), name = document.createElement("span"), about = document.createElement("small");
    name.textContent = file.path.map(clean).join("/");
    about.textContent = size(file.size);
    row.append(name, about);
    if (files.length > 1) {
      const save_ = button("Save", () => one(file));
      save_.setAttribute("aria-label", `Save ${nameOf(file)}`);
      buttons.push(save_);
      row.append(save_);
    }
    $("files").append(row);
  }
}

async function give(id, cipher) {
  const list = JSON.parse(new TextDecoder().decode(await cipher.open(id, 0, await ask("GET", "part", { id, n: 0 }))));
  show(list.from ? `${list.from} asks you for files` : "Send files", "", "The files are encrypted in your browser before they are sent.");
  $("note").textContent = list.note ?? "";
  $("note").hidden = !list.note;
  $("send").hidden = false;
  let chosen = [];
  const start = button("Send", send);
  start.disabled = true;
  $("buttons").replaceChildren(start);
  const choose = (files) => {
    chosen = [...files];
    start.disabled = !chosen.length;
    $("files").replaceChildren(...chosen.map((file) => {
      const row = document.createElement("li"), name = document.createElement("span"), about = document.createElement("small");
      name.textContent = file.name;
      about.textContent = size(file.size);
      row.append(name, about);
      return row;
    }));
  };
  $("choose").addEventListener("change", (e) => choose(e.target.files));
  addEventListener("dragover", (e) => e.preventDefault());
  addEventListener("drop", (e) => { e.preventDefault(); if (!$("send").hidden && e.dataTransfer.files.length) choose(e.dataTransfer.files); });
  $("send").addEventListener("submit", (e) => e.preventDefault());

  async function send() {
    const stay = (e) => e.preventDefault();
    addEventListener("beforeunload", stay);
    $("send").hidden = true;
    $("buttons").replaceChildren();
    try {
      const total = chosen.reduce((sum, f) => sum + f.size, 0);
      show("Sending…", size(total), "Keep this page open until everything is sent.");
      const { id: own, key } = await ask("POST", "begin", { id });
      const step = progress(total);
      const files = [];
      let next = 1;
      for (const file of chosen) {
        files.push({ path: [file.name], size: file.size, first: next });
        for (let at = 0; at < file.size; at += PART, next++) {
          let data;
          try {
            data = new Uint8Array(await file.slice(at, at + PART).arrayBuffer());
          } catch {
            throw new Problem(`“${file.name}” can’t be read any more. Choose it again.`);
          }
          await ask("POST", "part", { id: own, n: next }, { key, body: await cipher.seal(own, next, data) });
          step(data.length);
        }
      }
      const about = new TextEncoder().encode(JSON.stringify({ from: $("from").value.trim(), files }));
      await ask("POST", "part", { id: own, n: 0 }, { key, body: await cipher.seal(own, 0, about) });
      await ask("POST", "end", { id: own, parts: next }, { key });
      $("progress").hidden = true;
      show("Sent", "You can close this page.");
    } catch (e) {
      failed(e);
    } finally {
      removeEventListener("beforeunload", stay);
    }
  }
}

async function begin() {
  const [id, key] = location.hash.slice(1).split(".");
  if (!/^k[a-z0-9]{15,39}$/.test(id ?? "") || !key) {
    return show("This link isn’t complete", "Copy the whole link, with everything after the #.");
  }
  try {
    const cipher = Cipher.parse(key), about = await ask("GET", "about", { id });
    if (about.ask) return await give(id, cipher);
    if (sessionStorage.getItem(`ticket-${id}`)) return await receive(id, cipher);
    show("Someone sent you something", "", about.left < 100 ? `This link can be opened ${about.left === 1 ? "once" : `${about.left} times`}.` : "");
    const open = button("Open", async () => {
      open.disabled = true;
      await receive(id, cipher).catch(failed);
    });
    $("buttons").replaceChildren(open);
  } catch (e) {
    failed(e);
  }
}

addEventListener("hashchange", () => location.reload());
begin();
