# The host for macOS and iOS

Draws what [the engine](../../system/compositor/ENGINE.md) says with SwiftUI: one view for each element, exactly where the engine has put it. Boxes and letters are drawn, and
[widgets](../WIDGETS.md) are the controls of the system. AppKit and UIKit are only below that, for windows, input, the pop-up button of a Mac, and what other elements are in.

| | |
|---|---|
| `src`, `build.rs` | The crate `byo-apple`, which is a program on macOS and a library on iOS. It has `build.sh` compile what is in Swift |
| `Engine` | The engine through [its interface in C](../engine-c/byo_engine.h), and an `Item` for each element, which is changed in place |
| `Drawing` | Boxes, text, and the view of an element |
| `Widgets` | Controls, what they say, and how large they want to be |
| `Mac`, `Phone` | Windows, input and keys, and what AppKit and UIKit have for toolbars, sidebars and tabs |

It needs macOS 14 or iOS 17, and Xcode 16. With Xcode 26, sliders have ticks, marks and `from` on the systems of the same year, and bubbles are of glass. On older ones, the former are left out, and the latter are of a material.

## Building

`cargo build -p byo-apple` on a Mac, or `byo-native`, which also knows the variables with the oldest system (`[env]` in `platform.toml`). The Swift part alone, to see its errors:

```
sh platforms/apple/build.sh macos|ios-simulator|ios <library.a> [arm64|x86_64] [release|debug]
```

It writes a static library with one function, `byo_host_run`. That calls the engine, so it only links together with `byo-engine`, which cargo does. Swift says itself which frameworks it needs.

## How it runs

**On a Mac**, it is a program that the orchestrator starts, with the protocol on stdin and stdout.

**On iOS**, everything is one process. `byo-native` makes a crate with the app and its daemons, whose `main` calls `byo_apple::run(session, programs, look)`. That starts the orchestrator as a thread, with a pipe in each
direction to the engine, and then UIKit on the main thread. It also says where the files are: `share` in the bundle, and `Library/Application Support` for what is written.

The first window fills the screen. A `modal` one with a `parent` is a sheet that is as high as its window wants to be, others cover all of the screen, and each is on top of those before it.

## Input

A widget gets the left button of the mouse, or a finger, if it is what is in front there. Everything else goes to the engine, also scrolling over widgets. On iOS, a finger that begins on a widget and moves belongs
to the engine, except on a slider. A `button` with `opens-menu` is pressed as soon as the button of the mouse is down on a Mac, and when the finger is lifted on iOS, as there.

All keys go to the engine on a Mac, except ⌘Q, ⌘H, ⌥⌘H, ⌘M and ⌘\`, which are about the system and also work if the app doesn't answer. Those that nobody has used come back in `keys`: a pop-up button with the
focus opens with Space and arrows, and the menu bar gets all others with ⌘ or ⌃, such as ⌘W. Quit in the Dock asks each window without a parent to close, so an app can still ask whether to save.

Nothing sends `take-focus` when it is pressed, as only text fields get the focus from that on these systems. VoiceOver does, before it changes a slider that we draw.

### Text

While `typing` is on, keys go through the input method first. What it hasn't finished is `compose`, and what it has is `text`. A key that only writes a letter stays a key on a Mac. Lists of words are at the caret, or
below the whole field if `typing` has no `caret`. What AppKit and UIKit think is the text is only what isn't finished. While someone types a password, macOS keeps the keys from other programs, and only offers Latin keyboards.

On iOS, a view that nobody sees brings the keyboard, which depends on `purpose`. Of a real keyboard, the engine gets keys such as arrows and those with ⌘ then, and all others as text.

Holding a key repeats it, instead of offering accents: the system would have to change a letter that is in the text already.

## Screen readers

Texts say what is in them, widgets what they are, and `Drawing/Spoken.swift` says `role` and `aria-…` of what we draw. Something like a button, a tab or an item of a list is one element, called like the texts in it if it has no
`aria-label`. Pressing it is a click in its middle, and a slider gets arrow keys. Everything else with a role is a group.

## Fonts

The engine is asked for `system-ui`, so what we draw has San Francisco as well. Core Text only gets the file of a font, with all its axes. It would choose the optical size (`opsz`) by itself, so that is said a second time.

## Widgets

All in the first table of WIDGETS.md are announced. Where iOS has nothing of that name, it is what its own apps use:

| | macOS | iOS |
|---|---|---|
| `checkbox` | a checkbox | a switch |
| `radio-group` | radio buttons | rows with a checkmark, or a segmented control if `inline` |
| `select` | a pop-up button | a button with a menu |
| `progress-bar` without `value` | a bar that moves | a spinner |
| `text-frame` | `NSTextField`, `NSSearchField` or `NSScrollView` without anything in it | `UITextField` with `.roundedRect`, or a fill if one searches in it |

Buttons of AppKit only have a few heights. If our layout has made one clearly higher, such as the keys of a calculator, it is `TallButtonStyle` instead, in the colors of the system.

If there is no symbol for an icon that is needed, the engine hears `no-icon` once (`Widgets/DrawnIcon.swift`), and the daemon puts one of ours into the widget.

## Menus

On a Mac, `Mac/LiveMenu.swift` makes an `NSMenu` of what the engine says, and changes it in place, as it can be open. What AppKit has put into one itself stays there.

- **The menu bar** (`Mac/Menus.swift`) is that of the window with the keyboard, or the last one that had it. Until there is one, it has File, Edit and Window with what every app has. What a Mac does itself is always an item of
  the system: Services and hiding, and in Window all with the `role` `minimize`, `zoom`, `fullscreen`, `close`, `front`, `window`, `fill`, `center`, `tile`, `screen` or `space`. In Edit, Emoji & Symbols and Dictation of
  the system are hidden if the app has an item with the `role` `characters` or `dictate`.
- **Keys** are only shown at items. They go to the engine first, and `Menus.use` does what those about the system mean, so nothing is done twice. Only ⌘Q chooses an item of ours, as the engine never gets that key. While a
  menu is open, it has all keys, and the engine hears of none.
- **Edit** is about a field of AppKit, such as the name in a dialog for files, while one of those has the keyboard. `Menus.edit` has AppKit do it then, as the engine knows nothing of those fields.
- **Other menus** (`Mac/ContextMenus.swift`) open in the next turn of the run loop, as `popUp` only comes back once they are closed, and the engine has to go on until then.

- **On iOS** (`Phone/Menus.swift`), UIKit only opens the menu of a button. So there is one for each that nobody sees, where the menu belongs, which opens it with `performPrimaryAction`. A submenu without anything in it is a
  `UIDeferredMenuElement`, which waits until the app has filled it. What comes down from the top of a phone with all menus is still ours.

## Dialogs

None of them has a loop of its own, so the engine goes on. They open in the next turn of the run loop on a Mac.

- **Alerts on a Mac** (`Mac/AlertSheet.swift`) are an `NSAlert`, as a sheet if they are about a window. `NSAlert` only has `runModal` for others, which waits, so we show its window ourselves. That is why the buttons
  are ours: they close it, and say what was pressed. The default one is added first, then Cancel, then all others, and AppKit decides where they are. Escape is looked at before AppKit does, as a button only has one key, and Cancel
  can be the default one, too.
- **Files on a Mac** (`Mac/FilePanel.swift`) are an `NSOpenPanel` or `NSSavePanel`. Types of AppKit allow more than our filters, as Markdown is plain text as well, so each file is also compared with the names. With several
  filters, there is a pop-up button for them. The ending is added to a name before AppKit asks whether to replace a file.
- **Alerts on iOS** (`Phone/Dialogs.swift`) are a `UIAlertController`, one after the other, which `PhoneHost.arrange` has on top of all windows. It can't have a checkbox, so there is `no-check`. If a button is different, there is
  another alert instead.
- **Colors and fonts on a Mac** (`Mac/Panels.swift`) are the `NSColorPanel` and the `NSFontPanel`, of which a program has one each. They stay open, and can't be sheets, so there is `no-modal`. A color is still on its way while
  a button of the mouse is down, and AppKit says nothing once it is up, so we look when the run loop is out of the mode for that. The font panel only says what to do with the font that there was, and has hidden names for
  those of the system, which are the one without a name and `monospace` here.
- **Colors and fonts on iOS** (`Phone/Pickers.swift`) are a `UIColorPickerViewController` and a `UIFontPickerViewController`. The latter has neither styles nor sizes, so it is only for apps that want nothing but a family.

The icon of an alert is that of the app on a Mac, as always there, and there is none on iOS.

## Toolbars, sidebars and tabs

These have elements of ours in them, each in an `Island`, and say with `place` where AppKit or UIKit has put them (`Engine/Places.swift`). They say so after each frame, when they are laid out, and on a Mac after each
event, but only if something is different. So pointers still go to what the engine has there, and menus open in the right place.

| | macOS | iOS |
|---|---|---|
| `toolbar` at the top | the `NSToolbar` of a window with `decorations=overlay`. Each pane can have one, and a line that follows the edge of the sidebar is between them | a `UINavigationBar` with its button to go back |
| `toolbar` at the bottom | as below | a `UIToolbar` |
| other toolbars | our layout, with buttons of glass | the same |
| `navigation-view` with both | an `NSSplitViewController` with a sidebar, or an inspector with `side=right` | a `UISplitViewController` |
| `navigation-view` with one page | pages that slide | a `UINavigationController`, whose pages can be swiped back |
| `source-list` | an `NSTableView` | a `UICollectionView` |
| `tab-bar` | | a `UITabBar` |

Our layout knows which view in a toolbar takes the space that is left, but doesn't say so. `Item.learnStretch` finds out: it has the engine lay the view out in the row, and then as wide as it wants to be.

A sidebar below a toolbar that is above both panes still goes up to the top of the window, as in all apps of a Mac: `Item.reach` has the panes begin below the toolbar, and what is in them stays where our layout has it.
The button with `toggles` is above the sidebar then, and all others are next to it.

If a sidebar has two panes itself, such as the folders and notes of Notes, only the folders are a sidebar for AppKit. The pane with both is one for a list (`Item.hasPanesInSidebar`).

The lists only draw, scroll and talk to screen readers. The engine gets pointers and fingers there, too, so selecting, dragging and menus are the same as in our own. A background that fills all of a sidebar is left out, as the
system has a material for that.

## Pictures for tests

`BYO_HOST_SHOT=<path.png>` writes what is in the first window once nothing has changed for 700 ms, or after 10 seconds, and `BYO_HOST_SHOT_EXIT=1` ends after that. It is drawn again for this, without the title bar, unless there is a toolbar in it.

## When the system changes

If its text size, colors or contrast are others, all widgets are measured again (`restyle`).

## What is missing

- **Menus before iOS 17.4**, where only people could open one of UIKit. We draw them there.
- **Dialogs for files on iOS** are still drawn by us.
- **Pictures in menus** that aren't names of symbols, such as `$img(3)`. They are left out. Before macOS 26, menus have no icons at all.
- **Whether the system is dark**, and its accent color. `is_dark` only goes the other way.
- **Opening a `select` with keys on iOS**, as SwiftUI can't open a menu. That only matters with a real keyboard.
- **Repeating keys of a real keyboard on iOS** that aren't text, such as arrows: UIKit doesn't repeat them.
- **Pictures in `icons`** of a `select` that aren't names of symbols, such as `$img(3)`. They are left out.
