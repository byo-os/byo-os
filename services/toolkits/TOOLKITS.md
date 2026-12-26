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
| Wine | a visual style of Windows: a file with bitmaps, and what they are for | [`src/wine.rs`](src/wine.rs) |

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
  language. The outline and the faint shading of buttons are such things: `gtk.css`, `adwaita.css`, `style.cpp` and
  `wine.rs` have them, too.
- **Fonts, icons and emoji** are the same files.

## Buttons of windows

Apps with GTK draw their own title bars, so CSS could only make their buttons look similar to ours.
Instead, [`gtk/controls.c`](gtk/controls.c) is loaded into them. It hides their buttons, and tells
`byo-wayland` where they are, with
[`byo-window-controls-v1`](../wayland/protocols/byo-window-controls-v1.xml). That becomes `controls` of the
[`app-window`](../windows/WINDOWS.md), and the window daemon puts its own there.

- GTK 3 loads what is in `GTK_MODULES`, and GTK 4 looks for input methods in `GTK_PATH`. `byo-toolkits` says
  where these are: `/usr/lib/byo-os/gtk`, or `BYO_GTK_PATH` to try others.
- `gtk/build.sh <folder>` builds them, and `system/boot/install.sh` does that, if there is what it needs.
- Without it, in X11 or in a sandbox, apps have the buttons of the theme. They have the same dots and shapes,
  but don't move, and in GTK 3 there is no tray around them.

## When something changes

- GTK reads a theme again if its name changes. So there are `BYO-1` and `BYO-2` (and those with `-dark`) in
  `~/.local/share/themes`, which take turns.
- The plugins for Qt watch `$XDG_RUNTIME_DIR/byo-os/look.conf`.
- Apps with libadwaita follow dark and light while they run, but see another accent color only when
  they start again.

## Windows programs in Wine

`byo-toolkits` makes a visual style out of the one that comes with Wine, so that it has all parts.
Most of its bitmaps only get our colors. Buttons, check boxes, fields, scroll bars, sliders and so
on are drawn anew, for just the DPI that the prefix has, so nothing is ever scaled.

[`apply.exe`](wine/apply.c) then runs in the prefix and has Wine use it. It also sets:

- `AppsUseLightTheme` and `SystemUsesLightTheme`, which are what newer Windows programs ask for,
  directly or with functions such as `ShouldAppsUseDarkMode`, and the accent color
- the fonts for `Segoe UI` and `MS Shell Dlg`, which is that of old dialogs
- `LogPixels`: the DPI, from the scale of the screen and the size of text. `byo-wayland` says what it
  is in an `x11-display` object, since Wine doesn't ask X11 for it.
- `ShowCrashDialog` to 0, unless it is there already. People hear of crashes as for any other
  app then, and the [console](../apps/APPS.md#crashes) has where it was. Only programs for a console
  also get the backtrace there.

That happens for `~/.wine`, if there is one, when anything of it changes. Others have to be named:

```sh
byo-settings write wine prefixes -list "~/.wine" "/home/me/Games/prefix"
byo-settings write wine prefixes ""        # none, so Wine stays as it is
```

What Wine 9, which this was tried with, can't do:

- Programs that run already keep the colors of before, except for what they draw by themselves
  after `WM_SETTINGCHANGE`. New ones are right.
- It gives text on tabs no color if they have a theme, so it is black. While everything is dark, tabs
  have none, and are drawn the old way with our colors.
- Text of disabled items in menus has a white edge.
- There is one DPI for all of a prefix. Programs that don't know about DPI stay small.

`system/boot/install.sh` builds `apply.exe` if there is MinGW (`gcc-mingw-w64-x86-64`).

### Icons in Wine

If the icons of Nudge for Wine are installed (`byo-os/wine-icons` in a folder for data, from
[`fetch.sh`](../../assets/nudge/fetch.sh)), folders, drives, the desktop, file dialogs, the control panel and so on have those.
To keep the ones of Wine, or to get them back:

```sh
byo-settings write wine icons -bool false
```

A prefix has a copy of each program and library of Wine. Wine runs its own ones, in `/usr/lib/wine` or so, and
the copies are for those who read them as files. That is also how the shell gets icons, such as `shell32.dll,-4` for a
folder. So [`icons.rs`](src/icons.rs) changes the copies in the prefixes that the theme is for:

- [`pe.rs`](src/pe.rs) adds a section with other icons and a copy of the old header at the end, and changes nothing else but the
  header. Without the section, the file is again exactly what it was. That happens if the setting is switched
  off, or a prefix isn't in `prefixes` anymore.
- It is only done while nothing runs in the prefix, which the lock of `wineserver` says. Otherwise it is tried
  again every 10 seconds. Wine in a sandbox of its own, such as Flatpak, has the lock where we can't see it.
- When Wine is updated, it writes new copies. They get our icons when the desktop starts, or its look changes. The version
  is in the section, so files that have the right one stay as they are.
- Libraries of Windows that someone has installed stay as they are, and so do links to files of Wine, as Proton makes them.
- `imageres.dll`, `moricons.dll` and `pifmgr.dll`, which Wine doesn't have, are added. They have nothing but icons.

What Wine takes from its own files in memory stays: the icons in message boxes and task dialogs, and those of printing
(`user32.dll`, `comctl32.dll` and `comdlg32.dll`), the page for files of an unknown type, and those in the title bars of Wine's own programs.
The key `Shell Icons` in the registry doesn't help, as Wine only uses it for the arrows of shortcuts and the like. Libraries
that are loaded from the prefix instead would no longer fit after the next update of Wine, and nothing would start. For these, Wine itself has to
be built with the icons, which `apply.py` in the same archive is for.

## What it says to others

```
+toolkit-theme theme gtk-theme=BYO-1-dark icon-theme=Nudge font="Inter 10.5"
  monospace-font="Geist Mono 10.5" window-buttons="close,minimize,maximize:"
  cursor-theme=BYO-pointers cursor-size=24
```

[`byo-dbus`](../dbus/DBUS.md) tells it to Wayland apps, with the Settings portal, and
[`byo-wayland`](../wayland/WAYLAND.md) to X11 apps, with XSETTINGS. GTK only asks the portal with
`GTK_USE_PORTAL=1` (GTK 3) or `GDK_DEBUG=portals` (GTK 4), which are set if there is one. Then it
uses our dialogs for files, too. The portal must have no other backend for settings than ours, see
[`byo-portals.conf`](../../system/boot/byo-portals.conf). Qt gets `QT_QPA_PLATFORMTHEME=byo`.
Our plugin for Qt uses the portal for file dialogs, too, and tells Wayland which dialogs are modal, which Qt itself only
does since 6.8. So they are [sheets](../windows/WINDOWS.md#sheets).
All of that is in an `environment` object, so this needs the rule `allow set *`.

## Mouse pointers

Wayland apps usually only say which one they want, and the compositor draws it. GTK 3, older Qt and
X11 apps draw them themselves, from the theme `BYO-pointers`, which this writes to
`~/.local/share/icons` with the same shapes (from `libs/pointers`). They get it with `XCURSOR_THEME`,
`XCURSOR_SIZE` (if they aren't as large as usual), the portal and XSETTINGS. If the color changes, those that run already keep the old one.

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
with. With those of Wayland (`libwayland-dev` and `wayland-protocols`), dialogs belong to their windows there.
`system/boot/install.sh` does it for each Qt that has them. Without the plugins, Qt apps look
like they do anywhere else.
