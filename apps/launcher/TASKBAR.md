# The taskbar

A bar all along an edge of the screen with a button for each window, instead of the dock. It is another way to draw what
`byo-launcher` knows anyway, so everything else is the same: the menu with all apps, folders, the order of apps that are kept
there, and dropping files. People choose it with “Style” in Settings › Desktop and Dock › Dock and Menu Bar.
On a phone, there is neither, but a [home screen](HOME.md).

From its start to its end, it has:

- the button for all apps, which opens the same menu as in the dock
- the apps that are kept in the dock, as small icons
- a button for each window. All are equally long, and get shorter if there are many. A click shows a window, or minimizes the active
  one (in the dock, the icon of the active app only brings all of its windows to the front), and the middle button closes it. They can be dragged, and new ones come after those of the same app.
- folders, and a button that shows the desktop

If there isn't enough space, windows of an app share a button, those of the app with the most windows first. If there still isn't, there
are arrows at both ends, and one can scroll there. The tray and the clock stay in the menu bar, unless the theme wants them at the
end of the taskbar (`panel-look=taskbar`). `byo-panel` puts them [there](../../services/DESKTOP.md#the-end-of-a-taskbar), and buttons end before them.
The menu bar isn't there then: menus are in the windows, and what one can do with the computer is behind the button at the bottom of the menu
with all apps.

At the left or right, it is a column 176 pixels wide, where a row has several icons. It can also be at the top, below the menu bar.

## Settings

In the domain `dock`:

| Key | |
|---|---|
| `style` | `auto` (the theme decides, which is the dock without one), `dock`, `taskbar` or `icons` |
| `position` | `auto` (what the theme says in `dock-side`, or the bottom), `bottom`, `left`, `right`, or `top`, where a dock is at the bottom instead |
| `autohide` | also for the taskbar |
| `taskbar-pinned` | whether the apps that are kept in the dock are there, too |
| `taskbar-group` | when windows of an app share a button: `auto` (if there isn't enough space), `always` or `never` |
| `previews` | small pictures of windows, for both |

Themes say with `dock-look` which one it is for those who haven't chosen, and with `taskbar-height` how high it is.
With `start-look=round`, the button for all apps is only its icon in a circle, except in a column, and with `start-look=logo`, it is
only the logo in its colors, which `assets/byo-logo.png` is. What it looks like
are [skins](../../assets/themes/THEMES.md).

## Icons on the desktop

With `icons`, there is neither a dock nor a taskbar. Windows that are minimized are icons with their title on the desktop, in rows
along the edge that `position` says, behind all other windows. The first one, “All Apps”, opens the menu with all apps. Two clicks open one,
one with a finger does, too, and the right button has a menu. An icon stays where it is while others go, and the next window that is minimized
gets a place that is free.

Windows can use all of the screen then, but `byo-desktop` leaves that space free of files, as `reserve` says with `icons=<pixels>`. Folders
and apps that are kept in the dock aren't there. The apps are still in the menu.

## The app on the phone

With a phone next to a monitor, the dock has the app that is in front on the phone at its end, before minimized windows, folders and
the trash. There is a line before it, and a small phone at the corner of its icon. Choosing it brings that window here, with
`.to-screen <window> to=<screen>`. The taskbar has it before the folders, and the icons on the desktop after the last one, where it opens
like the others. If the phone shows its home screen, there is none. See [`continuing.rs`](src/continuing.rs).

Without a phone, the same place has what someone does on another computer of theirs, a `continue-item` of [`byo-together`](../../services/together/TOGETHER.md).
Choosing it sends `!activate` to that.

Apps that only have windows on the phone aren't in the dock, unless they are kept there, and have no dot then.

## Previews

If the pointer is at an app in the dock or at a button in the taskbar for 400 ms, there are small live pictures of its windows. A click
shows one, and there is a button to close it. At the next app, they are there at once. Anything that someone presses closes them.

The compositor draws them, as [`$view(id)`](../../system/compositor/LAYERS.md#pictures-of-views). While they are open, `dock-place`
objects have the flag `draws`, so windows that are minimized go on being drawn. That needs the profile `previews` in the
[firewall](../../system/orchestrator/FIREWALL.md).

## Where it is in the code

`taskbar.rs` calculates where everything is, as windows need to know where they go when they are minimized. `preview.rs` knows when
pictures come and go. `icons.rs` has the icons on the desktop. The rest is what the dock has, too.
