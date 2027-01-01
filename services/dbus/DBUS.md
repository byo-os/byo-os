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
| `com.canonical.AppMenu.Registrar`, `org.gtk.Menus` | `menu` with a `window` | `src/windows.rs`, `src/gtk.rs` |
| `org.gtk.Actions`                | `app-actions`              | `src/gtk.rs`                |
| `org.freedesktop.Application`    | `app-bus`                  | `src/apps.rs`               |
| `org.mpris.MediaPlayer2.*`       | `media-player`             | `src/players.rs`            |
| `org.kde.JobViewServerV2`, `com.canonical.Unity.LauncherEntry` | `task`, and `app-badge` for its `count` | `src/jobs.rs`  |
| `org.freedesktop.impl.portal.Settings` | `appearance`, which it observes | `src/settings.rs`  |
| `org.freedesktop.impl.portal.FileChooser` | `file-dialog` | `src/files.rs`       |
| `org.freedesktop.secrets`        | requests to `vaults`       | `src/secrets.rs`            |

`byo-install-package` (`src/install.rs`) is a program of its own, which has PackageKit [install something](../COMPONENTS.md#packages-on-linux).

- Apps ask `xdg-desktop-portal` for the settings, which asks `byo-dbus`, as `byo.portal` and
  `system/boot/byo-portals.conf` say.
- Icons are looked up in the usual themes and sent as images. Those with a single color are
  gray, which can be seen on light and dark.
- Markup in notifications is removed, as the body is plain text.
- Menus of tray icons are only read when someone opens them.

## Menu bars

`byo-wayland` has an object for each window that says which program it is from, and where it has
its menus, if the app says so (`gtk_shell1`, `org_kde_kwin_appmenu`, or properties in X11):

```
+window-bus w3-bus window=w3 pid=1234 service=:1.7 menu-bar=/MenuBar/1
+window-bus w4-bus window=w4 pid=1240 service=:1.8 gtk-menu-bar=/org/x/menus/menubar
  gtk-app=/org/x gtk-window=/org/x/window/1
```

`byo-dbus` makes a [menu bar](../DESKTOP.md#menu-bars) of what it finds there. Older versions of
Qt only tell the registrar, with a number that nobody else knows on Wayland. The program is the
same then, and if it has several windows, their order.

Apps say which window a file dialog is for with a handle that they got from `xdg-foreign`. It is in
`handles` there, and the dialog is a [sheet](../windows/WINDOWS.md#sheets) of that window.

Apps with GTK say what they can do even if they have no menu bar. Others can use that, such as
`byo-menus`:

```
+app-actions b4-actions window=w4 names="app.quit win.save" disabled=win.undo checked=win.wrap
!activate-action 0 b4-actions name=win.save
```

`checked` has `win.sort::name` for an action with several values, which are the `target` of
`!activate-action`. Without `window` or `app-id`, but with `for`, such an object is about [what has the
focus](../DESKTOP.md#edit-and-window).

## Passwords

Browsers, mail programs, Git and so on keep passwords with the
[Secret Service](https://specifications.freedesktop.org/secret-service/latest/), such as with
`secret-tool`. They end up in the first file of [`byo-passwords`](../passwords/PASSWORDS.md), in the group
`Apps`, and these programs only get to see what is there. Attributes are fields of the entry.

While the file is locked, nobody knows whether it has what a program looks for, so the answer is an item that
is locked. If the program wants it, `byo-passwords` asks for the password and says which program it is for.
If another program already has the name, such as `gnome-keyring`, it stays with that.

## What is missing

- Portals for links, printing and so on are those of `xdg-desktop-portal-gtk`.
- File dialogs don't show the extra `choices` that a few apps have.
- Very old tray icons of X11 apps, with XEmbed
- Sounds, links and inline replies in notifications
- Icons of menu items, and pictures of songs that are on the web

## Apps that run

Apps with `DBusActivatable=true` in their `.desktop` file can be told to open something instead of
being started again. [`byo-apps`](../apps/APPS.md#one-app-however-many-processes) asks for it:

```
+app-bus apps
?tell-app 0 dbus:apps name=org.gnome.TextEditor urls="file:///home/ana/a.txt"
?tell-app 1 dbus:apps name=org.gnome.TextEditor action=new-window
.tell-app 1 error=not-running
```

With neither, the app is only activated. It is never started from here.

`token` is the one that [its window should have](../windows/WINDOWS.md#tokens). The app gets it as `activation-token` and `desktop-startup-id`, as
it does with `ActivationToken` before `ActionInvoked` of a notification.
