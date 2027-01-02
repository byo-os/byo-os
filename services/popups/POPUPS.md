# Menus that open somewhere

An app that wants to show a menu makes a `popup` with the items in it:

```
+popup actions at=save seat=compositor:seat {
  +menu-item rename label="Rename…" shortcut=F2
  +menu-item sort-line type=separator
  +menu-item by-name label="By name" type=radio checked
  +menu-item more label="More" { +menu-item info label="Properties" }
}
```

`byo-popups` draws it in front of everything, and has the focus of that seat until it is closed.
What had it before has it again then.

| Prop          | Meaning                                                            |
|---------------|--------------------------------------------------------------------|
| `at`          | An object that it is about, such as a button. It is below that, or above if there is more space |
| `x`, `y`      | Or a point of the screen, as in `client-x` and `client-y` of events |
| `menu`        | A `menu` object with the items, if they aren't in the popup. It can belong to someone else, such as that of a [tray icon](../DESKTOP.md#tray-icons) |
| `seat`        | Who it is for, from the event that it is the answer to             |
| `bar`         | The titles of a menu bar that `at` is one of, see [below](#menu-bars) |
| `min-width`   | In pixels. `match-width` makes it at least as wide as `at`          |
| `choice` | Flag: it is what opens below a `select`. Themes can make that a list, with `select-look` |
| `window`      | The window that the menu is about. `!activate` has it, too          |
| `app-items`   | Flag: what the [menu of the app](../DESKTOP.md#settings-quit-and-about) has is in these menus, as that isn't shown itself |
| `stays`, `title`, `closes` | See [below](#menus-that-stay)                         |
| `passive`, `current` | See [below](#while-someone-types)            |
| `titles`, `from-y` | See [below](#titles-from-the-top)                             |

The items are as in [`DESKTOP.md`](../DESKTOP.md#menus). `danger` is a flag for those that can't
be undone.

```
!activate 0 rename seat=compositor:seat from="80 40 60 28"   someone chose this
!open-menu 0 more seat=compositor:seat        opened a submenu, which can be filled now
!close 0 actions reason=done                  it isn't shown any more: `done` or `dismissed`, with `x` and `y` if someone pressed there
```

`from` is where the button or title is that has opened the menu, if there is one: `x y width height`. What the item opens can
[come out of that](../windows/WINDOWS.md#what-was-pressed).

`!activate` goes to whoever made the item, before `!close` to whoever made the popup, who
destroys it. To show it again, make it again with `+`.

An item with `type=menu from=file` opens the menu or item that `from` names, wherever that is and whoever made it. What is
chosen there is told to the owner of the item, as always. The button that stands for a whole menu bar has such items.

One with `type=item from=quit` is the item that `from` names, as it is now, and choosing it is told to that one's owner. If it is
gone, nothing is there. A popup with `menu`, and an item with `type=menu`, can have items of their own, too, which come after those of the menu:

```
+popup file-menu menu=notes:file at=file-title {
  +menu-item line type=separator
  +menu-item quit type=item from=menus:app-quit
}
```

`byo-windows` has the items of the menu with the name of the app at the end of others with that.

Arrow keys, Home, End, Enter and Escape work, as do first letters.

To get to an open submenu, the pointer goes over other items, as few people go straight to the
side first. That doesn't change anything as long as it moves inside the triangle between where it
was and the two corners of the submenu on that side. If it leaves that, the item below it is
the current one at once, and if it stops there, after 300 ms.

If `appearance` has `menu-look=plain`, menus aren't like glass. With `menu-signs=always`, all of them have space for
check marks. The rest of their look is in the skins of the
[theme](../../assets/themes/THEMES.md).

The views of a menu have `for`, with the IDs of the `popup`, of its `window` and of what it is `at`. So whoever sees what is on the screen, such as
the [tools for agents](../assistant/ASSISTANT.md#tools-for-agents), knows which app it belongs to.

## On phones

- A submenu takes the place of its menu, and has a row at its top that goes back. It opens by a press, not by pointing at it.
- All menus are next to what they are about, or where the finger is, but not below it. They are never wider than the screen, and long labels are cut off.
- They stay clear of whatever has a [`reserve`](../windows/WINDOWS.md), such as the status bar and the keyboard, and of the bar at the bottom. If there isn't enough space, they scroll.
- Keys aren't shown.

With a phone next to a monitor, that depends on the screen that a popup is on: `screen`, if it has that, or else that of what it is next to, or
of the pointer. What is drawn has `device` then, so that classes such as `phone:` fit that screen, too.

A finger that has opened a menu doesn't have to be lifted:

- The item below it is marked, and lifting it there chooses that. Next to all items, the menu stays, and one can press something in it. So it does if the finger was only pressed.
- After 0.3 seconds on an item with a submenu, that opens in its place. The same goes for the way back. What is below the finger then only counts once it has moved.
- Close to the upper or lower end of a menu that is longer than it can be, it scrolls.

Whoever makes a popup does nothing for that, but has to make it when something is pressed, not when it is released. For buttons, there is
[`opens-menu`](../controls/BUTTONS.md). The compositor sends what a finger does to whatever is in front, and that is the popup as soon as it is there.

### Titles from the top

```
+popup menus titles y=44 from-y=20 window=notes:w seat=compositor:seat {
  +menu-item t0 label=Notes type=menu from=menus:app strong
  +menu-item t1 label=File type=menu from=notes:file
}
```

With `titles`, the items are titles in a row, as in a menu bar. `byo-panel` makes one for the menus of an app on a phone. The titles come from the top of the
screen to `y`, together with the finger that was at `from-y` when it was pressed. The menu of a title is below it, and opens when a finger is on the title. Those that are
pulled down less than half way go back up. After a short press, or if nobody moves the finger, they come by themselves, without a menu: that opens once
someone presses a title, or goes to one. `strong` is for the
name of the app.

If the row is wider than the screen, it is cut off at the ends:

- While a finger that has pulled it down is at its height, or above it, the row slides. At the left of the screen, one is at its start, and at the right at its end, so
  each title can be reached without lifting the finger. It takes about 0.1 seconds to get there. Which menu opens depends on where it goes, not on where it still is.
- Below the row, it stands still, and nothing is between a title and its menu.
- Otherwise, it scrolls like everything else. A title that is pressed, or that one gets to with the arrow keys, is scrolled into sight.

## Menu bars

```
+popup file-menu menu=file at=file-title bar="file-title edit-title view-title"
!switch 0 file-menu to=edit-title seat=compositor:seat
```

When the pointer goes to another title, or someone presses the left or right arrow key where
there is no submenu, the owner gets `!switch`. It then destroys the popup, and makes that of the
other title. `menu` can be an item, too, whose submenu is shown. If it has the flag `submenu`, it
gets `!open-menu` first.

## Menus that stay

A popup with the flag `stays` is there until its owner destroys it, with its corner at `x` and `y`. It has a title, `title` or the
label of its `menu`, and people move it by that. It never has the focus, whatever is behind it can be used, and choosing something
doesn't close it. Its submenus open if one presses an item, and have a title, too. Pulling one away by it tears it off:

```
+popup main x=8 y=40 title=Notes stays { +menu-item one label=File type=menu from=notes:file }
!tear 0 main menu=main x=120 y=60          it was moved there
!tear 1 main menu=notes:file x=400 y=200   someone wants this submenu to stay there
!close 0 torn reason=dismissed             someone has closed it, which needs the flag `closes`
```

The owner makes another popup with `stays` for a submenu, and remembers where they are, if it wants to. The panel does that for
`menu-bar=vertical`.

## While someone types

A popup with the flag `passive` never has the focus either. It shows what suits something that is being typed, next to the field that `at` says, and never over it or
below a keyboard on the screen. Its owner has the keys, and says with `current` which item is marked:

```
+popup found at=city match-width passive current=berlin { +menu-item berlin label=Berlin +menu-item bern label=Bern }
@popup found current=bern
```

Pressing an item tells its owner with `!activate`, as always, but the popup stays until its owner destroys it. Programs don't have to do this themselves: the
[`combo-box` and `token-field`](../text/FIELDS.md) do.

## One of several values

For a button that shows one of several values, the controls daemon has `select`:

```
+select size value=m options="s=Small\nm=Medium\nl=Large"
!change 0 size value=l
```

`options` has one per line: a value, and what it is called. The app sets `value` to the new one.
Without `value`, `default-value` is the first one, and the control remembers what is chosen.
`placeholder`, `disabled`, `width` and `class` are as for others.
`icons` has a line with the icon of each, see [`CONTROLS.md`](../controls/CONTROLS.md#icons).
