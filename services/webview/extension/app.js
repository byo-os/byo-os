"use strict";

// What an app that was made from a website finds in its pages, and the engine doesn't have: badges, `display-mode` for
// scripts, and files that it is opened with. It is part of the page, which can change everything. So what it says is worth as
// much as what the page says, and what is built in is taken before the page can replace it.

(() => {
  const DISPLAY = "@DISPLAY@";
  const UP = "byo-to-desktop";
  const DOWN = "byo-from-desktop";

  const { apply, defineProperty } = Reflect;
  const free = (method) => (self, ...rest) => apply(method, self, rest);
  const { parse, stringify } = JSON;
  const { trunc } = Math;
  const { freeze } = Object;
  const { isSafeInteger } = Number;
  const own = {
    CustomEvent,
    DataTransfer,
    DOMException,
    File,
    Number,
    TypeError,
    Uint8Array,
    add: free(DataTransferItemList.prototype.add),
    append: free(Node.prototype.appendChild),
    atob: free(atob),
    code: free(String.prototype.charCodeAt),
    create: free(Document.prototype.createElement),
    detail: free(Object.getOwnPropertyDescriptor(CustomEvent.prototype, "detail").get),
    dispatch: free(EventTarget.prototype.dispatchEvent),
    listen: free(EventTarget.prototype.addEventListener),
    lower: free(String.prototype.toLowerCase),
    matchMedia: free(matchMedia),
    push: free(Array.prototype.push),
    replace: free(String.prototype.replace),
    shift: free(Array.prototype.shift),
    submit: free(HTMLFormElement.prototype.submit),
  };
  const define = (target, name, value) =>
    defineProperty(target, name, { value, writable: true, enumerable: true, configurable: true });
  const tell = (message) =>
    own.dispatch(document, new own.CustomEvent(UP, { detail: stringify(message) }));

  // Badges

  define(Navigator.prototype, "setAppBadge", async function setAppBadge(count) {
    if (count === undefined) return tell({ kind: "badge" });
    const number = trunc(own.Number(count));
    if (!isSafeInteger(number) || number < 0) throw new own.TypeError("The number of a badge can't be this");
    tell({ kind: "badge", count: number });
  });
  define(Navigator.prototype, "clearAppBadge", async function clearAppBadge() {
    tell({ kind: "badge", count: 0 });
  });

  // What the app looks like. The engine always says `browser` for it, also in style sheets, where nothing can be done.

  const MODE = /\(\s*display-mode\s*:\s*([a-z-]+)\s*\)/gi;
  const YES = "(min-width: 0px)";
  const NO = "(min-width: 9999999px)";
  define(window, "matchMedia", function matchMedia(query) {
    if (arguments.length === 0) throw new own.TypeError("matchMedia() needs a query");
    const text = `${query}`;
    const real = own.replace(text, MODE, (_, mode) => (own.lower(mode) === DISPLAY ? YES : NO));
    const list = own.matchMedia(window, real);
    if (real !== text) defineProperty(list, "media", { value: text, configurable: true });
    return list;
  });
  defineProperty(Navigator.prototype, "standalone", {
    get: () => true,
    enumerable: true,
    configurable: true,
  });

  // What it is opened with

  const KEY = {};
  let consumer = null;
  const launches = [];

  // Like a `FileSystemFileHandle`, but what was read from the file is all that there is.
  class OpenedFile {
    #file;
    constructor(key, file) {
      if (key !== KEY) throw new own.TypeError("Illegal constructor");
      this.#file = file;
      define(this, "name", file.name);
      define(this, "kind", "file");
    }
    async getFile() {
      return this.#file;
    }
    async isSameEntry(other) {
      return this === other;
    }
    async queryPermission(wish) {
      return wish?.mode === "readwrite" ? "denied" : "granted";
    }
    async requestPermission(wish) {
      return this.queryPermission(wish);
    }
    async createWritable() {
      throw new own.DOMException("This file can only be read", "NotAllowedError");
    }
  }

  class LaunchParams {
    #url;
    #files;
    constructor(key, url, files) {
      if (key !== KEY) throw new own.TypeError("Illegal constructor");
      this.#url = url;
      this.#files = freeze(files);
    }
    get targetURL() {
      return this.#url;
    }
    get files() {
      return this.#files;
    }
  }

  class LaunchQueue {
    constructor(key) {
      if (key !== KEY) throw new own.TypeError("Illegal constructor");
    }
    setConsumer(next) {
      if (typeof next !== "function") throw new own.TypeError("The consumer has to be a function");
      consumer = next;
      while (launches.length > 0) next(own.shift(launches));
    }
  }

  for (const kind of [LaunchParams, LaunchQueue]) {
    defineProperty(window, kind.name, { value: kind, writable: true, configurable: true });
  }
  define(window, "launchQueue", new LaunchQueue(KEY));

  function launch(files) {
    const handles = [];
    for (let i = 0; i < files.length; i += 1) own.push(handles, new OpenedFile(KEY, files[i]));
    const params = new LaunchParams(KEY, location.href, handles);
    if (consumer === null) own.push(launches, params);
    else consumer(params);
  }

  // What is shared with the app goes to its website like a form that someone has filled in.
  function send(action, fields, about, files) {
    const form = own.create(document, "form");
    form.method = "post";
    form.enctype = "multipart/form-data";
    form.action = action;
    form.hidden = true;
    const add = (type, name) => {
      const input = own.create(document, "input");
      input.type = type;
      input.name = name;
      own.append(form, input);
      return input;
    };
    for (let i = 0; i < fields.length; i += 1) add("hidden", fields[i][0]).value = fields[i][1];
    for (let i = 0; i < files.length; i += 1) {
      const box = new own.DataTransfer();
      own.add(box.items, files[i]);
      add("file", about[i].field).files = box.files;
    }
    own.append(document.body ?? document.documentElement, form);
    own.submit(form);
  }

  function whenReady(work) {
    if (document.readyState !== "loading") work();
    else own.listen(document, "DOMContentLoaded", work, { once: true });
  }

  function bytes(text) {
    const raw = own.atob(window, text);
    const data = new own.Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i += 1) data[i] = own.code(raw, i);
    return data;
  }

  // Files come in pieces, as messages can't be of any size.
  let coming = null;
  own.listen(document, DOWN, (event) => {
    let message;
    try {
      message = parse(own.detail(event));
    } catch {
      return;
    }
    switch (message?.kind) {
      case "launch": {
        const parts = [];
        for (let i = 0; i < message.files.length; i += 1) own.push(parts, []);
        coming = { message, parts };
        break;
      }
      case "piece":
        if (coming !== null) own.push(coming.parts[message.file], bytes(message.data));
        break;
      case "end": {
        if (coming === null) break;
        const { post, fields, files: about } = coming.message;
        const files = [];
        for (let i = 0; i < about.length; i += 1) {
          own.push(files, new own.File(coming.parts[i], about[i].name, { type: about[i].type }));
        }
        coming = null;
        if (typeof post === "string") whenReady(() => send(post, fields, about, files));
        else launch(files);
        break;
      }
    }
  });
})();
