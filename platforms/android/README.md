# The host for Android

Draws what [the engine](../../system/compositor/ENGINE.md) says with Jetpack Compose: one composable for each element, exactly where the engine has put it. Boxes and letters are drawn on a canvas, and
[widgets](../WIDGETS.md) are the controls of Material 3 in its expressive version, in the colors that Android has made of the wallpaper.

| | |
|---|---|
| `src` | The crate `byo-host-android`: the library `libbyo_app.so` with the engine, the orchestrator and all programs, and what Kotlin calls in it (`bridge.rs`) |
| `host` | The part in Kotlin, as a module for Gradle |
| `host/…/engine` | What the engine says, and an `Item` for each element, which is changed in place |
| `host/…/drawing` | Boxes, text, the view of an element, and what screen readers hear |
| `host/…/input` | Fingers, the mouse, keys, and what is typed |
| `host/…/widgets` | Controls, what they say, and how large they want to be |
| `host/…/system` | Colors, symbols, and where files are |
| `gradle/libs.versions.toml` | All versions. Nothing else says one, except for `platform.toml`, and a test compares both |
| `look.toml` | What is still drawn by us, such as lists and sheets, in the manner of Material 3 |

It needs Android 12 (31), which came with the colors and with drawing letters by their numbers. `platform.toml` says what one has to install. `byo-native` makes the project for Gradle with the app, its files and its manifest,
see [TOOL.md](../tool/TOOL.md). Nobody can build `host` alone, as the plugins and versions are from that project.

## How it runs

Everything is one process. `HostApplication` loads the library, and the first activity unpacks `share` from the APK, as our programs want ordinary files. That is in a folder that isn't in backups, named after a hash of all
of it, so it is only done again after an update. Then there are the variables for folders, and the orchestrator starts as a thread, with a pipe in each direction to the engine.

The engine belongs to the main thread. Something new wakes it (`Native.wake`, from any thread), and it is asked for a frame once before the next one of the screen (`Session.updateSoon`).

There is one activity with one tree. The engine, `Session` and `Screen` belong to the process, so the activity can be made again, although the manifest says that it follows all changes by itself. The first window fills
the screen. A `modal` one with a `parent` is a sheet from below, as high as its window wants to be, and others cover everything. When the programs end, so does the process.

What they write to stderr, and why one of them has panicked, is in the log, with the tag `byo`.

## Sizes of controls

The engine asks how large a control is, and waits for the answer, while Compose measures whenever it wants. So `widgets/Measuring.kt` has a composition of its own that nobody sees, whose `Recomposer` runs at once instead of
with the next frame: it gets the control, and is measured right then. `Measures` keeps the answers by type and props until something in the system changes.

## Input

A control gets a finger that begins on it, until that moves further than a tap may. Then it belongs to the engine, which scrolls, except on a slider that is dragged sideways. Everything else goes to the engine from the start,
before Compose sees it. A `cancel` comes if the system takes a finger, such as to go back.

Hardware keys go to the engine with their names of the web (`Keys.kt`). What is typed on the screen goes through an `InputConnection` (`Typing.kt`). It has no text around the caret, as the engine doesn't say what that is, so
keyboards don't correct words. Deleting is Backspace.

Going back is a press on the button for that in the `toolbar`, or closes the window on top. While someone swipes, the window gets smaller. If there is nothing to go back to, Android leaves the app.

The bars of the system and the keyboard are `covered`, so they are safe areas.

## Widgets

Those that are announced are in `TYPES` (`HostApplication.kt`). With our own look, only windows are.

| | |
|---|---|
| `button` | Filled if it is primary, tonal, or only text. The corners change while it is pressed |
| `segmented` | A group of connected buttons |
| `select` | An outlined button with a menu |
| `stepper` | The value between two buttons |
| `slider` | Also with `from`, such as for the balance |
| `progress-bar` | Always straight, without the waves of the expressive version, as in our theme Paper |
| `tab-bar` | A `ShortNavigationBar`. The host places it at the bottom, and it is `covered`, too |
| `menu` | One popup. A submenu takes its place, with a way back, as there is no space next to it on a phone |
| `alert` | An `AlertDialog`, one after the other |

Symbols are those of `assets/symbols/Material`, read as vectors. For one that isn't there, the engine hears `no-icon` once, and the daemon puts one of ours into the widget.

Colors of `Theme.kt` have the names of our themes, so what we draw has those of the wallpaper as well.

## Screen readers

Texts say what is in them, widgets what they are, and `drawing/Spoken.kt` says `role` and `aria-…` of what we draw, by the same rules as on Apple’s systems.

## Tests

Those in `host/src/test` run without a device, with Robolectric and its real drawing. They measure controls, tap, drag and type, and draw made-up frames. With `BYO_PICTURES=<folder>`, they write pictures of these to look at.
Nobody draws windows there, but Compose does a part of its layout only then, so `OnScreen.settle` does it. In a project that `byo-native` has made, they are `./gradlew :host:testDebugUnitTest`.

## What is missing

- **Changing files of other apps**. What they open with ours is copied into its own folder (`system/Given.kt`), and only that copy changes. What they share is only there until the app ends.
- **`navigation-view`, `dialog`, and the pickers** for dates, colors and files are drawn by us.
- **Swiping a sheet down** to close it. A tap next to it and going back do that.
- **Corrections and suggestions** of keyboards, see above.
- **Pictures in menus** that aren't names of symbols, such as `$img(3)`. They are left out.
