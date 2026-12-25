# Windows

The compositor knows nothing about windows of apps. This daemon claims `app-window`, draws
the frame, and decides where a window is. The app puts its content into it like into any
other object:

```
+app-window notes title="Notes" width=420 height=260 {
  +view body class="w-full h-full bg-zinc-900"
}
```

[`examples/windows/notes.py`](../../examples/windows/notes.py) is a complete app.

| Prop                        | Meaning                                                    |
|-----------------------------|------------------------------------------------------------|
| `title`                     |                                                            |
| `width`, `height`           | Size of the content, without the frame                     |
| `min-width`, `min-height`, `max-width`, `max-height` | Limits for resizing               |
| `fixed`                     | It can't be resized                                        |
| `app-id`                    | The name of the app, as in `org.gnome.Calculator`          |
| `unlisted`                  | A flag: docks don't show it, as it belongs to the desktop itself |
| `icon`                      | An image, for apps that aren't [installed](../apps/APPS.md) |
| `parent`                    | The window that a dialog is about. It stays above that     |
| `modal`                     | The parent waits for it, so it gets the focus in its place |
| `decorations=none`          | The app draws the frame itself                             |
| `shape`                     | With `decorations=none`: `rect` if it fills its whole size, or `alpha` if it has the shape of what is drawn. It gets a shadow and an outline like that. Without it, the app draws its own |
| `x`, `y`                    | Where the content should be. Otherwise the daemon finds a place |

## Sizes

Only the app changes the size of a window. When someone drags its edge, the daemon says how
large it should be, and the app answers by drawing that and setting `width` and `height` in
the same batch. So the frame never has another size than what is in it.

```
!configure 3 notes max-width=1280 max-height=684 width=500 height=300 x=120 y=136 radius=12 mode=floating active resizing
@app-window notes width=500 height=300 …
```

- Without `width` and `height`, the size is up to the app.
- `max-width` and `max-height` are how large it can be to fit on the screen. A new window
  that is larger is asked to be smaller.
- `x` and `y` are where its content is on the screen.
- `radius` is that of the corners at the bottom, which the app has to round.
- `mode` is `floating`, `maximized`, `fullscreen`, `left` or `right`.
- `active`, `resizing` and `minimized` are flags.

## Other events

- `!close`: someone wants to close it. The app destroys the window, or asks first.
- `!activate`: it came to the front, or is new. The app gives the focus to something in it,
  with `.focus`, for the `seat` if there is one.

## Messages

Anyone can send these to a window: `.move`, `.resize edges=bottom-right`, `.maximize`,
`.unmaximize`, `.toggle-maximize`, `.fullscreen`, `.unfullscreen`, `.minimize`, `.activate`
and `.close`.

`.move` and `.resize` follow the pointer until its button is released, so they are for apps
that draw their own title bar: send them when it is pressed.

## Panels

A bar or dock that windows shouldn't cover makes an object that says how much space it
takes at the edges of the screen. Maximized windows stay out of it. Those that are
`fullscreen` cover the panels, which should have an `order` from 500000 to 599999.

```
+reserve dock bottom=64
```

What has to be in front of everything, such as the candidates of an input method, should have
an `order` of more than 1000000.

There is a `window-info` for each window, for docks, task switchers and so on. An `app-window`
can't be observed, as this daemon draws something else in its place.

```
+window-info notes-app_-notes-info window=notes-app:notes title="Notes" app-id=org.notes
  mode=floating order=1010 active
```

`parent` is there for dialogs, `minimized` is a flag, and those with a higher `order` are in
front of others. If the app isn't a program of the orchestrator, such as those of Wayland, the
window says its process as `pid`. It can have an `icon` too, such as `$img(3)`, which docks show if
nobody knows the app. The [messages](#messages) go to the `window`: `.activate notes-app:notes`.

## Keys

| Key                   |                                       |
|-----------------------|---------------------------------------|
| Alt+Tab               | The window that was active before     |
| Alt+Shift+Tab         | The one that is furthest back         |
| Alt+F4                | Close                                 |
| Super+arrows          | Maximize, restore, left and right half |
| Super and dragging    | Move the window, wherever it is grabbed |

If the `key-bindings` object has `style=mac`, which it does by default (see
[`SETTINGS.md`](../settings/SETTINGS.md)), these are different, and ⌘ is Super:

| Key                   |                                       |
|-----------------------|---------------------------------------|
| ⌘Tab, ⇧⌘Tab           | As with Alt, which works as well      |
| ⌘M                    | Minimize                              |
| ⌘H                    | Minimize all windows of the app       |
| ⌘Q                    | [Quit](../apps/APPS.md#one-app-however-many-processes) the app |
| ⌃⌘F                   | Full screen, and back                 |
| ⌃⌥ and arrows         | Maximize, restore, left and right half |

⌘ with arrows is for moving in text then.
