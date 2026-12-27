# The taskbar

A bar all along an edge of the screen with a button for each window, instead of the dock. It is another way to draw what
`byo-launcher` knows anyway, so everything else is the same: the menu with all apps, folders, the order of apps that are kept
there, and dropping files. People choose it with “Style” in Settings › Dock and Menu Bar.

From its start to its end, it has:

- the button for all apps, which opens the same menu as in the dock
- the apps that are kept in the dock, as small icons
- a button for each window. All are equally long, and get shorter if there are many. A click shows a window, or minimizes the active
  one, and the middle button closes it. They can be dragged, and new ones come after those of the same app.
- folders, and a button that shows the desktop

If there isn't enough space, windows of an app share a button, those of the app with the most windows first. If there still isn't, there
are arrows at both ends, and one can scroll there. The tray and the clock stay in the menu bar.

At the left or right, it is a column 176 pixels wide, where a row has several icons. It can also be at the top, below the menu bar.

## Settings

In the domain `dock`:

| Key | |
|---|---|
| `style` | `auto` (the theme decides, which is the dock without one), `dock` or `taskbar` |
| `position` | `bottom`, `left`, `right`, or `top`, where a dock is at the bottom instead |
| `autohide` | also for the taskbar |
| `taskbar-pinned` | whether the apps that are kept in the dock are there, too |
| `taskbar-group` | when windows of an app share a button: `auto` (if there isn't enough space), `always` or `never` |
| `previews` | small pictures of windows, for both |

Themes say with `dock-look` which one it is for those who haven't chosen, and with `taskbar-height` how high it is. What it looks like
are [skins](../../assets/themes/THEMES.md).

## Previews

If the pointer is at an app in the dock or at a button in the taskbar for 400 ms, there are small live pictures of its windows. A click
shows one, and there is a button to close it. At the next app, they are there at once. Anything that someone presses closes them.

The compositor draws them, as [`$view(id)`](../../system/compositor/LAYERS.md#pictures-of-views). While they are open, `dock-place`
objects have the flag `draws`, so windows that are minimized go on being drawn. That needs the profile `previews` in the
[firewall](../../system/orchestrator/FIREWALL.md).

## Where it is in the code

`taskbar.rs` calculates where everything is, as windows need to know where they go when they are minimized. `preview.rs` knows when
pictures come and go. The rest is what the dock has, too.
