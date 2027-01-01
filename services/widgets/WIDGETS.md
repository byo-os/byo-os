# Widgets

`byo-widgets` shows small pieces of other programs: widgets, icons of apps that change by themselves, and what tasks, notifications
and tray icons have of their own to show. Those programs say ahead of time what there is to see, and don't have to run for that.

```
+--------------------+  ?timeline   +-------------+  +view, +text …   +------------+
| byo-widgets        |------------->| provider    |                   | compositor |
| what, where, when  |<-------------| what is in  |                   |            |
+--------------------+  .timeline   +-------------+                   +------------+
   ^ +widget-board, +widget-view        ^ started when it is needed
   | panel, icons …                     | an app, a daemon, or a tiny program
```

- A **provider** is a program with widgets. It can be an app that runs, the same program with an option (`byo-notes --widgets`), or a
  program for only one widget. Several can share one program.
- A **timeline** is what a widget shows, with the time from which on it does. It can be for days.
- A **board** is a place with widgets, which people can add, move, resize and remove. There is one in Control Center now.

For now, widgets are in Control Center, on a computer and on a phone. Press “Edit Widgets” below them to change them.
The menu of a widget has its settings and sizes.

## The file

Each provider has a file in `~/.config/byo-os/widgets` or `/usr/share/byo-os/widgets`, so all widgets can be listed without starting
anything. Its name is that of the provider. Files are read again when they change. [Ours](widgets) are here.

```toml
command = "byo-notes --widgets"   # without one, its widgets only change while it runs anyway
app = "byo-notes"                 # the app may say what is in them, too

[[widget]]
id = "recent"                     # `notes.recent` for everyone else
name = "Recent Notes"
about = "The notes that you changed last."
icon = "sf:note.text fd:text-x-generic"
sizes = ["medium", "large"]       # the first one is what it begins with
settings = true                   # it has a dialog
live = true                       # the provider runs for as long as someone sees it

[[icon]]
app = "byo-agenda"                # the ID of the `application`
widget = "day-icon"
while-running = true              # only while the app runs. Otherwise always

[[badge]]
app = "byo-notes"                 # how much is new in it, see below
widget = "count"
```

`service` is like `app`, for a daemon in `system.toml`.

The names and what they are about are in English here. Ours are translated in `assets/locale/<language>/widgets.po`, where `byo-strings update` puts them. If someone
chooses another language, or another way to write times and numbers, all providers are asked again.

| Size | Cells of 4 columns | About, in px |
|---|---|---|
| `mini` | 2 × 1 | 142 × 65 |
| `small` | 2 × 2 | 142 × 142 |
| `medium` | 4 × 2 | 296 × 142 |
| `large` | 4 × 4 | 296 × 296 |

## The provider

It makes a `widget-provider` with the name of its file, and is asked:

```
→ +widget-provider provider name=lamps version=0
← ?timeline 0 provider kind=bedroom id=w3 size=small width=142 height=142 config="lamp=2"
→ .timeline 0 reload=1767268800 entries='
    +entry e0 at=1767225600 class="bg-linear-to-b from-[#2b3a67] to-[#101935]" {
      +text name content="Bedroom" class="text-sm text-white"
      +switch on checked=true action=toggle
    }
    +entry e1 at=1767261600 { +text name content="Good night" }'
← !press 0 provider kind=bedroom id=w3 config="lamp=2" action=toggle value=false seat=…
```

- `at` and `reload` are seconds since 1970. An entry stays until the next one. At `reload`, it is asked again, or after 30 minutes if it
  doesn't say. Nobody is asked more than once in 15 minutes for that, or once in a minute [if it may know](#who-sees-it) that it is seen.
- After `!press`, a new `version` of the provider, or a new process, all of its widgets are asked for again at once.
- It is started when something has to be asked, and ended about 20 seconds after the last. With `live`, or while it has a `task` or an open
  dialog, it stays. What was drawn last is kept, also after a restart.
- An app that runs can say that something is different, which its provider is then asked about, or send what there is itself:
  `+widget-content notes kind=notes.recent version=8`, or with `entries=…`.

In a language of your choice, this is all of a widget:

```python
#!/usr/bin/env python3
import re, sys, time

def say(text):
    sys.stdout.write(f"\x1b_B {text} \x1b\\")
    sys.stdout.flush()

say("+widget-provider provider name=hello version=0")
buffer = ""
while byte := sys.stdin.read(1):
    buffer += byte
    if not buffer.endswith("\x1b\\"):
        continue
    for seq in re.findall(r"\?timeline (\d+)", buffer):
        now = int(time.time())
        say(f".timeline {seq} reload={now + 3600} entries='"
            "+view all class=\"m-auto flex-col items-center\" {"
            "  +text hi content=Hello class=\"text-sm text-fg-muted\""
            "  +time now format=\"%H:%M\" class=\"text-3xl font-bold text-fg\" }'")
    for seq in re.findall(r"!ping (\d+)", buffer):
        say(f"!ack ping {seq}")
    buffer = ""
```

In Rust, `byo_kit::widgets` does all of it but drawing: implement `Provider`, and see [`clock.rs`](standard/src/clock.rs) or
[`moon.rs`](tiny/src/moon.rs). Tests of a provider can have what it draws looked at by `byo_widgets::check`.

### What can be in one

`view`, `text`, `icon`, `button`, `switch`, `checkbox`, `slider`, `progress-bar` and `thumbnail`, as everywhere else, and these, which
go on without the provider:

| Type | What it is |
|---|---|
| `time` | The time, with `format` as in `strftime` and `zone`. Or what is left `until` a time, or has gone by `since` one, with `style` `clock` (`4:59`) or `words` (`5 min`) |
| `dial` | Turns once in `period` seconds, such as the hand of a clock |
| `gauge` | Gets wider from `since` to `until`, in the class `bar` |
| `picture` | An `svg`, or a `png` in base64, `width` × `height` |
| `line` | Between two things |

Everything with `action` is told to the provider, with the `value` of a control or its own. `open` opens a file, an address, or with
`app:byo-notes` an app. `open` of the entry is for all of the widget.

Nothing else is possible. Widgets can't have objects of others, `$view(…)`, `$buf(…)`, input events or effects on what is behind them.

### How they look

More colorful than the rest of the desktop, but still calm:

- A soft gradient that says what it is about, such as the sky of the weather now. Without one, the theme has `skin-widget`.
- One thing is large, and two or three are small. Headings have a small symbol.
- Rings, bars and charts are thick and round. Nothing moves that doesn't stand for something.
- `text-fg` on the usual background. On a color of your own, say the color of the text as well.

[`look.rs`](standard/src/look.rs) has the pieces that ours share.

## Settings of a widget

With `settings = true`, a widget has “Edit “Clock”…” in its menu and a button while the board is edited. The provider gets `!settings provider kind=… id=…
config=…`, and makes any window that it wants, usually a dialog. It says what was chosen with
`+widget-settings settings widget=w3 config="lamp=2"`, and destroys it at the end. `config` is any text. Only the provider understands it. In
Rust, `Provider::settings` only draws what is in the dialog.

## Who sees it

When people look at something and where is nobody's business. So a provider isn't told. One that wants to draw the latest when someone
looks makes a `widget-watcher`:

```
+widget-watcher watcher
← !appear 0 provider kind=bedroom id=w3
← !disappear 1 provider kind=bedroom id=w3
```

Then `?timeline` also has `visible`, and is asked as soon as someone opens Control Center. For programs that aren't ours, people are
asked first, with the permission [`widget-visibility`](../../system/orchestrator/PERMISSIONS.md). They can change that in Settings. What
was allowed counts for that provider from then on, also while it doesn't run, until it starts without a `widget-watcher`.

## Icons of apps

With an `[[icon]]`, a provider also draws the icon of an app, with `size=icon`. It is 128 × 128, scaled to any size, and its `class` is the
background of the tile, which has the shape that people have chosen. This is how the clock has its hands.

With the class `p-0`, an `entry` reaches the edges, and is cut off at the round corners. Pictures that fill a widget or an icon need that.

If our icons have a picture for it already, an `entry` only says its `name`, and [`byo-icons`](../icons/ICONS.md#icons-that-look-like-those-of-apps) draws it
like the icon of any other app, in the theme and on the tile that people have chosen:

```
+entry e at=1798761600 name="sf:cloud.rain.fill fd:weather-showers" background="#3f5873" { … }
```

What is inside is for when there is no such picture. In Rust, that is `Timeline::icon` instead of `at`. Calendar and Weather do so.

`byo-widgets` has a `live-icon` for each, and [`byo-icons`](../icons/ICONS.md) shows it wherever someone has
`+icon name="app:byo-agenda"`: in the dock, the launcher, the switcher, lists and dialogs. Nobody else has to know. The timeline goes on if
the app doesn't run. An app that runs can have another one meanwhile:

```
+widget-content icon icon-of=byo-task-manager entries='…'
```

An app can only do that for itself. Settings > Appearance can turn all of them off, which is `live-icons` in the domain [`widgets`](../settings/SETTINGS.md).
There are icons for Calendar, Weather, Task Manager (while it runs), and the clocks of GNOME and KDE.

## Badges of apps

With a `[[badge]]`, a provider says how much is new in an app, so that its [badge](../apps/APPS.md#badges) is also right while the app is
closed. It gets `?timeline` with `size=badge`, and answers with entries that have nothing but a `badge`, also for later:

```
+entry a at=1798761600 badge=2 +entry b at=1798790400 badge=3
```

In Rust, that is `Timeline::badge`. It is asked again at `reload`, but not more often than every 15 minutes, and at once if its `version`
changes. An empty `badge`, or none at that time, is 0. As long as the app runs, what it says itself counts.

## Live activities

A [`task`](../DESKTOP.md#tasks) can draw itself. What isn't said is as always, so only give it what has something to show:

| Prop | Where it is |
|---|---|
| `ui` | Its row in the list of tasks. The buttons to pause and end it stay |
| `ui-leading`, `ui-trailing` | At both sides of a small black pill in the bar. If a screen has a [camera at its edge](../../system/compositor/SCREENS.md), it is around that, on phones and computers |
| `ui-minimal` | The same if two tasks share the pill |

```
+task tea title="Tea" state=running can=cancel
    ui='+text name content=Tea class="text-sm text-fg" +time left until=1767225900 style=clock class="text-2xl text-fg"'
    ui-leading='+icon i name="sf:timer" size=16 class="text-[#ff9a2e]"'
    ui-trailing='+time left until=1767225900 style=clock class="text-xs text-white"'
```

They can also have several entries. A press on something with `action` is `!press <seq> tea action=… value=… part=ui id=…`. In the pill,
all of it opens the list.

A `notification` can have a `ui` below its text, and a `tray-item` instead of its icon, up to 160 px wide. The same rules go for all of them.

## Showing them

Only those with the profile `widgets` may:

```
+widget-board widgets place=control-center
+widget-view v of=w:tea part=ui          part of an object
+widget-view v icon=byo-agenda size=48   the icon of an app
```

`dark` is for a part on something black. A new place for widgets is only another `widget-board` with a `place` of its own. It begins empty.

## Who may do what

Anyone can have widgets. But a provider only draws those of its own file: `byo-widgets` looks at the name that the orchestrator has given to
the process, which is `app-widget-<file>`, or `app-byo-widget-<file>` for ours. It is that which has [rules](../../system/orchestrator/src/firewall.toml),
so the calendar widget can read calendars, and the clock can't. Widgets of others ask people for what they want, as apps do.

## Where things are

| Where | What |
|---|---|
| `~/.config/byo-os/widgets/*.toml` | Providers of this person |
| `~/.local/share/byo-os/widgets.toml` | Which widgets there are, and their settings |
| `~/.cache/byo-os/widgets` | What was drawn last |
| [`standard`](standard) | Most of ours, in one program with a group for each file |
| [`tiny`](tiny) | Programs with one widget: Timer, Moon, Photo and Word of the Day |
