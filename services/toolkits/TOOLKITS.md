# Apps with GTK and Qt

They draw their controls themselves, in their own process, so nobody can draw a button for them.
D-Bus only tells them *preferences*, such as dark or light. What a button looks like comes from
elsewhere:

| Toolkit | Where controls come from | What there is here |
|---|---|---|
| GTK 3 and 4 | a theme: CSS files that the app reads | [`src/gtk.css`](src/gtk.css) |
| libadwaita | its own CSS. It ignores themes, but reads `~/.config/gtk-4.0/gtk.css` | [`src/adwaita.css`](src/adwaita.css) |
| Qt 5 and 6 | a style: a plugin in C++ that is loaded into the app | [`qt/style.cpp`](qt/style.cpp) |
| Qt, for colors, fonts and icons | a platform theme, also a plugin | [`qt/theme.cpp`](qt/theme.cpp) |

Asking the controls daemon to draw each control isn't an option. A window can have hundreds, and
the app has to know their size and draw them, with text of its own on top, before the next frame.
What is the same instead is what they are made of:

- **Colors, corners, sizes, paddings and fonts** come from the compositor. It has two
  [`theme`](../../system/compositor/THEME.md#for-those-who-draw-by-themselves) objects with all of
  them, as they are right now. Our controls use them as classes such as `bg-control`,
  `rounded-control`, `h-control` and `px-control`, and `byo-toolkits` writes them into the files for GTK and Qt.
  So whoever changes one of them has to do it only in
  [`theme.rs`](../../system/compositor/src/style/theme.rs).
- **What a control is made of**, such as a check mark in a box, is written down once in each
  language. If a control gets a gradient, or a shadow, `gtk.css` and `style.cpp` need it, too.
- **Fonts, icons and emoji** are the same files.

## When something changes

- GTK reads a theme again if its name changes. So there are `BYO-1` and `BYO-2` (and those with `-dark`) in
  `~/.local/share/themes`, which take turns.
- The plugins for Qt watch `$XDG_RUNTIME_DIR/byo-os/look.conf`.
- Apps with libadwaita follow dark and light while they run, but see another accent color only when
  they start again.

## What it says to others

```
+toolkit-theme theme gtk-theme=BYO-1-dark icon-theme=Nudge font="Inter 10.5"
  monospace-font="Geist Mono 10.5" window-buttons="close,minimize,maximize:"
```

[`byo-dbus`](../dbus/DBUS.md) tells it to Wayland apps, with the Settings portal, and
[`byo-wayland`](../wayland/WAYLAND.md) to X11 apps, with XSETTINGS. GTK only asks the portal with
`GTK_USE_PORTAL=1` (GTK 3) or `GDK_DEBUG=portals` (GTK 4), which are set if there is one. Then it
uses our dialogs for files, too. The portal must have no other backend for settings than ours, see
[`byo-portals.conf`](../../system/boot/byo-portals.conf). Qt gets `QT_QPA_PLATFORMTHEME=byo`.
All of that is in an `environment` object, so this needs `can-start`.

## Your own

If `~/.config/gtk-4.0/gtk.css` has something else in it, it stays as it is. To have the colors
as well, add `@import url("../byo-os/libadwaita.css");` as its first line. Apps that are started
with another `GTK_THEME` or `QT_STYLE_OVERRIDE` use that.

## Building the plugins

```sh
cmake -S services/toolkits/qt -B build -DQT=6 && cmake --build build && cmake --install build
```

It needs the headers of Qt, including the private ones (`qt6-base-dev` and `qt6-base-private-dev`,
or `qtbase5-dev` and `qtbase5-private-dev`), and works only with the version of Qt that it was built
with. `system/boot/install.sh` does it for each Qt that has them. Without the plugins, Qt apps look
like they do anywhere else.
