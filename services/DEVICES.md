# A device for each screen

**This is a plan. What there is now is in [PHONES.md](PHONES.md): one `device` for everything.**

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
| `phone` | one, as large as the screen | status bar, home screen | finger | |
| `tablet` | one or two next to each other | status bar, dock | finger | `phone`, but wide |
| `car` | one, or two parts | a bar at the side with few large buttons | finger, knob | `tablet` |
| `watch` | one | nothing | finger, crown | `phone` |

`phone` and none come first. The others are only names for now, so that nothing has to be renamed later.

## Who hears it

An object is on the device of what it is in. So whoever puts something on a screen says it once, and everything inside inherits it:

1. **The compositor** takes `device` from the closest object around that has one, or else from the `screen` that the top one is on. Classes such as
   `phone:hidden`, and the sizes for fingers, follow that for each object, not for everything at once. The mouse is only a finger on
   a phone's screen.
2. **`byo-windows`** has a manager for each screen: one that places windows, or one that fills the screen. It writes `device` on the root of each window, and into its
   `!configure`. A window that is moved to the monitor becomes one with a frame, gets back the size that it had there, and the other way around.
3. **The orchestrator** adds `device` to `?expand`, as it does with `in`, and asks again if it changes. So a button of the controls daemon is right in both
   windows of the same app, without the daemon having to know where they are.
4. **`byo-panel` and `byo-launcher`** make what belongs to each screen: status bar and home screen, or menu bar and dock.
5. **Apps** hear it for each window. `byo_kit::device` gets the window as an argument. Those that only use space, as they should, have nothing to do.

## In which order

1. `device` on screens and in Settings, inheriting it in the compositor, and in `?expand`. Nobody sees a difference with one screen.
2. A manager for each screen in `byo-windows`, and windows that change when they are moved.
3. Status bar and home screen, or menu bar and dock, for each screen. Now a docked phone works. `byo-compositor --screens phone,desktop` opens both next to
   each other to try it.
4. `tablet`, which is mostly two windows next to each other. Then `car`.

## To decide

- **What happens to open apps when a phone is connected?** The plan: they stay on the phone. New windows go where they were opened. Unplugging takes those on the monitor back to
  the phone, and connecting it again puts them where they were.
- **Can the phone be the trackpad and keyboard of the monitor?** The plan: yes, later, as an app of its own, as it only needs `.point` and `.press`.
