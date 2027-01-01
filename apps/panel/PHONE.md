# The status bar of a phone

On a phone (`device=phone` in the `appearance` object), `byo-panel` has no menu bar, but a status bar: the time at the left, and what
goes on at the right. It changes at once if the device does.

With a phone next to a monitor, the `device` of each `screen` counts instead: the phone has a status bar, and the monitor a menu bar, both at the
same time, whichever is the main one. [`parts.rs`](src/parts.rs) has one `Panel` for all monitors and one for each phone. They are one program to
others, so the objects of the phone begin with `on-<screen>__`, see [`apart.rs`](src/apart.rs). New notifications come on the screen that someone uses
(`screen` of the `window-manager`), and all of them are in the lists of both. The menus and the color of the status bar are those of the window that
is in front on the phone (`front` in its `window-info`), and pulling down its menus activates it.

It is 44 px high, or as high as what its `screen` says with the first value of its `safe-area`, and has no background: windows and
the wallpaper go on below it. Its `reserve` has the flag `safe`, which says that windows shouldn't end there, but get that as a
[safe area](../../system/compositor/SAFE_AREAS.md):

```
+reserve space top=44 safe
```

The middle is empty, as many phones have a camera there. The `cutout` of the `screen` says where that is. If it is close to a corner, only that side has less
space. Without one, 130 px in the middle stay empty.

If the screen is wider than high, the bar is 28 px high, and nothing in the middle stays empty. A camera is at the left or right then, and the `reserve` says so with `left` or
`right`, for windows and the home screen. What comes down is 480 px wide at most: controls at the right, and notifications in the middle.

At the right, from left to right: a red dot while someone records the screen, a green one while a camera is on, a line for tasks that run, and signs for Do Not Disturb, a microphone
that is used, a Bluetooth device that is connected, and Wi-Fi. Then the battery, which is red if it is nearly empty.
Not all of them fit next to the camera. The battery, both dots and the microphone are always there. The others come in this order, as long as there is space: Wi-Fi, Do Not
Disturb, tasks, Bluetooth, and the percentage of the battery.

## Which color it has

White or black, as fits what is below. That is up to the active window, which can say it with `status-bar` in its `window-info`: `light` for light
signs, such as on top of a photo or a dark toolbar, and `dark` for dark ones. Without it, they are dark on a light scheme, and
light on a dark one. On the home screen (`home` in the `window-manager`, or no active window), it is `names` of the
`desktop-picture` that counts, which `byo-desktop` has found out from the wallpaper.

## What one can pull down

A finger that comes from the left third pulls down [the menus of the app](#the-menus-of-the-app), from the middle the notifications, and from the right third the
controls. Without menus, the left third belongs to the notifications. Both sheets follow the finger, and open if that was far or
fast enough. They close if one pushes them up at the bar or at the line at their end, taps next to them, or taps the status bar. Only the
bar itself is for this, so apps get everything below it.

- **Notifications**: the day, what is next in the calendars, tasks, and all notifications. One that is moved to the side is
  closed. New ones come as cards below the bar, and can be pushed up to be out of the way.
- **Controls**: Wi-Fi, Bluetooth, dark mode, Do Not Disturb, whether the keyboard is always there (`show` in the domain `keyboard`), whether the screen turns by itself (Rotate) or, without a sensor, whether it is on its side (Landscape), pictures and videos of the screen, volume, brightness, and what plays. Below that are the tray
  icons of programs, with their names. A tap does what a click does on the desktop, and holding one opens its menu. At the end are buttons to
  lock the screen, to sleep, restart, shut down or log out, and for Settings. What ends everything asks first, in the same place.

## The menus of the app

They are there whenever an app is, but not on the home screen, in the overview, or while something else is pulled down. A small arrow next to the clock says so. The
name of the app is only the first title in the row of menus.

A finger on the left third, which the clock is in, makes a `popup` with [`titles`](../../services/popups/POPUPS.md#titles-from-the-top): one for each menu of the active window, as they would be in the
menu bar. All that the finger does after that is up to `byo-popups`: the titles come down with it, and it can go on to a title and an item without being lifted. A
short press opens the menu of the app itself.

## What it looks like

What one can press in the controls is a bubble, as buttons in toolbars are, and what is on has the accent color. These are the skins `tile` and so on, see
[`THEMES.md`](../../assets/themes/THEMES.md#names-of-skins). What they are on is `pull-down`. It is nearly opaque, as colors are mixed in linear light: with only
10% of a white window in it, something dark is already gray.

## How it works

[`phone.rs`](src/phone.rs) has what fingers do, and [`phone/draw.rs`](src/phone/draw.rs) what it looks like. The data is the same as for the menu
bar. The bar has `order=656000`, what one pulls down is right below that, and cards are at 654000, all of them above windows in the full
screen. The signs are pictures in white and black in [`src/phone`](src/phone), as symbols of `byo-icons` have colors of their own.
