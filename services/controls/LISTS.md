# Lists

The controls daemon owns `list-view` and `grid-view`. They place items, know which are
selected, and handle the mouse and keyboard. They can be of any length: an app only makes
the items that can be seen, or soon will be.

```
+list-view files count=100000 item-height=28 selection=multiple class="flex-1" {
  +list-item f0 index=0 { +text f0-name content="Documents" }
  +list-item f1 index=1 { +text f1-name content="Music" }
}
```

## Props

| Prop | Of | Meaning |
|---|---|---|
| `count` | both | how many items there are, not how many objects |
| `item-height` | both | in pixels, the same for all. 28 in lists, 112 in grids |
| `item-width` | `grid-view` | at least, 112 by default. As many as fit are next to each other |
| `selection` | both | `none`, `single` (default) or `multiple` |
| `selected` | both | what is selected, see below. Counts only when it changes |
| `draggable` | both | `!dragstart` tells the app if someone drags an item |
| `events` | both | `"focus, blur"` for those. All others come anyway |
| `class`, `width`, `height`, `autofocus` | both | as on views. A `list-view` has `p-1.5` around its items, unless the class has another |

A `list-item` has its place as `index`, from 0, and a `class` for what is in it. With the flag
`editing`, it doesn't look selected, such as while someone gives it another name. Its size and
background are up to the list. It has to be directly in the list. What is in it can be anything.

Sets of items are ranges with spaces between them, `"0-4 7 12-90"`, or `all`. So `selected`
stays short even if someone selects a million items.

At the end, there is as much space as the [safe area](../../system/compositor/SAFE_AREAS.md) says
is covered there.

The text of items is the app's, and with a [theme](../../assets/themes/THEMES.md), what is selected can be dark. So use
`skin-list-label` instead of `text-fg`, and `skin-list-detail-label` instead of `text-fg-muted`, with
`skin-list-label-selected` or `skin-list-detail-label-selected` after it if the item is selected:

```
+text name class="text-sm skin-list-label skin-list-label-selected" content="notes.md"
```

## Tables

With `columns`, a `list-view` is a table, with a header. What an item has in a column is in a slot
with its name:

```
+list-view files count=2 sort=name columns="name=Name 240
size=Size 90 right
kind=Kind" {
  +list-item f0 index=0 { ::name { +text n0 content="a.txt" } ::size { +text s0 content="2 kB" } }
}
!sort 0 files column=name descending seat=compositor:seat
!columns 0 files widths="name=310 size=90 kind=120"
```

Each line has the name and label, how wide it is (120 without that), and `right` for numbers. The
last column gets the rest. People can change the widths, which stay that way until the list is gone. An app
that wants to keep them for longer saves what `!columns` says, and puts it into `columns` next time.

The app sorts: it answers `!sort` with other items, and with `sort` and `descending` for the arrow.

## Events

| Event | Meaning |
|---|---|
| `!range` | `first`, `last`: make the items from one to the other. Others can go |
| `!select` | `selected`: all that are now, `current`: the last one, and the `seat` |
| `!dragstart` | `index`, `seat`: the app makes a [`drag`](../../system/compositor/CLIPBOARD.md#dragging) with what is selected |
| `!open` | `index`: double-clicked, or Enter |
| `!focus`, `!blur` | `seat`: the keyboard is in the list, or not any more. Only if `events` has them |

`!range` includes a screenful more on both sides, and comes again before that is used up.
An app answers with one batch that destroys items that it doesn't need and adds the others:

```
!range 3 files first=40 last=95
→ -list-item f0 -list-item f1 @list-view files { +list-item f40 index=40 { … } … }
```

If other data takes the place of the old, the app changes the items by itself, for the range
it was last asked for. Changing `count` is enough for the list to ask if there are more.

## Messages

`.select files selected=7` selects, and scrolls there if it can't be seen. No `!select` comes
back. `.reveal files index=7` only scrolls. `.focus files` works as for views.

## Input

Click, Shift+click and Ctrl+click, arrows, Home, End, Page Up and Down, all with Shift,
Ctrl+A and Enter. “Select all” in the [Edit menu](../DESKTOP.md#edit-and-window) works, too. A press next to the items selects nothing. Another button than the first
one selects the item only if it isn't yet, so a menu can be for all of them; it isn't handled,
so an app gets it if it listens on the item's content or on something around the list. The same
goes for keys that mean nothing to a list, such as letters or, in a tree, left and right.

## Limits

All items have the same size. Beyond 8 million pixels (285,000 items of 28), the rest can't be
reached by scrolling. Seats share a selection. Dragging doesn't select.
