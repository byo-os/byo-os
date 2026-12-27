"use strict";

// Lets a website in the browser offer to be installed as an app: `beforeinstallprompt`, as Chrome has it. Nothing is shown
// before the page calls `prompt()`, and then only if someone has just pressed something in it, which the browser checks itself.
// It says the same whether the app is installed already or not.

(() => {
  if (!window.isSecureContext) return;
  const UP = "byo-to-desktop";
  const DOWN = "byo-from-desktop";

  const { apply, defineProperty } = Reflect;
  const free = (method) => (self, ...rest) => apply(method, self, rest);
  const { parse, stringify } = JSON;
  const own = {
    CustomEvent,
    DOMException,
    Event,
    TypeError,
    detail: free(Object.getOwnPropertyDescriptor(CustomEvent.prototype, "detail").get),
    dispatch: free(EventTarget.prototype.dispatchEvent),
    find: free(Document.prototype.querySelector),
    isActive: free(Object.getOwnPropertyDescriptor(UserActivation.prototype, "isActive").get),
    listen: free(EventTarget.prototype.addEventListener),
    unlisten: free(EventTarget.prototype.removeEventListener),
    later: free(setTimeout),
  };
  const activation = navigator.userActivation;
  const KEY = {};

  // What to do with the answer, while someone thinks about it
  let decide = null;

  class BeforeInstallPromptEvent extends own.Event {
    #answer;
    #resolve;
    #isUsed = false;
    constructor(key) {
      if (key !== KEY) throw new own.TypeError("Illegal constructor");
      super("beforeinstallprompt", { cancelable: true });
      this.#answer = new Promise((resolve) => (this.#resolve = resolve));
    }
    get platforms() {
      return ["web"];
    }
    get userChoice() {
      return this.#answer;
    }
    async prompt() {
      if (this.#isUsed) throw new own.DOMException("It was shown already", "InvalidStateError");
      if (!own.isActive(activation)) {
        throw new own.DOMException("Someone has to press something first", "NotAllowedError");
      }
      this.#isUsed = true;
      decide = this.#resolve;
      own.dispatch(document, new own.CustomEvent(UP, { detail: stringify({ kind: "install" }) }));
      return this.#answer;
    }
  }
  defineProperty(window, "BeforeInstallPromptEvent", {
    value: BeforeInstallPromptEvent,
    writable: true,
    configurable: true,
  });

  for (const name of ["beforeinstallprompt", "appinstalled"]) {
    let handler = null;
    const call = (event) => apply(handler, window, [event]);
    defineProperty(window, `on${name}`, {
      get: () => handler,
      set: (next) => {
        if (handler !== null) own.unlisten(window, name, call);
        handler = typeof next === "function" ? next : null;
        if (handler !== null) own.listen(window, name, call);
      },
      enumerable: true,
      configurable: true,
    });
  }

  own.listen(document, DOWN, (event) => {
    let message;
    try {
      message = parse(own.detail(event));
    } catch {
      return;
    }
    if (decide === null || (message?.kind !== "choice" && message?.kind !== "gone")) return;
    const isAccepted = message.accepted === true;
    decide({ outcome: isAccepted ? "accepted" : "dismissed", platform: isAccepted ? "web" : "" });
    decide = null;
    if (isAccepted) own.dispatch(window, new own.Event("appinstalled"));
  });

  own.listen(
    window,
    "load",
    () =>
      own.later(window, () => {
        const link = own.find(document, 'link[rel~="manifest" i][href]');
        if (link !== null) own.dispatch(window, new BeforeInstallPromptEvent(KEY));
      }, 0),
    { once: true },
  );
})();
