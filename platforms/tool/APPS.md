# What an app says about itself

Each app has an `app.toml` in its folder. It is the only place for its name, what it opens, and what it needs. The `.desktop` files next to them are
made from it by `byo-native entries`, and a test fails if they aren't the same. Don't change those by hand.

```toml
id = "org.byo.Notes"
program = "byo-notes"          # also the name of its crate and its entry
name = "Notes"
generic-name = "Notes"
comment = "Write and organize notes"
keywords = ["note", "text"]
categories = ["Office", "Utility"]
icon = "org.byo.Notes"
accent = "#b77904"
arguments = "%U"               # what it takes, as in `Exec`
types = ["text/markdown"]
schemes = ["byo-notes"]
shares = ["text/plain"]
continues = ["org.byo.Notes.note"]

services = ["files", "share"]
needs = ["own-files"]

[[action]]
name = "settings"
label = "Settings…"
arguments = "--settings"
```

| Key | In the entry | |
|---|---|---|
| `id` | `StartupWMClass` | |
| `own-icon`, `accent` | `X-BYO-Icon`, `X-BYO-Accent` | |
| `types`, `schemes` | `MimeType` | Schemes without `x-scheme-handler/` |
| `shares`, `continues` | `X-BYO-Share`, `X-BYO-Continue` | |
| `background` | `X-BYO-Background` | Minutes, see [`BACKGROUND.md`](../../services/background/BACKGROUND.md) |
| `hidden` | `NoDisplay` | |
| `action` | `Actions` | With `program` if it isn't that of the app |
| `entry = false` | | It has no entry. |
| `part-of = "desktop"` | | It is a part of our desktop, such as the dock, and isn't there on its own. |
| `services`, `needs`, `reasons`, `data` | | See below |

What the other keys mean is in [`APPS.md`](../../services/apps/APPS.md).

## Services

`services` are the daemons that it needs, by their names in [`system.toml`](../../system/orchestrator/config/system.toml). Those that every app has, and those that other
services need, come by themselves, see [`platforms.toml`](../platforms.toml).

An app needs a service if it makes objects of its types, observes its objects, or asks it for something. `byo-native check` finds types that an app makes directly and
that a daemon claims. It can't find what helpers of the kit make, such as `byo_kit::share` or `byo_kit::spelling`, or requests, so think of those yourself. If a service is missing, nothing
crashes: what it would have drawn isn't there, and requests get `error=unhandled`.

A platform can be `without` some of them, such as `webview` outside Linux and macOS. An app has to work without the answer of those, as Help does.

`clipboard` isn't one that every app has. Copying works without it. It only keeps what was copied, and would write to the same history as the desktop.

## Needs

`needs` is what a platform has to allow. All words for that are in [`platforms.toml`](../platforms.toml), and each platform says for each of them that it `provides` it, or why it `lacks` it.
An app is only there if nothing is missing:

```sh
byo-native apps ios
```

Only say what the app is useless without. If one thing in it doesn't work somewhere, that isn't a need. What a service makes use of if it can, such as `places` of the web, is in
`[uses]` of `platforms.toml`, so an app with a map gets the permission for that on Android without saying anything.

On Android, needs also become permissions of the app, and `types`, `schemes` and `shares` what it can be chosen for (`text/uri-list` is `text/plain` there, as links have no type of
their own). `icon` becomes an adaptive one with `accent`, or a color of the picture, behind it, and the `-symbolic` one is for icons in one color.

People are asked for the camera and the microphone by the platform. `reasons` says what the app wants them for: `reasons = { microphone = "To record sound" }`.

`data` is for files that only this app looks for, such as the cards of Solitaire, as they are called in [`platforms.toml`](../platforms.toml).
