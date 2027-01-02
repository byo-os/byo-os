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
| `item-height` | both | in pixels, the same for all. 28 in lists, 112 in grids. Up to 28, it is a line, and lower in [themes](../../assets/themes/THEMES.md) whose `item-size` is, unless there is the flag `exact` |
| `item-width` | `grid-view` | at least, 112 by default. As many as fit are next to each other |
| `selection` | both | `none`, `single` (default) or `multiple` |
| `selected` | both | what is selected, see below. Counts only when it changes |
| `draggable` | both | `!dragstart` tells the app if someone drags an item |
| `swipe`, `swipe-start` | `list-view` | buttons that come out if someone [swipes a row](#swiping-rows). An item can have its own |
| `sections`, `letters`, `headings` | both | where [letters](#letters-at-the-side) begin, and whether they are at the side |
| `tree` | `source-list` | things can be far in others, so they aren't in bands if the interface goes [from top to bottom](../../system/compositor/VERTICAL.md#interfaces) |
| `tap=open` | both | on a phone, a tap also sends `!open`, as nobody double-clicks there |
| `refreshes`, `refreshing` | both | [pull to refresh](CONTROLS.md#pull-to-refresh) |
| `events` | both | `"focus, blur"` for those. All others come anyway |
| `class`, `width`, `height`, `autofocus` | both | as on views. A `list-view` has `p-list` (6 px, 12 on a phone) around its items, unless the class has another. Paddings scroll with the items, and the header of a table goes over them |

A `list-item` has its place as `index`, from 0, and a `class` for what is in it. With the flag
`editing`, it doesn't look selected, such as while someone gives it another name. Its size and
background are up to the list. It has to be directly in the list. What is in it can be anything.

Items get to another place at once, unless they have `moves`, which is a
[`transition`](../../system/compositor/LAYERS.md) such as `"left 280ms ease-out, top 280ms ease-out"`. The app takes it away
again once they are there, or they would lag behind if the list gets another size. A new one with `from=3` comes out of the place of the
item 3, small at first, as files do from a stack. For that, `moves` needs `translate-x`, `translate-y`, `scale` and `opacity`, too.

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

On a phone, a table that is wider than the screen has no header. The first column has a line of its own in each row, and the next two are
smaller below it. The others aren't shown, so put what matters first. Rows are at least 60 px high then. As nobody can press a header there, sorting
also has to be in a menu.

The app sorts: it answers `!sort` with other items, and with `sort` and `descending` for the arrow.

## Lists of a sidebar

What one chooses from in a sidebar, such as folders, places or pages, is a `source-list`. An app says what is in its rows, and the
controls daemon draws them, so they look the same everywhere, with the sizes and paddings of the theme and the skins `side-item` and
`side-item-selected`. It fits below a field with `px-sidebar` around it.

```
+source-list places count=4 selected=1 class="flex-1 min-h-0" {
  +source-item p0 index=0 heading collapsible label="Places"
  +source-item p1 index=1 icon="fd:user-home" label="Home"
  +source-item p2 index=2 icon="fd:folder" label="Inbox" count=12
  +source-item p3 index=3 icon="fd:drive-removable-media" label="Stick" action="Eject" action-icon="sf:eject"
}
!select 0 places selected=2 current=2 seat=compositor:seat
!press 0 p3 seat=compositor:seat
```

It has `selected`, `draggable`, `autofocus` and `class`, the same events and the same messages as a
`list-view`. With `count`, `!range` asks for all items at once, which isn't needed if an app makes them anyway. `!select` also comes if someone presses what is selected already, as this may lead
back to the content in a narrow window. With `focusable=controls`, pressing it doesn't take the focus away from the content.

| Prop of a `source-item` | Meaning |
|---|---|
| `index` | its place, from 0. The items also have to be in this order |
| `label`, `detail` | what it is called, and a second line |
| `icon` | names as for an [`icon`](../icons/ICONS.md) |
| `count`, `badge` | a number at the end, which is fainter, or stands out |
| `action`, `action-icon` | a small button at the end, which sends `!press` for the item |
| `level` | how far in it is, in a tree |
| `heading` | only a title, which nobody can select. Without a `label`, it is a bit of space between two groups |
| `collapsible`, `collapsed` | of a `heading`: a press hides what is below it, up to the next one. The heading gets `!change collapsed=`, so an app can also leave out these items, if there are many |
| `editing` | it doesn't look selected, as someone changes its name |
| `highlighted` | what someone drags would go there |
| `disabled` | nobody can select it |

| Slot | Instead of |
|---|---|
| `::start` | the icon, such as for a `checkbox` or a color |
| `::label` | the label, such as for a `text-field` while someone changes the name |
| `::end` | nothing. It is at the end, also in a `heading`, where a button there needs `ml-auto` |
| `::_` | nothing. A view with `absolute inset-0` there is above the rest for the pointer, so it can take what someone drops, or open a menu. If the app doesn't handle a press, the list does |

What is above such a list, such as a field to search in it, belongs into a view with the class `byo_kit::split::ABOVE_LIST`, and the field into
`split::search_row`. It is as high as a toolbar then, which it is next to, and its edges are those of the list, in all themes.
With another column at its left, it is `search_row_beside`.

If the interface goes [from top to bottom](../../system/compositor/VERTICAL.md#interfaces), that is at the left of the list, which needs the class `split::LIST_AREA` on the view around both. A
`source-list` has its items in bands then, and so does a `list-view` that is much higher than wide. Any other `list-view` has one row of them, and scrolls to the side. Apps hear the same as
always: `item-height` is how much space an item takes from line to line, and `!range`, `!select` and so on don't change.

## Letters at the side

A list in alphabetical order can have its letters at its right edge, as on an iPhone. A finger or the pointer that goes along them gets to
each one at once. The app only says where they begin, so this works for lists of any length, also for a `grid-view`:

```
+list-view people count=240 item-height=44 sections="0 #
2 A
31 B
31 C
58 D"
```

Each line has the index of an item, and what is shown, which is a letter or another short sign of any script. They are in the order of the list.
One that begins where the next does has no entries, and goes to that. One can also begin at `count`, which is the end. If the list has
headings as items, that is where they are, and with the flag `headings`, keys that move the selection go past them.

| `letters` | |
|---|---|
| `auto` | On a phone, and elsewhere once a finger has pressed something in the list. The default |
| `always` | Also for the mouse. For long lists that people mostly look through, such as all apps |
| `never` | Not at all |

On a Mac, lists don't have this, as one can type there. So `auto` leaves it out with a mouse, where the scroll bar does the same.

They are only there if there are at least two, and if the list is longer than what one sees. Tables don't have them. The items get narrower by 20 pixels then, so neither
the scroll bar nor the buttons of a [swiped row](#swiping-rows) are below the letters. If there isn't enough space for all, there are dots
for some, which one can still get to. A finger covers what it is on, so the letter is also shown larger next to it. The app hears nothing of
it but `!range`, and nothing is selected.

With `sections`, ⌥↓ and ⌥↑ select the first one of the next letter that has entries, or go back, whether one sees the letters or not. While someone searches, leave
`sections` out, as the order is another one then.

In Rust, `byo_kit::letters` makes the prop: `letters::sections(names)` from the names of all items in their order, or `letters::Sections` if some
items are headings. `letters::letter(name)` is the letter that a name is below, without accents, and `#` for all that begin with something else.
If any name begins with a Latin letter, all from A to Z are there. Of other scripts, there are those that names begin with. In Korean, that
is the consonant.

## Swiping rows

A row can have up to three buttons at each side, which come out if someone moves it: with a finger, with two fingers on a touchpad, and on a phone also
with the mouse.

```
+list-view mails count=40 swipe="delete=Delete,sf:trash fd:user-trash,danger
flag=Flag,sf:flag fd:flag" swipe-start="read=Mark as Read,sf:envelope.open fd:mail-read" { … }
!press 0 mails action=delete index=7 seat=compositor:seat
```

`swipe` has those at the end of a row, which one sees by moving it to the left, and `swipe-start` those at its start. Each line has a name, the label, an icon, and
`danger` for what can't be undone. The first one is at the edge, and swiping far does it at once. If that is one with `danger`, the row
stays away until the app takes it out of the list, and comes back after 1.5 seconds if it doesn't.

Only one row is open at a time. Pressing anything else in the list, or scrolling it, closes it. Whatever a swipe does also has to be in
the context menu, as not everyone finds it.

## Events

| Event | Meaning |
|---|---|
| `!range` | `first`, `last`: make the items from one to the other. Others can go |
| `!select` | `selected`: all that are now, `current`: the last one, and the `seat` |
| `!dragstart` | `index`, `seat`: the app makes a [`drag`](../../system/compositor/CLIPBOARD.md#dragging) with what is selected |
| `!open` | `index`: double-clicked, or Enter. `from` is [where the item is](../windows/WINDOWS.md#what-was-pressed), unless it was a key |
| `!press` | `action`, `index`, `seat`: a button of a [swiped row](#swiping-rows) |
| `!refresh` | `seat`: someone has [pulled](CONTROLS.md#pull-to-refresh) it down |
| `!focus`, `!blur` | `seat`: the keyboard is in the list, or not any more. Only if `events` has them |

`!range` includes one and a half screenfuls more on both sides, and comes again once half of that is used up.
There is only one at a time: the next one comes once the app has acknowledged it and the first and last of
these items are there, and is about where the list is by then. So nobody has to make items for all places that
someone has only scrolled past. After a jump, the first one is only about what is seen, and another one follows.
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
Ctrl+A and Enter, and ⌥↑ and ⌥↓ with [`sections`](#letters-at-the-side). “Select All” in the [Edit menu](../DESKTOP.md#edit-and-window) works, too. A press next to the items selects nothing. Another button than the first
one selects the item only if it isn't yet, so a menu can be for all of them; it isn't handled,
so an app gets it if it listens on the item's content or on something around the list. The same
goes for keys that mean nothing to a list, such as letters or, in a tree, left and right.

On a phone, and with a finger in a list that has `swipe`, a row is selected when it is released, as someone may only want to scroll or swipe. Holding one is the same as pressing it with the
right button, so it opens the context menu. Rows can't be dragged on a phone.

## Limits

All items have the same size. Beyond 8 million pixels (285,000 items of 28), the rest can't be
reached by scrolling. Seats share a selection. Dragging doesn't select.
