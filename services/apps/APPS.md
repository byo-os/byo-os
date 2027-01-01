# Apps

`byo-apps` knows which apps are installed, and starts them. It reads the same files as other
desktops: `*.desktop` in the `applications` folders of `XDG_DATA_HOME` and `XDG_DATA_DIRS`. If
something is installed, the objects change.

```
+application org_gnome_Calculator name="Calculator" icon=app:org_gnome_Calculator categories="GNOME Utility"
  app-id=org.gnome.Calculator {
  +action org_gnome_Calculator_new name=new label="New window"
}
```

| Prop           | Meaning                                                                  |
|----------------|--------------------------------------------------------------------------|
| `name`, `generic-name`, `comment` | For people, in their language: "Firefox", "Web browser" and "Browse the web" |
| `icon`         | A name for an [`icon`](../icons/ICONS.md#apps) object. It is never a picture |
| `keywords`, `categories` | To find it, with spaces between them                            |
| `types`        | The MIME types that it can open, and `x-scheme-handler/https` for links  |
| `app-id`       | What its [windows](../windows/WINDOWS.md) have as theirs                 |
| `accent`       | Its [accent color](#accent-colors), as `#rrggbb`                         |
| `native`       | A flag: it was made for BYO/OS                                           |
| `web`          | A flag: it was made from a [website](../../apps/browser/BROWSER.md#websites-as-apps) |
| `badge`        | What is [new in it](#badges): a number, or nothing if it doesn't say how many |
| `counts`       | A flag: it has a badge at times, so people can turn it off               |
| `background`   | After how many minutes it wants to do something [in the background](../background/BACKGROUND.md) again |
| `starting`     | A flag: it was started, but has nothing to show yet                      |
| `running`      | A flag: it runs, with or without windows                                 |
| `console`      | A flag: what it writes [can be shown](#consoles)                         |
| `windows`      | Windows without its `app-id`, which processes of it have, such as in Wine |
| `shares`       | The MIME types that people can [share](../share/SHARE.md) with it        |
| `continues`    | What of [other devices](../together/TOGETHER.md#continuing-on-another-device) it can go on with |
| `hidden`       | A flag: launchers shouldn't show it. It can open something, though       |

## Starting one

```
?launch 0 apps:org_gnome_Calculator
.launch 0 process=orchestrator:app-org_gnome_Calculator app=apps:org_gnome_Calculator
?launch 1 apps:gimp paths="/home/ana/a.png\n/home/ana/b.png"
?launch 2 apps:org_gnome_Calculator action=new
```

`paths` has one per line, and `url` is for something else than a file. The answer has an `error`
if it doesn't work.

## Accent colors

An app can have an accent color of its own, so that people can tell its windows from others. A line in its `.desktop` file is enough:

```
X-BYO-Accent=#b4570b
```

`byo-windows` gives it to all windows of the app and their sheets, and `byo-popups` to its menus. A window can want another one with
`accent`, and so can any view, see [`THEME.md`](../../system/compositor/THEME.md#accent-colors-of-apps). It only counts while people have
chosen no accent color, and only in some themes, or with “App accent colors” in the settings. A theme that has some of its own takes the most similar one, so the hue is what matters. Text on it has to be readable: it is
white, unless the color is light.

## One app, however many processes

To people, an app is one thing: one icon in the dock, and one "Quit". So `?launch` for one that
runs already only shows it. What happens if it should do more, such as open a file, depends on
the app:

| The app                                  | If it runs already                                    |
|------------------------------------------|-------------------------------------------------------|
| Has an [`app`](#an-app-that-runs-only-once) object | Gets an event. There is never a second process |
| Has `DBusActivatable=true`, as most with GTK do | Is told on D-Bus, by [`byo-dbus`](../dbus/DBUS.md#apps-that-run) |
| Any other                                | Is started again                                      |

Many of the last kind tell the first process and end, and `byo-apps` brings that one to the front
then. If there really are two, their windows still belong to the same `application`.

With `new`, there should be another window: `?launch 3 apps:gimp new`.

```
?quit 0 apps:gimp
?quit 1 apps:gimp force
?quit 2 apps:opener window=wayland:w3
```

`?quit` ends an app, with all processes that it has. Apps get `!quit` if they have an `app` object,
and their windows get `!close` otherwise, so that they can ask whether to save something. `force`
doesn't ask. With `window`, it is for whatever that window belongs to, even if it isn't installed.

## An app that runs only once

An app that was made for BYO/OS says which it is, and gets events then:

```
+app main app-id=org.notes
```

| Event                                 | Meaning                                                   |
|---------------------------------------|-----------------------------------------------------------|
| `!activate 0 main`                    | Someone wants to see it: open a window if there is none   |
| `!open 0 main paths="…" url=…`        | Open these, with one path per line                        |
| `!action 0 main name=new`             | One of the actions in its `.desktop` file                 |
| `!share 0 main text=… url=… paths="…" title=… to=…` | Someone [shares](../share/SHARE.md#apps-that-take-something) this with it. Only what is there is in it |
| `!continue 0 main type=… state=… url=… title=…` | Go on with something from [another device](../together/TOGETHER.md#continuing-on-another-device). `handled=false` if that isn’t possible |
| `!run 0 main command=… folder=…`      | Only for `byo-terminal`: run this in a new window         |
| `!quit 0 main`                        | End, or ask first if something isn't saved                |

All have a `seat` if a person did it, and a [`token`](../windows/WINDOWS.md#tokens), which the next window that the app makes for it
should have. Apps in Rust that use `byo_kit` do nothing for that. With `handled=false` for `!activate`, its window in front
comes to the front, which is all that most need if they have one.

### Badges

An app can say how much is new in it, such as mail that nobody has read:

```
@app main badge=3
@app main badge
@app main ~badge
```

The dock and taskbar show the number at its icon, up to “99+”, or a dot if there is none. `badge=0` is the same as no badge. Other words
aren't shown. It is gone when the app ends, unless what it counts is still true then, as with articles that nobody has read:

```
@app main badge=3 badge-stays
```

Say both together, as what stayed from the last time is shown until then. It is in `~/.local/state/byo-os/badges`.

What changes while the app is closed has to come from somebody who knows it then:

- **A service** has an `app-badge`, and changes it at any time. `byo-mail`, `byo-messages` and `byo-calendar` do so for Mail, Chat and
  Reminders. In Rust, that is `byo_kit::apps::Badge`. It can be for any app, so it needs the rule `allow make app-badge`.

  ```
  +app-badge badge for=byo-mailbox count=3
  ```
- **A provider of widgets** is asked now and then, and can say ahead of time what comes later, without a service. Anyone can have one. See
  [`WIDGETS.md`](../widgets/WIDGETS.md#badges-of-apps).
- **The app itself** can be woken now and then, without a window, and say it then. See [`BACKGROUND.md`](../background/BACKGROUND.md). Reader and
  Podcasts do that.
- **Programs that use D-Bus** have `count` and `count-visible` of `com.canonical.Unity.LauncherEntry`, while they run.

What the app says while it runs counts first, then the largest of these, then what stayed.

Badges have nothing to do with notifications: an app can have one without the other, and closing a notification changes no badge.

People can turn off all badges, or those of single apps, in Settings > Notifications: `badges` and the list `without-badge`, with IDs of
`application` objects, in the domain `apps`. Apps aren't told. An `application` has the flag `counts` if there is something to turn off.

An app decides itself when it ends. `byo-explorer` goes on without windows, so that the next one is
there at once, and the dock still shows that it runs. `byo-preferences` ends with its last window.
What someone wants while it is still starting is kept until it has its `app` object.

Without that object, it is treated like any other app. The one who starts it has to be `byo-apps`:
a program that someone runs by its path is a second one.

## Consoles

As on Windows, each program that `byo-apps` has started has a console, which is only shown if someone
wants it. An `application` with the flag `console` has one now:

```
?console 0 apps:gimp
?console 1 apps:opener window=wayland:w3
```

This shows it in a window of `byo-terminal`, or hides it if it is there. With `window`, it is that of
the process which has this window, by its `pid`, for apps that have several. While it is shown,
there is a `console` object with the `process` and the `app`. "Console" in the menu of the app, and
in the dock, does this.

The program doesn't notice either. If it ends by itself, its console goes away, and stays if it
crashed. How it works is in [`SESSION.md`](../../system/orchestrator/SESSION.md#consoles).

### Crashes

If an app crashes, a notification says so, with "Reopen", and "Show Details" for its console, which
has what it wrote last, how it ended, and where it crashed, if `systemd-coredump` is there. If it
had nothing to show yet, it says that the app couldn't be opened. Many programs have an exit status
other than 0 without meaning anything by it, so that only counts then. It says nothing about those
that someone has ended, also with `kill`.

If it is one of our own, there is “Report…” instead of “Show Details”. That opens [`byo-feedback`](../../apps/feedback/FEEDBACK.md)
with `byo-feedback:crash19?app=byo-notes`. A part of the desktop that has crashed is told about in the same way, with “Report…” only, as it
starts again by itself, and not more often than every ten minutes.

Wine writes where a program has crashed to its console. `wine start` gets `/wait`, as nobody would
hear of the crash otherwise.

Whoever wants to do more about crashes can observe the
[`crash` objects](../../system/orchestrator/SESSION.md#consoles) of the orchestrator.

Programs for Windows that say in their file that they are for a console are started in a terminal at
once, as those with `Terminal=true` are.

## Opening something

If it doesn't matter with which app:

```
?open 0 apps:opener paths="/home/ana/a.png"
?open 1 apps:opener url="https://example.com"
.open 1 process=orchestrator:app-firefox app=apps:firefox
```

With `from="x y width height"`, which `?launch` has, too, its window [comes out of the icon](../windows/WINDOWS.md#where-windows-come-from)
that is there on the screen. The app isn't told about that, but gets a `token` which its window has to have. If it is started, that is in
`BYO_TOKEN`, or in `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID` if it isn't `native`. A `token` in `?launch` or `?open` doesn't count.

With several screens, both can have `screen=<id>`, the one where someone has asked for it. The window daemon hears about both:

```
?launch 4 apps:org_byo_Notes from="100 700 64 64" screen=compositor:dp-2
.opens windows:manager app=apps:org_byo_Notes from="100 700 64 64" screen=compositor:dp-2 token=9f2c51d07be3a846
```

If the app only has windows on another [kind of device](../DEVICES.md), such as on a phone while someone uses the dock of a monitor, and it isn't told to
do anything else, it gets a new window if it has an action for that (`new-window`, or one that is called “New Window”). Otherwise, its window is
brought over, with `.to-screen`.

The answer is `error=no-app` if there is none for it. Those that there are, the best first, are
for menus such as "Open with":

```
?apps 0 apps:opener paths="/home/ana/a.png"
.apps 0 type=image/png apps="apps:imv apps:gimp"
?set-default 0 apps:opener type=image/png app=apps:gimp
```

Which one is the best is in `mimeapps.list`, as with other desktops, so apps agree on it. If nobody has chosen one, our own
[`mimeapps.list`](src/mimeapps.list) says which of our apps it is, such as Viewer for pictures, and not Paint.

Programs that know nothing of this use `xdg-open`. In our sessions, that is `byo-open`, which asks
the `opener` over the [socket](../../system/orchestrator/SESSION.md#attaching). `open` is the same.
It is in `/usr/lib/byo-os/bin`, which only our sessions have in their `PATH`, and gives everything
to the next `xdg-open` elsewhere.

## Installing an app for BYO/OS

Its file needs `X-BYO-Protocol=true`. Everything else is started with nothing on stdin, and is
expected to be a Wayland or X11 app.

```ini
[Desktop Entry]
Type=Application
Name=Notes
Icon=accessories-text-editor
Exec=byo-notes %f
MimeType=text/plain;
X-BYO-Protocol=true
```

With `X-BYO-Share=text/plain;text/uri-list;image/*`, people can share that with it, and it gets `!share`. If it
doesn't run, it is started, and gets it as soon as it has its `app` object. Only
[`byo-share`](../share/SHARE.md) may ask us for that, with `?share`.

With `X-BYO-Continue=org.notes.note`, it gets `!continue` in the same way, if someone goes on with an `activity` of that type from another device. Only
[`byo-together`](../together/TOGETHER.md) may ask us for that, with `?continue`.

With `X-BYO-Background=30`, it is started with `--background` about every 30 minutes while it is closed, to look for news. See
[`BACKGROUND.md`](../background/BACKGROUND.md). Only `byo-background` may ask us for that, with `?wake apps:<id> seconds=120`, which is
answered when the app has ended.

`X-BYO-Web=true` says that it was made from a website. It is only used to open something if there is no other app for that, or someone has
chosen it.

`X-BYO-Icon` is an icon that counts more than `Icon` here, if it is there, by a name as in
[`ICONS.md`](../icons/ICONS.md), such as `sf:globe.fill`, or
`emoji:🌎+🕸` for an emoji of Nudge around another. `emoji:here` is the globe with the time zone of
the computer. An emoji isn't used if people have chosen an icon theme that has the `Icon` itself.
`X-BYO-Icon-Background=#0b3b66` is the color behind it if people have icons on [tiles](../icons/ICONS.md#shapes).

### Entries that send a message

Something that isn't a program can be among the apps, too. With `X-BYO-Window-Manager`, `Exec` isn't
needed, and nothing is started. The window daemon gets that
[message](../windows/WINDOWS.md#all-windows-at-once) instead:

```ini
[Desktop Entry]
Type=Application
Name=Show Desktop
Icon=user-desktop
X-BYO-Window-Manager=show-desktop
OnlyShowIn=BYO;
```

It never runs or has windows, so there is no dot in the dock and no menu bar, and the active window stays
active. People can keep it in the dock, where another click goes back. The answer to `?launch` has no
`process` in it. “All Windows” and “Show Desktop” in `apps/launcher/entries` are made like this.

With `Terminal=true`, it runs in a window of `byo-terminal`, or in `$TERMINAL` if someone wants
another.

`byo-apps` needs `profile = "launcher"` in `system.toml`, see
[`SESSION.md`](../../system/orchestrator/SESSION.md).
