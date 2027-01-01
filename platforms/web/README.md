# In a browser

The [orchestrator](../../system/orchestrator), the daemons and the app are the same code as on a computer, built for WASIX. The page only does what a compositor does otherwise: it shows
objects, and says what people do. No app has anything special for it.

```
app, controls, text, windows, …  <- pipes ->  orchestrator  <- stdin, stdout ->  page
```

All of them are threads of one program, as starting several is slow in a browser, see [One process](../PLATFORMS.md#one-process).

```sh
npm ci --prefix platforms/web
byo-native run web calculator                    # with our controls
byo-native run web calculator --look native      # with those of the browser
node platforms/web/test.cjs                      # needs Playwright, and takes the browser from CHROMIUM if that is set
```

The result is in `target/native/web/<app>`, for any web server that sends `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`, as threads
share memory.

## How it works

| File | |
|---|---|
| `start.ts` | Starts the program that `app.json` names, and passes on what it writes |
| `protocol.ts` | Reads and writes commands |
| `compositor.ts` | What it observes and answers, such as `?measure`, and the `screen` and `native-widgets` |
| `tree.ts` | Objects as elements, with transitions and roles |
| `classes.ts`, `layout.ts`, `text.ts`, `safe.ts` | What they look like. `names.py` reads skins, colors and sizes from the code of the compositor |
| `icons.ts` | `icon`, with the files of our themes |
| `images.ts` | Pictures that programs send, as in the graphics protocol of kitty |
| `input.ts` | Events, which go down and up as in `system/compositor/src/events`, and the focus |
| `edit.ts` | `text-edit`, as an `<input>` or `<textarea>` |
| `native.ts` | [`native`](../WIDGETS.md) objects, as `<button>`, `<select>` and so on |
| `windows.ts` | `native-window`: the first one is the page, others are `<dialog>` elements in front of it |
| `routes.ts` | The [address](../ROUTES.md) |

Daemons say what a view is with [`role` and `aria-…`](../../services/controls/CONTROLS.md#what-they-are). A view with `role=button` is a real `<button>`, and all others are a `<div>` with that
role. The daemon alone decides what happens when it is pressed. If a screen reader presses something, the page says that a pointer did.

In both looks, the [text of a field](../../system/compositor/INPUT.md#fields-of-whoever-shows-them) is an element of the browser. The text daemon draws what is around it.

A window that isn't the first one gets a bar with its title and a button to close it from the page. It can't be moved yet.

## Addresses

Without more, the [route](../ROUTES.md) is after a `#`, such as `#/notes/ideas`, which works with any server. For addresses such as `/notes/ideas`, change `index.html`: set `data-address="path"`, and add
`<base href="/">` as the first thing in it, with the folder where the app is. The server has to answer with this `index.html` for all addresses in there that aren't files.

## What differs from the usual compositor

- `relief`, `bubble` and `glass` are left out, as they are shaders.
- It mixes translucent colors as light, and browsers mix their numbers. Black shadows are converted, which nearly looks the same. Other translucent colors are lighter or darker, such as the gray
  keys of the calculator. Letters are a bit bolder.
- All windows are on one `screen`, with places from the corner of the page.
- With the native look, `segmented` and `stepper` are drawn by us, as browsers have nothing like them. A `<select>` has no icons.

## What is missing

- What an app writes is gone when the page is closed, as the files are only in memory.
- `tty`, `buffer`, images, the clipboard, `shortcut`, drag and drop, 3D, and animations for what appears and disappears
- Themes. Whether it is dark is up to the browser.
- In fields: most verbs such as `.move`, Vim and several carets. Apps don't get what is typed there as `keydown`.
- Daemons that crash aren't started again, and there is no `?start`.
- Tab stays within the page.
