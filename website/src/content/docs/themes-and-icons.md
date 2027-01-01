---
title: Themes, Icons and Emoji
description: Change how everything looks, from one setting to a theme of your own.
---
[Appearance](/docs/looks/) says how to choose a theme in Settings. This page is about doing the same with commands, and about adding your own.

## Choose a theme with a command

```sh
byo-settings write appearance theme redmond-classic
byo-settings write appearance color-scheme dark
byo-settings delete appearance theme          # ours again
```

What is open changes at once. No app has to be started again.

| Theme | In the manner of |
|---|---|
| `redmond-vintage`, `redmond-classic`, `redmond-blue`, `redmond-glass` | PCs from the early nineties to the late 2000s |
| `cupertino-vintage`, `cupertino-classic`, `cupertino-pinstripe` | desktops with a menu bar at the top, from black and white to gel |
| `mountain-view-classic`, `mountain-view-studio`, `workstation-classic` | Unix workstations |
| `redwood-classic`, `menlo-classic` | two that came before their time |
| `ceramic` | Linux desktops of the early 2000s |
| `paper` | phones and tablets of today |

All of them are drawn by us. There are no pictures, fonts or names of the originals in them.

## Add a theme

A theme is one file. Put it into `~/.local/share/byo-os/themes`, and it is in Settings at once. What you change in the file is on the screen as soon as you save it. [Writing themes](/developers/reference/themes/) describes the format.

## Icons

Icons of apps and files, and symbols in buttons and menus, are separate settings. Ours come in several sets, and BYO/OS also uses icon themes in the format of freedesktop.org, which most Linux desktops have. Put those into `~/.local/share/icons`.

To see which icons there are, open [Icon Browser](/docs/apps/icon-browser/).

## Emoji

BYO/OS has its own emoji, drawn in the same style as its icons. Noto Color Emoji is used for what they don’t have.
