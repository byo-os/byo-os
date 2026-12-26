# Commands

⇧⌘P (Meta+Shift+P) opens a field that finds everything that the active app can do, whatever kind
of app it is: all that is in its menu bar is there without the app doing anything, also for GTK and
Qt apps, and for those that only have menus from [`byo-menus`](../../services/menus/MENUS.md). The standard
menus Edit and Window are there, too, and Copy is about what had the focus before the field opened. What
was used last comes first. `byo-settings write commands shortcut "F1"` is for other keys.

Apps can add what isn't in a menu, such as places to go to:

```
+commands go window=main title="Go to" {
  +command go-home label="Home" detail="/home/ana" icon="mime:inode/directory" keywords="start"
}
!activate 0 go-home seat=compositor:seat
```

| Prop of `commands` | |
|---|---|
| `window`   | The `app-window` that they are for. They are only there while it is active |
| `app-id`   | Or all windows with this one. Without either, they are there everywhere |
| `title`    | What they have in common |
| `asks`     | The app wants to know what is typed, see below |

A `command` has a `label`, and can have a `detail`, `icon` (names as for
[`icon`](../../services/icons/ICONS.md), or an image), `shortcut`, `keywords` and `checked`.

For things that are too many to list, `asks` has the app find them:

```
!query 3 go text="/us" seat=compositor:seat
→ -commands go +commands go window=main title="Go to" asks { +command go-0 label="usr" … }
```

What it answers is shown even if it doesn't look like what was typed. It can take its time. Files
finds folders this way: type `/usr/sh` or `~/Doc`.
