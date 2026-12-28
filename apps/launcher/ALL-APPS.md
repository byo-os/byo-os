# The menu with all apps

It opens with the first button of the dock or taskbar, or with ⌘ or ⌘Space, and begins with the apps that are pinned. “All Apps”
is one step away, and whoever types something searches, in every style. On a phone, there is a [home screen](HOME.md) instead.

## Styles

| `style` | |
|---|---|
| `menu` | a panel with icons, and with “Pinned”, the kinds of apps and folders at its left |
| `list` | a narrow column with pinned apps. “All Apps” and “Folders” open menus next to it, with a submenu for each kind of app |
| `two-columns` | pinned apps and those that are used the most at the left, and folders and Settings at the right. “All Apps” shows a list in the left column |
| `full-screen` | icons on pages, on top of the whole screen, whose content is out of focus |

With `auto`, `launcher-look` in the `appearance` object decides, which is what the [theme](../../assets/themes/THEMES.md) says, or else it is `menu`.

## Pinned apps

- People pin and unpin apps in the menu of each app. The ones that there are at first are those of the first page of a home screen, up to 20.
- They can be dragged to another place. On the middle of another icon, both become a folder, or the app goes into the folder. Next to it, the
  others make space. Where it is held decides, not for how long.
- A finger has to hold an icon for a moment first, as it scrolls or moves pages otherwise.
- A folder opens in the same place. Its name is a field above it. An app that is dragged goes out of it.
- What is dropped far outside goes back.

All styles and the desktop have the same ones, in the same order. Only `full-screen` and the desktop have pages. The others show all in one,
and keep the pages as they were.

## All apps

They are icons or a list with letters, which the two buttons next to the field change (`view`). Kinds are the `Categories` of `.desktop` files.

## Keys

The field has the focus at first. Arrow keys go to the pinned apps and to the rows around them, Enter opens one, and the menu key shows its
menu. In the full screen, Tab goes from the pinned apps to all, and Page Up and Page Down go to other pages. Escape closes a folder, and then the menu.

## On the desktop

With `on-desktop`, the pinned apps are on the wallpaper of the main screen, too, in a view behind all windows. The `reserve` of the dock then has the
flag `covers-desktop`, and `byo-desktop` shows [no files](../../services/windows/WINDOWS.md#panels) as long as there is one. If the launcher
ends, they are back by themselves.

## Settings

In the domain `launcher`:

| Key | |
|---|---|
| `style` | `auto`, `menu`, `list`, `two-columns` or `full-screen` |
| `view` | `grid` or `list`, for all apps |
| `pinned` | a list with a line for each page, as `home pages` has it: IDs of apps, and `Name:app,app` for a folder. `byo-settings delete launcher pinned` goes back to how it was at first |
| `on-desktop` | whether they are on the desktop instead of files |

What it looks like are the [skins](../../assets/themes/THEMES.md) that begin with `launcher`.

## In the code

`src/start.rs` has the styles, settings and keys, `start/board.rs` the pinned apps and what a pointer does with them, `start/grid.rs` where each
is, and `start/draw.rs` what it looks like. Pages and folders themselves are those of the home screen, in `home/pages.rs`.
