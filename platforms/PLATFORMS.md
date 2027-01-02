# Apps on other platforms

Our apps can run on their own on Linux, macOS, Windows, iOS, Android and the web, without our desktop, and each of them in two looks:

- **the look of BYO/OS**, with all themes, as in our desktop, or
- **the look of the platform**, with its own buttons, menus, dialogs and windows.

There is one version of each app. It doesn't know where it runs, or in which look. If something in an app has to be different somewhere, that is a missing piece
in a daemon, and belongs there.

## How it works

Nothing takes the place of the orchestrator or the daemons. An app runs as in the desktop, with only those daemons that it needs:

```
app  <->  orchestrator  <->  controls, text, windows, popups, icons, …
                         <->  host: the engine of the compositor + what draws on this platform
```

A **host** is a compositor. It has two parts:

| | |
|---|---|
| the **engine** (`byo_compositor::engine`) | The tree, classes, skins, layout, transitions, scrolling, focus, keys and events. The same code in all hosts, and in our desktop. |
| the **backend** | Draws boxes, texts and pictures, and has windows and widgets. This is the only part that is written for a platform. |

So a click, Tab or a flexbox can't behave differently in one of them, and backends stay small. Our own backend, with Bevy and wgpu, works on all of these platforms. It is the first one
everywhere, and what others are compared with.

| Backend | Folder | With |
|---|---|---|
| Bevy | `system/compositor` | wgpu |
| GTK | `platforms/gtk` | GTK 4, GSK, Pango |
| Win32 | `platforms/win32` | Direct2D, DirectWrite, UxTheme, UI Automation |
| WinUI | `platforms/winui` | WinUI 3, with Direct2D and DirectWrite of the Win32 backend for what we draw, see [there](winui/README.md) |
| Apple | `platforms/apple` | SwiftUI, with AppKit and UIKit where that isn't enough |
| Qt | `platforms/qt` | Qt 6 |
| Compose | `platforms/android` | Jetpack Compose with Material 3, for Android |
| Web | `platforms/web` | HTML and CSS. It has no engine in it, as browsers do layout themselves, see [there](web/README.md). |

Effects such as relief and glass come later.

## The two looks

Daemons decide what a control looks like, so they decide about this, too. What a control *does* stays the same code: what is selected, which values are possible, what an app hears.

A host that has widgets of its platform says so with one object:

```
+native-widgets widgets types="button checkbox switch slider progress-bar select window"
```

Without it, nobody does anything else than before. A daemon that sees a type of its own there makes a `native` object where it would have made views:

```
+native save-root widget=button label="Save" variant=primary default
```

- Its props are all that the widget has to know, already worked out: whether it is checked, not what the app has said once. They are the same as those of the control where there are some.
- `class` is only for layout. The backend says how large a widget wants to be.
- What someone does with it comes back as an event for this object: `!press`, `!change value=…`, `!input value=…`, `!submit`, `!cancel`, `!select value=…`. The daemon handles it as if its own drawing had been
  pressed, and sends the new state. The backend never keeps a state of its own, except for text while someone types.
- What isn't in `types` is drawn by us. So a new backend can begin with only one widget, and nothing is ever missing.

`look=byo` in `appearance` has the daemons ignore `native-widgets`. If it changes, everything is drawn again while the app runs.

### What we draw next to them

Much is still drawn by us in the look of the platform, too, such as toolbars and lists, and has to fit. `platforms/<name>/look.toml` is a [theme](../assets/themes/THEMES.md) for that, which nobody
chooses: `byo-native` puts it into `share/byo-os/looks/platform.toml`, and `byo-settings` uses it if `native-widgets` has `theme=platform`, unless someone has chosen a theme. The host says in
the same object what the system has now, as people can change it, and that counts more than the file:

```
+native-widgets widgets types="…" color-scheme=light accent="#3584e4" theme=platform surface="#fafafa" fg="#323232" font=Cantarell font-size=14.75
```

`keys` is `mac` or `pc`, for `style` of `key-bindings`: whether shortcuts are with ⌘ or Ctrl.

So skins in these files only use colors by their names. A new platform should begin with one of these files, and with the colors of its system.

### Containers

Toolbars, sidebars and menus are those of the platform, see [`WIDGETS.md`](WIDGETS.md). Dialogs, tabs and lists aren’t yet: we draw them in both looks. Such widgets have others in them. Then the platform decides where these are. Each child of a `native` object is an *island*: the backend says how large it is, and the engine does the
layout in it. That is what `Host` is in Expo UI, the other way around. Outside of them, all layout is ours, with the same flexbox everywhere.

## Windows

`byo-windows` runs in two modes. In the desktop, it draws frames. With `--alone`, for a session with only one app, each `app-window` is a [`native-window`](../services/windows/WINDOWS.md#without-a-desktop). What is in `native-widgets` doesn't change that:

```
+native-window notes title="Notes" width=900 height=600 min-width=400 app-id=org.byo.Notes { … }
```

Each is a real window, and a [screen](../system/compositor/SCREENS.md) of its own for what is in it, so `w-full` and `absolute` are about the window. `!configure`, `!close` and `!focus` are as always. A window with `parent` and `modal` is
a dialog of the platform, or a sheet in its parent as in the desktop, if the backend can't have one.

## Dialogs

What is at the bottom right on one platform is at the top on another. So apps say what a button is for, and not where it goes:

```
+dialog new-folder title="New Folder" actions="cancel=Cancel\nconfirm=Create\ndanger=Delete\nextra=Options…" {
  ::_       { +text-field name … }
  ::cancel  { +button no label="Cancel" }
  ::confirm { +button ok label="Create" variant=primary }
  ::danger  { +button delete label="Delete" variant=danger }
  ::extra   { +button more label="Options…" }
}
```

The controls daemon arranges them, for all apps, also in our own desktop: at the bottom with the dangerous one far left on a computer, at the top on a phone. `actions` says what is in the slots. See [`DIALOGS.md`](../services/controls/DIALOGS.md).

## What an app needs

Each app has an `app.toml`, which the desktop entry is made from. It says which daemons the app needs, and what a platform has to allow it:

```toml
id = "org.byo.Notes"
name = "Notes"
program = "byo-notes"
services = ["files"]
needs = ["own-files"]
```

Which apps there are on a platform follows from that: iOS has no `other-programs`, so there is no Task Manager. Nobody keeps a list. See [`tool/APPS.md`](tool/APPS.md).

## Languages

Apps are in the languages that people have chosen in the settings of the system, with its dates and clocks. macOS, iOS and Windows are asked for that, and
elsewhere, it is in the environment (`byo_kit::language`). To try another one, set `LC_ALL`, such as `LC_ALL=ar_EG.UTF-8`. In Arabic and Hebrew, all is turned
around, also what the platform draws: the engine says `rtl` for a widget and `is_rtl` for the whole app.

- macOS and iOS read what an app is called, and which languages it has, from `<language>.lproj/InfoPlist.strings`, which `byo-native` writes. The host for a Mac has to say
  itself that its windows are turned around, see `turnAround` in [`Host.swift`](apple/Mac/Host.swift).
- The few words that the host for macOS and iOS says itself are in `Localizable.strings` next to it, from `HOST_WORDS` of `byo_kit::localized`. Everywhere else,
  hosts say nothing of their own: what a screen reader needs comes from the daemons, translated, such as `less-label` of a `stepper`.
- On Android, the name of the app is in `res/values-b+<language>/strings.xml`, which `byo-native` writes as well.
- The title bars on Windows still begin at the left, and so do the menu bars with Win32. Windows only turns them around together with all coordinates of the window
  (`WS_EX_LAYOUTRTL`).

## Building them

```sh
byo-native build gtk notes      # what is needed to run it, in target/native/gtk/notes
byo-native run gtk notes        # build and start it
byo-native run gtk notes --look byo
byo-native apps ios             # which apps there are on a platform, and why others aren't there
byo-native doctor win32         # what is missing on this computer to build for it
```

It is the same for all platforms. A platform is described by a file, `platforms/<name>/platform.toml`.

## One process

On iOS and Android, a program can't start others, and in a browser, that is slow. There, the orchestrator starts programs as threads: each daemon and app has its `main` in a library as `run(input, output)`, and is given pipes instead of
stdin and stdout. Everything that is said between them stays the same.

What a program needs others for has to work without them there. `byo_kit::web` asks servers by itself on iOS and Android, as they have no `curl`, with the same checks of who may be asked. So use that, and never `curl` directly.
It trusts the certificates that Mozilla does, and not those that someone has installed on the phone.

## Tests

The engine has tests of its own, with a host that only writes down what it hears (`system/compositor/src/engine/tests.rs`). `.github/workflows/platforms.yml` builds an app for each platform and starts it, and keeps a picture
of it: with `BYO_HOST_SHOT=<file>`, each host writes one as soon as nothing changes any more, and ends then with `BYO_HOST_SHOT_EXIT=1`. The web has a test with a real browser (`platforms/web/test.cjs`).
