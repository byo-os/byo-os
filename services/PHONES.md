# Phones

The same desktop and the same apps also work on a phone. A small window and a phone aren't the same thing, though:

- **How much space there is** decides about the layout, everywhere. `navigation-view` shows one page after the other, and classes such as
  `@md:flex-row` follow the space. An app that is right in a narrow window is right on a phone, and has to do nothing else.
- **Which device it is** decides about what fits fingers and thumbs, and what surrounds the apps. Few apps need to know.

A phone can have a monitor, whose windows work like on any desktop. So this is about each screen, and all that is on it. See [`DEVICES.md`](DEVICES.md).

## Which device it is

```
byo-settings write appearance device phone
```

`device` is `auto`, `desktop` or `phone`, for the main screen. With `auto`, it is a phone if the shorter side of that has less than 500 px, and it isn't an old monitor on [KMS](../system/compositor/KMS.md) or a wide one with [larger pixels](../system/compositor/SCALE.md#larger-pixels). Each other screen has its own, in the list
`screens` of the domain `display` (`dp-2 device=desktop`), or goes by its size in the same way. The window of an app on [another platform](../platforms/PLATFORMS.md) is a `screen`, too, but never a
phone, however small it is, unless the host sets `BYO_DEVICE=auto`, as on iOS, where all windows are as large as the screen. People choose all of them in Settings > Display. The `screen`
objects say what comes out of that, and `appearance` what the main one is:

```
+appearance settings:look color-scheme=dark device=phone
```

without a `device` on a desktop, so that nobody has to know about this. `byo-settings` decides, and nobody else.

Settings only shows what does something on the screen that its window is on (`devices.rs` there), so other pages and rows are
there after it was handed over.

To try it on a computer, `./run.sh --phone` opens a window with the size of one (`byo-compositor --size 390x844`), and
`./run.sh --phone-and-desktop` one more for a desktop next to it. ⌃⇧F7 turns the phone, see [On its side](#on-its-side).
The mouse is a finger in such a window, so it is a circle there, whatever it is over. A mouse that is connected to a real phone, where the compositor
has the whole display (`--fullscreen` or `--kms`), is an arrow as usual and a mouse for everything, as is the pointer of the keyboard's trackpad.

## What apps can do

| | |
|---|---|
| `phone:hidden`, `desktop:flex` | Classes for one of the two only, as `dark:` and `md:` are for others. They can be combined: `phone:pb-2`, `phone:@md:flex-row` |
| `device=phone` in `!configure` | for those who draw by themselves, or show something else |
| `byo_kit::device` | the same in Rust, for each window: `configured(window, props)` remembers what `!configure` said, and says whether that is new. `is_phone(window)` and `is_finger(window, props)` answer |
| `device=phone` in `?expand` | for daemons that draw objects. It belongs to that object, and they are asked again if it changes. In Rust, `device::says_phone(props)` |

An app can have a window on each of the two, and a window can be [handed over](DEVICES.md#handing-over) while it is open. So nothing should remember a device for
the whole program, and `appearance` is only a guess until the first `!configure` (`device::expect`). An app that shows something else on a phone draws a window again when
`configured` says that it is new.

By default, everything that belongs to all apps changes by itself:

- **Windows** fill the screen, without a frame, buttons or title bar. What they say about their size doesn't count, nor does their smallest
  size: they are as wide as the screen. Those that know nothing about safe areas are between them, with a row for their title. See
  [On a phone](windows/WINDOWS.md#on-a-phone).
- **The content goes below what is at the edges.** The status bar and the bar at the bottom are [safe areas](../system/compositor/SAFE_AREAS.md), as buttons of
  windows are on the desktop. The keyboard is one, too, so what has the focus moves out of its way.
- **Sizes** are for fingers: a `control-size` of 34 px, 44 px for rows and buttons in toolbars, and text of 16 px. These are the values of the `theme`
  objects, so whatever uses `h-control`, `h-item` and so on follows.
- **Toolbars** have only what fits, and the rest in a menu with the same icons, as in a narrow window. If all of it fits, there is no button for that. A second toolbar of a window with `place=bottom` is at the bottom there.
- **Sheets, dialogs and alerts** come from below.
- **The menus of the app**, such as File and Edit, are in what one pulls down from the left of the [status bar](#the-status-bar), next to the clock.
- **Menus** are always next to what has opened them, and never wider than the screen. Long ones scroll. A finger can go on from the button to an item
  without being lifted, see [`POPUPS.md`](popups/POPUPS.md#on-phones). Context menus open if one holds something.
- **The title** of a first page that is a sidebar is in `byo_kit::split::phone_bar`, as windows have none there.
- **Lists** let one swipe a row to the side for what its context menu has first, if they have `swipe`.

## Pages, and going back

A finger that moves right from the left edge of the screen (or left from the right edge in Arabic and Hebrew) goes back, wherever the finger is on that edge. That is the edge of the phone's screen, which isn't at 0 if there is
a monitor: `device::from_left(props)` knows it, for those who observe `screen`. That is the `!back` of the innermost
[`navigation-view`](controls/CONTROLS.md#navigation) that can. If there is none, nothing happens: it never leaves the app.
The browser does the same for websites, also from the right edge for the next page, see [Swiping](../apps/browser/BROWSER.md#swiping).

## On its side

If someone turns the phone, all of the screen turns, with the home screen, the open apps, the keyboard and what comes from the edges. The compositor does that, see
[Orientation](../system/compositor/SCREENS.md#orientation). For everyone else, the screen only has another size. People lock it with Rotate in the controls, or in
Settings > Display. Without a sensor, there is Landscape instead.

- The status bar is lower (28 px). A camera is at the left or right then, and windows stay beside it, but for those in the full screen.
- Sheets are 640 px wide at most, and in the middle. The controls are at the right, below where they come from.
- The dock of the home screen is at the right. There are as many icons on a page as before.

An app that only makes sense one way says so with `orientation=landscape` or `portrait` in its `app-window`, such as for a video in the full screen, and takes it away
afterwards. It counts while one sees that window, also if the rotation is locked. Use this only if there is a good reason.

## With a mouse or a touchpad

In a window on a computer, the mouse does what a finger does: dragging scrolls, also websites, holding the button opens the context menu, and text is selected
[as with fingers](../system/compositor/INPUT.md#text-fields-and-fingers). Two fingers on a
touchpad do so as well, but press nothing: they move the pages of the home screen, pull it down to search, move the cards of the open apps, and push one up to close it. A wheel goes from one page or card to the next. Apps that move something with fingers
by themselves get both with `byo_kit::scrolls`.

## Sidebars as tabs

A sidebar with few entries is better at the bottom of a phone, where the thumb is:

```
+navigation-view main compact=tabs … { ::sidebar { +source-list places … } … }
```

| `compact` | |
|---|---|
| `pages` | One page after the other, as in any narrow view. It is the default |
| `tabs` | The first five entries of the `source-list` in the sidebar are tabs at the bottom, and if there are more, the last tab is More, which opens the sidebar as a page |
| `auto` | `tabs` if all entries fit, else `pages` |

It only counts on phones. The app gets the same `!select` as from the list. People can choose in Settings > Apps for all apps, which is `navigation-tabs` in the
domain `sidebars`. That counts more than what the app says, and can also have `<app>=tabs` or `pages` for single ones. It also works with
`panes`. With `toolbar=<id>`, the title and the button to go back are in that toolbar.

## Sheets

On a phone, a `sheet` comes from below, as wide as the screen, with round upper corners. It is as high as what is in it, up to nearly the whole screen, and
what is behind it gets smaller and darker.

One can drag it down to close it: by the bar at its top, by whatever does nothing else with a drag, or by a list in it that is at its top. That is the same `!close` as from
Cancel. If the app doesn't close it, it springs back. An app that knows that it can't be closed now, as something would be lost, says `closable=false`; then it
only gives way a bit. Pulling an `alert` down is its Cancel button. One with several buttons but no Cancel can't be dragged away.

The buttons are at its top, with Cancel at the left, if there are few enough and it is no question. The [`dialog`](controls/DIALOGS.md) in it does that.

With `detents="medium large"`, it opens at half the height, and can be dragged to the full one.

With a theme that has `sheet-look=box`, such as Paper, questions (`fixed` windows with a `heading`, as every `alert` is one) are in the middle of the screen instead, and
what is behind them only gets darker. Everything larger still comes from below.

Questions about no window, such as those of a service, are in the middle in every theme, in front of the home screen or whatever app there is.
What is behind them is darker, and waits.

All windows with a `parent` are sheets on a phone, also those that are ordinary windows on the desktop, such as Settings.

## The home screen

There is no desktop, but a home screen with the apps, in pages next to each other. It is always behind the apps. Below the pages there are up to four in the dock, which are
the first four of the ordinary dock. Holding an app opens its menu, and moving it then puts it somewhere else. Swiping down searches. See
[`HOME.md`](../apps/launcher/HOME.md).

## The bar at the bottom

It is always there on a phone, in all apps and without fading:

- **Up** goes home. The app follows the finger, gets smaller, and goes into its icon.
- **Up, and stop** shows the apps that are open, as cards next to each other. A card that is pushed up is closed, and one that is tapped is opened.
- **Sideways** goes to the app that was used before, and back.

If the phone has a monitor, the app that is in front there is a small card at the edge of the others, with a small display at its icon. Pressing it brings the app to the phone. See
[Handing over](windows/WINDOWS.md#handing-over).

Whether it was far enough depends on where the finger would have come to rest, as [on the desktop](windows/WINDOWS.md#for-fingers). A finger can also catch
a window that is still on its way. Programs go home with `.go-home windows:manager`, see [On a phone](windows/WINDOWS.md#on-a-phone).

## The status bar

It has the clock at the left, and networks, battery and so on at the right, in the color that fits what is below. The middle stays empty, as many phones have a
camera there, but what [goes on](widgets/WIDGETS.md#live-activities), such as a timer, is around it. Each third of it has something else to pull down: the menus of the app at the left, which pressing it shows as well, notifications in the middle, and
the controls at the right, such as brightness, volume and networks. The left third only has menus if there is a small arrow next to the clock. On the home screen, it has
the notifications, too. The dock and the menu bar aren't there. See
[`PHONE.md`](../apps/panel/PHONE.md).

## The keyboard

`byo-keyboard` is an ordinary [input method](../system/compositor/INPUT.md): when something that takes text gets the focus on the screen of a phone, it comes from below there, and says with a `reserve` how much it covers. It has
letters of the present keyboard layout, numbers and signs, symbols, and what `inputmode` asks for (`numeric`, `email`, `url`). Holding a key offers its variants. A real keyboard hides it. See
[`KEYBOARD.md`](keyboard/KEYBOARD.md).
