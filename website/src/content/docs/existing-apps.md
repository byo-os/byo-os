---
title: Your Existing Apps
description: Firefox, GIMP, Steam and the rest of your Linux apps.
---
Apps made for Wayland and X11 run in BYO/OS next to its own. Install them as on any Linux system. They’re in All Apps, and have the same windows, menus, clipboard, input methods and notifications.

## What works together

- **Windows:** they have the frame of your theme, unless an app draws its own.
- **Clipboard, and drag and drop:** between all apps, in both directions.
- **Menus:** if an app says what is in its menus, they are in the menu bar.
- **Themes:** GTK and Qt apps, and Windows programs in Wine, get colors, corners and sizes that fit.
- **Several screens, scaling and HDR**

## From a terminal

Programs that you start from Terminal find the display by themselves. Anywhere else, set these two variables. BYO/OS writes their values to its log when it starts.

```sh
WAYLAND_DISPLAY=byo-0 DISPLAY=:1 gimp
```

## On a Mac

The part that runs Wayland and X11 apps needs Linux. It isn’t there if BYO/OS runs in a window on macOS.

For how this is made, see [Wayland and X11](/developers/reference/wayland/).
