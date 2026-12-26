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
| `path`                      | The file that it shows. Its icon is next to the title, and can be dragged to a folder or another app |
| `width`, `height`           | Size of the content, without the frame                     |
| `min-width`, `min-height`, `max-width`, `max-height` | Limits for resizing               |
| `fixed`                     | It can't be resized                                        |
| `app-id`                    | The name of the app, as in `org.gnome.Calculator`          |
| `unlisted`                  | A flag: docks don't show it, as it belongs to the desktop itself |
| `icon`                      | An image, for apps that aren't [installed](../apps/APPS.md) |
| `parent`                    | The window that a dialog is about. It stays above that     |
| `modal`                     | The parent waits for it, so it gets the focus in its place |
| `sheet`                     | With a `parent`: it is a [sheet](#sheets)                  |
| `decorations=overlay`       | There is no title bar. [Our buttons](#our-buttons-on-your-content) are on top of the content |
| `bar-height`                | With that: how high the part with the buttons is. 36 without it |
| `decorations=none`          | The app draws the frame itself                             |
| `controls`                  | With that: a place in it for our buttons, as `"x y width height"` |
| `buttons`                   | Which there are, if not all of `"close,minimize,maximize"` |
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
- `radius` is that of the corners at the bottom, which the app has to round, or of all of them with
  `decorations=overlay`. `rounded-b-concentric` or `rounded-concentric` does that by itself.
- `mode` is `floating`, `maximized`, `fullscreen`, `left` or `right`.
- `active`, `resizing` and `minimized` are flags.

## Sheets

A dialog that is about one window only can be a sheet of it, with the flag `sheet`. It slides out from below the title bar or
toolbar of its `parent`, moves with that, and slides back when it is destroyed. It has no title bar and no buttons, so there should be one in it to close it,
and Escape should do that, too.

```
+app-window ask parent=w sheet modal width=360 height=140 {
  +view ask-body class="w-full h-full flex-col gap-3 p-4 bg-surface rounded-concentric overflow-clip" { … }
}
```

- With `modal`, nothing else in the window can be used. Without it, everything can, such as the toolbar while that is
  changed.
- It can't be moved, maximized or minimized by itself. That is done to its window instead.
- `max-height` in `!configure` is how much space there is below the bar.
- `title` is still what screen readers and so on know it as.
- If its parent isn't there, it is an ordinary window.

File dialogs with a `parent` are sheets, and so are modal dialogs of apps for Wayland and X11. If those have a title bar of
their own, that is a part of it, with a button to close it. Those with ours have to do without, so they have to be
closed with their own buttons or a key.

## Our buttons on your content

Usually, there is a title bar above the content. That is right for apps that know nothing about
any of this, such as those for X11. With `decorations=overlay`, the content fills the whole
window, and our buttons are on top of it, so that they can be in the toolbar of the app:

```
+app-window files title="Files" width=800 height=500 decorations=overlay bar-height=44 {
  +view body class="w-full h-full flex-col rounded-concentric overflow-clip bg-surface" {
    +view bar class="w-full h-safe-top-or-11 px-safe-top-or-2 shrink-0"
    +view rest class="w-full flex-1 pb-safe"
  }
}
```

- How much they cover is the [safe area](../../system/compositor/SAFE_AREAS.md) of what is in the
  window. For apps that draw by themselves, it is in `!configure`, as `safe-area` and `safe-corners`.
  It changes with the mode, the settings and when someone starts to use touch, so don't count on
  any numbers.
- What the app does nothing with at the height of the buttons is for the window: it can be dragged
  there, and a double click makes it larger. Buttons of the app work as always.
- `title` is still there for docks and so on.

The buttons are three dots, until the pointer is there, or a finger touches them. Then they
become ×, ▽ and ○ on a tray, which is a [bubble](../../system/compositor/RELIEF.md#bubbles). The triangle points to the dock.

For fingers, there is a bar at the bottom as well. It moves the window. Tapping it opens the same
buttons, and those for the halves of the screen. If the window fills the screen, swiping up
minimizes it. Usually it is only there once someone has used touch.

`byo-settings write windows buttons right` puts the buttons on the other side, and `handle` is `auto`,
`always` or `never`, for the bar.

## Other events

- `!close`: someone wants to close it. The app destroys the window, or asks first.
- `!activate`: it came to the front, or is new. The app gives the focus to something in it,
  with `.focus`, for the `seat` if there is one.

## Messages

Anyone can send these to a window: `.move`, `.resize edges=bottom-right`, `.maximize`,
`.unmaximize`, `.toggle-maximize`, `.tile to=left-third`, `.fullscreen`, `.unfullscreen`, `.minimize`, `.activate`
and `.close`.

`.tile` lets a window fill a part of the screen: `left`, `right`, `top`, `bottom`, `top-left`,
`top-right`, `bottom-left`, `bottom-right`, `left-third`, `center-third`, `right-third`,
`left-two-thirds`, `right-two-thirds` or `center`. That is its `mode` then. People get there with
[keys](#keys), with the menu Window, or by dragging it to an edge or a corner of the screen, which
shows what it will fill. Close to the middle of the top edge, there is a picker with layouts to drop
it on.

`.move` and `.resize` follow the pointer until its button is released, so they are for apps
that draw their own title bar: send them when it is pressed.

## Panels

A bar or dock that windows shouldn't cover makes an object that says how much space it
takes at the edges of the screen. Maximized windows stay out of it. Those that are
`fullscreen` cover the panels, which should have an `order` from 500000 to 599999.

```
+reserve dock bottom=64 dock
```

The flag `dock` is for the one that minimized windows go to.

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

## Spaces

A space has its own windows. There is at least one desktop, and people can add more. A window that
gets `fullscreen` has a space for itself and its dialogs, next to the desktop that it is from, until
it leaves the full screen. If a window is activated that is somewhere else, its space is shown.
There is an object for each, for whoever wants to show them:

```
+space windows:space-2 number=2 name="Desktop 2" order=1 current
```

`window` is the one that has it for itself. Send `.activate` to go to one. The `space` of a
`window-info` is the `number`, and `.to-space notes-app:notes to=2` puts a window there, or `to=next`,
`previous` or `new`.

The overview shows all windows of a space next to each other, with the spaces above them. One picks
a window, or drags it to another space.

## For fingers

If a window fills the screen, swiping up from the bar at the bottom puts it away. Staying there for
a moment shows the overview instead. At the left or right, it fills that half, and one picks what
goes into the other.

## Keys

| Key                   |                                       |
|-----------------------|---------------------------------------|
| Alt+Tab, Alt+Shift+Tab | The app that was used before, and others while Alt is held. Escape goes back |
| Alt+`                 | The next window of the app            |
| Super+Tab, Super+`    | All windows, or those of the app      |
| Ctrl+Super+left, right | Another space                         |
| Alt+F4                | Close                                 |
| Super+arrows          | Maximize, restore, left and right half. Two after each other are for a quarter |
| Super and dragging    | Move the window, wherever it is grabbed. It stays behind others |

If the `key-bindings` object has `style=mac`, which it does by default (see
[`SETTINGS.md`](../settings/SETTINGS.md)), these are different, and ⌘ is Super:

| Key                   |                                       |
|-----------------------|---------------------------------------|
| ⌘Tab, ⇧⌘Tab, ⌘`       | As with Alt, which works as well      |
| ⌃↑, ⌃↓                | All windows, or those of the app      |
| ⌃←, ⌃→                | Another space                         |
| ⌘M                    | Minimize                              |
| ⌘H                    | Minimize all windows of the app       |
| ⌘Q                    | [Quit](../apps/APPS.md#one-app-however-many-processes) the app |
| ⌃⌘F                   | Full screen, and back                 |
| ⌃⌥ and arrows         | Maximize, restore, left and right half. Two after each other are for a quarter |
| ⌃⌥ and U, I, J, K     | Quarters. All of these with ⌃⌥ work in either style |
| ⌃⌥ and D, F, G        | Thirds                                |
| ⌃⌥ and E, T           | Two thirds, at the left or right      |
| ⌃⌥C, ⌃⌥↩, ⌃⌥⌫         | Center, maximize, restore             |

⌘ with arrows is for moving in text then.
