# The desktop in a browser

A trial. Here, the [orchestrator](../../../system/orchestrator) and the daemons for controls, text, windows and pop-ups are the same programs as on a
computer, built for WASIX. The page only does what the Bevy compositor does otherwise: it shows `view`, `text`, `layer` and `window`, and says what
people do. The apps, and how they look and behave, don't know about it.

```
app, controls, text, windows, popups  <- pipes ->  orchestrator  <- stdin, stdout ->  page
```

The other way, where the page draws the controls itself, is the [WASIX host](../wasix/README.md). It has everything that is missing here, and stays.

```sh
python3 platforms/web/desktop/build.py calculator
node platforms/web/desktop/test.cjs
```

The result is in `target/web-desktop`. It has to be served with `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`,
as the programs share memory. The test needs Playwright, and takes the browser from `CHROMIUM` if that is set.

## How it works

| File | |
|---|---|
| `start.ts` | Starts the orchestrator with everything else in one package, and passes on what it writes |
| `protocol.ts` | Reads and writes commands |
| `compositor.ts` | What it observes and answers, such as `?measure`, and the `screen` and `appearance` |
| `tree.ts` | Objects as elements, with styles from the rules of the compositor (`../classes.py`), transitions and roles |
| `input.ts` | Events, which go down and up as in `system/compositor/src/events`, and the focus |
| `edit.ts` | `text-edit`, as an `<input>` or `<textarea>` |

The router is the same as on a computer, too. Only what is around it isn't: `threads.rs` of the orchestrator has a thread for each pipe instead of tokio.

Daemons say what a view is with [`role` and `aria-…`](../../../services/controls/CONTROLS.md#what-they-are). A view with `role=button` is a real `<button>`, and all others are
a `<div>` with that role. The daemon alone decides what happens when it is pressed. If a screen reader presses something, the page says that a pointer did.

Text fields are drawn by the text daemon, except for the [text itself](../../../system/compositor/INPUT.md#fields-of-whoever-shows-them).

## What differs from the Bevy compositor

- `relief`, `bubble` and `glass` are left out, as they are shaders.
- It mixes translucent colors as light, and browsers mix their numbers. Black shadows are converted, which nearly looks the same. Other
  translucent colors are lighter or darker, such as the gray keys of the calculator. Letters are a bit bolder.
- Icons are drawn by the page, as `byo-icons` can't be built for WASIX yet.

## What is missing

- `tty`, `buffer`, images, the clipboard, `shortcut`, drag and drop, 3D, and animations for what appears and disappears
- Settings and themes. Whether it is dark is up to the browser.
- In native fields: most verbs such as `.move`, Vim and several carets. Apps don't get what is typed there as `keydown`.
- Programs that crash aren't started again, and there is no `?start`.
- Tab stays within the page.
