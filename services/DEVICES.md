# A device for each screen

How things look and behave on a phone is in [PHONES.md](PHONES.md). This is about who is on which device.

A phone that is connected to a monitor should stay a phone, while the monitor gets a dock, a menu bar and windows. So what kind of
device something is belongs to a [screen](../system/compositor/SCREENS.md), not to the whole session. Tablets, cars and watches can follow
without starting again.

## Who says it

```
+screen compositor:dsi-1 width=390 height=844 main device=phone cutout="130 0 130 40"
+screen compositor:dp-2 width=1920 height=1080
```

- Without `device`, it is a desktop, as now. People choose it for each screen in Settings > Displays, or leave it on Automatic, which goes by the size.
- `cutout` is where a camera is, so the status bar doesn't need to guess.
- `appearance` keeps its `device`: that of the main screen, for programs that don't know better.

| `device` | Windows | What surrounds them | Pointer | If someone doesn't know it |
|---|---|---|---|---|
| (none) | many | menu bar and dock | mouse | |
| `web` | one full-screen page and centered dialogs | no panel, dock or home bar | mouse or touch | desktop input |
| `phone` | one, as large as the screen | status bar, home screen | finger | |
| `tablet` | one or two next to each other | status bar, dock | finger | `phone`, but wide |
| `car` | one, or two parts | a bar at the side with few large buttons | finger, knob | `tablet` |
| `watch` | one | nothing | finger, crown | `phone` |

Tablet, car and watch are reserved names.

## Web screen mode

Choose **Web** under **Settings → Displays → Use as**, or try
`./run.sh --web byo-calculator` for one session. The command overrides the
main display only. Supply an app because this mode hides the launcher.
The BYO screen fills its compositor window. The native host window can
still be resized. The mode is independent of running a browser.

A screen with `device=web` gives one foreground app its full content area.
The window manager reports `device=web` in configure events. Parented
windows remain centered dialogs. The mode shares phone window placement
but keeps desktop input and style conventions. It is never selected by
automatic sizing. Other screens keep their own modes.

## Who hears it

An object is on the device of what it is in. So whoever puts something on a screen says it once, and everything inside inherits it:

1. **The compositor** takes `device` from the closest object around that has one, or else from the `screen` that the top one is on. Classes such as
   `phone:hidden`, and the sizes for fingers, follow that for each object, not for everything at once. The mouse is only a finger on
   a phone's screen.
2. **`byo-windows`** has a manager for each screen: one that places windows, or one that fills the screen. It writes `device` on the root of each window, and into its
   `!configure`. A window that is [handed over](#handing-over) to the monitor gets a frame and the size that it had there, and the other way around.
3. **The orchestrator** adds `device` to `?expand`, as it does with `in`, and asks again if it changes. So a button of the controls daemon is right in both
   windows of the same app, without the daemon having to know where they are.
4. **`byo-panel` and `byo-launcher`** make what belongs to each screen: status bar and home screen, or menu bar and dock.
5. **Apps** hear it for each window. `byo_kit::device` gets the window as an argument. Those that only use space, as they should, have nothing to do.

## Handing over

Screens of the same kind have an [arrangement](../system/compositor/SCREENS.md#where-they-are), and windows are dragged from one to another. A phone and a monitor
have none: windows work so differently on them that dragging one over makes no sense. So

- the phone isn't in the arrangement of Settings > Displays, and has its part of the plane far away from the others, with a gap. A pointer never leaves the screens that are
  next to each other, and a window can't be dragged out of them. A mouse or trackpad belongs to the desktop screens if there are some;
- windows stay where they are when a phone is connected. New ones open where they were asked for. If a screen goes away, its windows go to the
  main one, and back when it is there again;
- **the dock** of the monitor has the app that is in front on the phone at its end, with a small phone at its icon. Choosing it brings that window over;
- **the app switcher** of the phone has the app that is in front on the monitor as a small card at its edge, with a small display at its icon. Choosing it takes the
  window back. The one of the desktop (⌘Tab) has that of the phone last;
- both only say `.to-screen <window> to=<screen>`, which anyone with the profile of a window manager's panel can. The window fades out on one and comes up on the other, as it doesn't pass
  anything in between. All windows of an app that are its sheets, dialogs and panels go along.

Choosing the ordinary icon of an app that is only open on the other device opens a new window here if the app can have several, and brings the one there over if it can't.

## What the objects say

| Object | |
|---|---|
| `screen` | `device`, unless it is a desktop, and `cutout="x y width height"` if there is one, on the screen. `orientation` if it is [turned](../system/compositor/SCREENS.md#orientation) |
| `screen-settings` | `device`, `cutout` and `orientation` as someone has chosen them; from `screens = ["dsi-1 device=phone cutout=130,0,130,40"]` in the domain `display`. `appearance device` counts more for the main screen |
| `window-info` | `screen=<id>`, always, and `device`, unless it is a desktop. `front` for the topmost one that its screen shows, which is none on a home screen |
| `space` | `screen=<id>` |
| `window-manager` | `home` and `cards` for what a phone shows, `overview` for the desktop. Its messages take `screen=<id>`, and are about the one that someone uses without it |
| `reserve` | `screen=<id>`, the only one that it counts on |
| `appearance` | `device` of the main screen |
| `?launch`, `?open` | `screen=<id>`, where the window should be. `byo-apps` passes it on in `.opens <manager> app=… screen=<id>`, with or without `from`, and the window has the [`token`](windows/WINDOWS.md#tokens) of that |
| anything that is drawn | `device`, inherited by all that is in it. `device=desktop` ends that |
| `?expand` | `device`, from the closest object around that has one, or else from its `screen` |

## In which order

The first three are done. `./run.sh --phone-and-desktop` shows them.

1. `device` on screens and in Settings, inheriting it in the compositor, and in `?expand`. Nobody sees a difference with one screen.
2. A manager for each screen in `byo-windows`, and windows that change when they are handed over.
3. Status bar and home screen, or menu bar and dock, for each screen. Now a docked phone works. `byo-compositor --screens phone,desktop` opens both next to
   each other to try it.
4. `tablet`, which is mostly two windows next to each other. Then `car`.

## Open

- The phone as the trackpad and keyboard of the monitor. It only needs `.point` and `.press`, so it can be an app of its own.
