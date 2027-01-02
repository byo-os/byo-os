# Menus for every app

`byo-menus` adds to the [menu bar](../DESKTOP.md#menu-bars) what apps don't have themselves:

- A menu with the name of the app: a window about it with its [credits](../../apps/licenses/LICENSES.md), what its `.desktop` file offers, hiding it, and quitting
- [Edit](../DESKTOP.md#edit-and-window), for what has the focus. Apps that weren't made for BYO/OS only have it if something there says
  what it can do, and if they have no menu with this name themselves
- [Window](../windows/WINDOWS.md#the-menu-window), with all of its windows. For a window on a phone, it only has what makes sense there. If there is a screen of the
  other kind, such as the monitor of a [docked phone](../DEVICES.md#handing-over), both have “Move to” with its name
- [Help](../../apps/help/HELP-APP.md), for apps that were made for BYO/OS, with the page about the app and what the app has in such a menu itself
- Edit, Help, and a Window with all windows, for the [desktop](../DESKTOP.md#menu-bars), while no window is active
- Menu bars that someone has written for apps that have none, or not the one that they want

Apps with menu bars of their own can [add items](../DESKTOP.md#edit-and-window) to the last two, or have others in the place of
those that are there. Those with GTK and Qt come from
[`byo-dbus`](../dbus/DBUS.md#menu-bars).

## Writing one

Put a file into `~/.config/byo-os/menus`, with the name of the app, such as
`org.gnome.TextEditor.toml`. It is used as soon as it is saved.

```toml
# Without this, it is the name of the file. `*` is anything.
app-id = ["org.gnome.TextEditor"]

# In the menu with the name of the app
app = [{ label = "Settings…", shortcut = "Ctrl+,", action = "app.preferences" }]

[[menu]]
label = "File"
items = [
  { label = "New Tab", shortcut = "Ctrl+T" },
  { label = "Save", shortcut = "Ctrl+S", action = "win.save" },
  { separator = true },
  { label = "More", items = [
    { label = "Show Folder", command = "xdg-open ~/Documents" },
    { label = "Close", window = "close" },
  ] },
]
```

An item does one of these:

| Key        | What happens                                                              |
|------------|---------------------------------------------------------------------------|
| `command`  | A command for the shell                                                   |
| `window`   | A message to the window, such as `close`, `minimize`, `toggle-maximize` or `fullscreen`. See [`WINDOWS.md`](../windows/WINDOWS.md) |
| `action`   | Something that the app says it can do, as many with GTK do. It is gray while it can't, and has a check mark while it is on. `win.sort::name` is an action with a value. If the app doesn't know it, the keys are used |
| `keys`     | These are pressed, as if someone did it                                   |
| `shortcut` | It is shown, and pressed if there is none of the others                   |

`replace = true` shows it even if the app has a menu bar of its own.

Which app it is, and what it can do, is in the objects `window-info` and `app-actions`. To see
them:

```
printf '\033_B #observe window-info,app-actions \033\\'
```

from any program that the orchestrator has started.

[`menus/`](menus) has those that come with BYO/OS, for some apps of GNOME and for browsers. They
are in `/usr/share/byo-os/menus`. One in `~/.config` counts more.

Their labels are in English, and are translated when they are shown, see `app-menus` in [`STRINGS.md`](../../libs/strings/STRINGS.md). Those in
`~/.config` are shown as someone has written them.
