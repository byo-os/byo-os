# D-Bus

Programs for Linux tell the desktop about notifications, tray icons and what is playing over
D-Bus. `byo-dbus` turns that into the objects of [`DESKTOP.md`](../DESKTOP.md), and what
people do with these into calls. It is an ordinary client of the orchestrator, which knows
nothing about D-Bus. Programs for BYO/OS don't need it.

```
app ── D-Bus ── byo-dbus ── +notification … ──> orchestrator ──> panel
                         <── !activate …    ──              <──
```

It is no bus itself: it connects to that of the session, which `byo-session` starts if there
is none. Without one, it ends, and everything else goes on. If another program already does
one of these things, it leaves it to that one.

| On D-Bus                         | Objects                    |                             |
|----------------------------------|----------------------------|-----------------------------|
| `org.freedesktop.Notifications`  | `notification`, `action`   | `src/notifications.rs`      |
| `org.kde.StatusNotifierWatcher`  | `tray-item`                | `src/tray.rs`               |
| `com.canonical.dbusmenu`         | `menu`, `menu-item`        | `src/menu.rs`               |
| `org.mpris.MediaPlayer2.*`       | `media-player`             | `src/players.rs`            |
| `org.freedesktop.impl.portal.Settings` | `appearance`, which it observes | `src/settings.rs`  |
| `org.freedesktop.impl.portal.FileChooser` | `file-dialog` | `src/files.rs`       |

- Apps ask `xdg-desktop-portal` for the settings, which asks `byo-dbus`, as `byo.portal` and
  `system/boot/byo-portals.conf` say.
- Icons are looked up in the usual themes and sent as images. Those with a single color are
  gray, which can be seen on light and dark.
- Markup in notifications is removed, as the body is plain text.
- Menus are only read when someone opens them.

## What is missing

- Portals for links, printing and so on are those of `xdg-desktop-portal-gtk`.
- File dialogs aren't tied to the window that opened them, and don't show the extra `choices`
  that a few apps have.
- Menu bars of windows, `com.canonical.AppMenu.Registrar`
- Very old tray icons of X11 apps, with XEmbed
- Sounds, links and inline replies in notifications
- Icons of menu items, and pictures of songs that are on the web
