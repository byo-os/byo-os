# The home screen

On a phone (`device=phone` in the `appearance` object), `byo-launcher` has no dock, no taskbar and no menu with all apps, but a home
screen: pages with the icons of all apps, and up to four in a dock at the bottom. It changes at once if the device does. A mouse
is a finger there, so all of it can be tried on a computer:

```
byo-settings write appearance device phone
```

With a phone next to a monitor, the `device` of each `screen` counts instead: the phone has its home screen, and the monitor its dock,
both at the same time, whichever is the main one. The objects of the home screen begin with `on-<screen>__` then, so its view is
`on-<screen>__home`, with `screen`. [`parts.rs`](src/parts.rs) has one `Launcher` for all monitors and one for each phone, and
[`apart.rs`](../panel/src/apart.rs) gives them their names. Both have the same settings. What is opened from one of them has its
`screen` in `?launch`, and only windows on that screen count as those of an app. An app that only has windows on the other device
comes over, or gets a window here if it can have several, see [`DEVICES.md`](../../services/DEVICES.md).

| With a finger | |
|---|---|
| tap | opens the app, or the window that it had last. A folder opens on top of the page |
| move to the side | the pages follow, and go on to the next one if that was far or fast enough. One can catch them |
| pull down | searches apps, windows and files, with a field at the top |
| hold | the menu of the app, as in the dock |
| hold and move | takes the icon along. The others make space |
| … to the left or right edge | the page before or after that, or a new one |
| … onto another icon | makes a folder once that gets larger, or puts it into one |
| … to the dock, or out of it | up to four are there |

Two fingers on a touchpad move the pages, too, and pull down. A wheel goes from page to page.

What goes up from the bottom is for the window daemon.

A folder is named after what its first two apps are, and one can change that at the top of it. It takes 16 apps, and is gone when
only one is left. Folders can't be in the dock.

If the phone is on its side, the dock is at the right, and the pages have 8 columns and 3 rows instead of 4 and 6, so everything stays on its page.

The files of the desktop aren't there. The wallpaper is, and `byo-desktop` says with `desktop-picture` whether names on it have
to be dark.

## Settings

In the domain `home`:

| Key | Meaning |
|---|---|
| `pages` | a line for each page, with the IDs of apps: `byo-notes byo-maps Games:byo-solitaire,byo-minefield`. Names of folders are written like parts of addresses, with `%20` for a space. Without it, what people need the most is on the first page, and what they seldom need on the last one |
| `dock-size` | how many of the apps that are kept in the dock of a computer (`apps` in the domain `dock`) are in this one, up to 4. They are the first ones, so both have the same, and nothing is lost there if something is taken out here |

New apps come at the end. What isn't installed any more stays in the setting, and comes back if it is installed again.

## For the window daemon

- The home screen is the view `home` of the launcher with `order=-800`, and what searches is `screen` with `-790`: above the wallpaper
  (`-900`), and below all windows. It is always there, so going home only takes the windows away. It has no `reserve`.
- `dock-place` objects say where icons are, but only for those that one can see now, on this page, in the dock or in the
  folder that is open. If there is none, there is no icon to go to.
  - `place-<n>` with `window`, as in the dock, for each window
  - `home-place-<n>` with `app=apps:<id>` instead, for each app, also if it has no window yet, or another one gets one
- `?launch` has `from` with the icon that was tapped.
- `.go-home windows:manager` with a `seat` is sent if someone presses the key that opens the menu elsewhere (⌘ or ⌘Space).

## How it works

[`home.rs`](src/home.rs) has everything that fingers do. All of them go to the view `home`, which has `touch-action=none`, and what they
are on is found by where it is. [`pages.rs`](src/home/pages.rs) has what is where, without knowing anything else, and
[`draw.rs`](src/home/draw.rs) what it looks like.
