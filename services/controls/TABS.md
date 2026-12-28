# Tabs of a window

A `tab-view` has the documents of a window as tabs, as in a browser. For the pages of a form or of settings,
there is `tabs`, see [CONTROLS.md](CONTROLS.md).

```
+tab-view docs new overview detachable class="w-full flex-1 min-h-0" {
  +tab t1 label="Shopping.md" icon="sf:doc.text fd:text-x-generic" { …what is in it… }
  +tab t2 label="Letter.md" edited { … }
}
!select 0 t2 seat=compositor:seat
!close 0 t1 seat=compositor:seat
→ -tab t1
!new 0 docs seat=compositor:seat
→ @tab-view docs { +tab t3 label="Untitled" { … } } .step docs to=t3
```

The app says which tabs there are. All of them exist all the time, and only the active one is shown. The bar is
hidden if there is only one tab.

## The view

| Prop | Meaning |
|---|---|
| `new` | A button for a new tab, which is also in the menu |
| `overview` | A button that shows all tabs at once |
| `variant=bubble` | The active tab is a bubble, like the buttons of a [toolbar](TOOLBARS.md). See below |
| `solid` | With that, the bubbles stand out from anything, as they are on top of a picture or so |
| `orientation=vertical` | The tabs are in a sidebar, which is `sidebar-width` wide (200) |
| `bar=always`, `bar=never` | There is a bar even for one tab, or none at all, such as in full screen |
| `detachable` | Tabs can be dragged out of the window, and into others of the app that have this |
| `group` | Tabs only get into views with the same one, such as private windows of a browser. Without it, into all that have none |
| `pinnable` | The menu has “Pin Tab” |
| `active` | The ID of the tab that is shown |
| `order` | The IDs of all tabs, such as `"t2 t1"` |
| `shared` | All tabs show the same thing, see below |
| `window` | The `app-window` that it is in, if the app has several with tabs. The [Window menu](../DESKTOP.md#edit-and-window) of that has all that one can do with them |
| `class` | Where it is. It needs a size of its own |

If the app says `active` or `order`, only it can change them: it answers `!select` and `!move` with a patch.
Otherwise the view remembers by itself, and tells the app all the same. New tabs are the last ones, and
stay in the background until the app says otherwise, with `active`, or with `.step docs to=t3`.

### Next to a toolbar

With `variant=bubble`, the bar goes on with the toolbar that it is next to: it has no background and no lines, and the
buttons at its end are bubbles, too. The other tabs are only text, with something faint behind the one that the pointer is on.
If another tab is chosen, the bubble glides there. Elsewhere, such as in the middle of a page, tabs look better without it.
Themes with `tab-look=folder` show the same tabs everywhere. The names of [skins](../../assets/themes/THEMES.md#names-of-skins) begin with
`document-tab-bubble`.

## Tabs

| Prop | Meaning |
|---|---|
| `label` | The title. It is cut off if there is no space |
| `icon` | The name of an [icon](../icons/ICONS.md) |
| `image` | A picture instead, such as `"$img(3)"` |
| `loading` | The icon fades in and out |
| `sound=playing`, `sound=muted` | A loudspeaker that mutes it |
| `edited` | A dot instead of the cross until the pointer is on it, as something isn't saved |
| `pinned` | Only the icon, before all others. It can't be closed |
| `fixed` | It can't be closed |

## Events

All have the `seat`.

| Event | To | When |
|---|---|---|
| `!select` | tab | It should be shown, or already is, if the app doesn't say `active` |
| `!close` | tab | It should be closed. The app removes it, or asks first |
| `!move index= order=` | tab | It has another place. `order` has all of them |
| `!pin pinned=`, `!mute muted=` | tab | The app sets `pinned` or `sound` |
| `!detach x= y= token=` | tab | It was let go outside, or should go to a window of its own, which gets the [`token`](../windows/WINDOWS.md#tokens). `byo_kit` does that by itself. From the menu, there is no place |
| `!new` | view | The app adds a tab |
| `!attach tab= index=` | view | A tab from another view of the same app was dropped here. The app moves it |
| `!overview open` | view | All tabs are shown at once, or without `open`, not any more |

If the active tab is removed, the one after it takes its place, or else the one before, and gets `!select`.

## Dragging tabs

Within the bar, a tab moves along it, and the others make space. If the view is `detachable`, it leaves the bar once the pointer is 32 px
away from where it was pressed:

- It grows into a small picture of its window at the pointer, with its title and the page, live. The others close the gap.
- Over a bar that it can go to, its own or that of another window, it is a tab again, and the others make space for it.
- Let go there, it is moved with `!move` or `!attach`. The space stays until the app has put it there.
- Let go elsewhere, there is a `!detach` with a token, and the window with that, however long it takes, [comes out of the
  picture](../windows/WINDOWS.md#where-windows-come-from). The picture stays until the tab is gone from its old view, so there is always something to see.
- With Escape, it goes back to its place. If the app hasn't done anything with it after 1.5 seconds, too.

Apps do nothing for any of this. They only have to do what they are told at once, best in one batch. With `reduced-motion`, things are where they
belong at once, and only fade, and with `tab-look=folder`, there is nothing in between.

## Shared content

With `shared`, the slot `::content` is what is shown for all tabs, and the app changes it with `!select`. This is for
apps that have only one view of what is in it, or where one for each tab would be too much. What is in a tab itself is
then only its picture in the overview, such as an `image` or a `thumbnail`:

```
+tab-view places shared overview {
  +tab t1 label="Documents" { +icon t1-icon name="sf:folder fd:folder" size=64 }
  +tab t2 label="Music" { … }
  ::content { +file-browser files path=/home/ana/Documents }
}
```

## The overview

It has a small picture of each tab, and a field to search for titles. The pictures are the pages themselves, so they are
always as they would be, and nothing has to be drawn for them. An app that stops drawing what nobody sees can go on with it
between `!overview open` and the next `!overview`, or leave the last picture there. Enter shows the first that was found. Escape closes it.
Its field has the focus as long as it is open. With `new`, there is also a button for a new tab.

When it opens, the page gets smaller until it is the picture in its place, and the others fade in. The one that is chosen
becomes the page in the same way. All of that can turn around on the way. Pages keep their size, and are only
scaled, so an app doesn't have to draw them again, and nobody can click on what is in them until they are there. That takes about
0.3 seconds, but apps hear of it at once. A new tab that becomes the active one while the overview is
open comes out of that button, and closes it. With `reduced-motion`, things only fade, and with `tab-look=folder`,
there is nothing in between.

## Keys

| Key | |
|---|---|
| ⌃⇥, ⇧⌃⇥, ⌃Page Down, ⌃Page Up, ⇧⌘], ⇧⌘[ | The next one, and the one before |
| ⌘1 to ⌘8 | One of the first eight. Also with ⌃ |
| ⌘9 | The last one |
| ⇧⌘\ | The overview |

With [keyboard navigation](CONTROLS.md#keys), Tab also goes to the bar. Arrows show other tabs then, and the bar keeps the focus.

When another tab is shown in another way, or the overview is closed, the view itself takes the focus, so the keys go on working, and
nothing is typed into a page that nobody sees. An app that wants it in the page, such as in its text, sends `.focus`
when it gets `!select`, or `!overview` without `open`, and not before. `autofocus` isn't enough for that.

The view gets those that nobody in it wants, so they only work if the focus is in it. An app that has it elsewhere, or
wants them in its menus, sends these instead:

```
.step docs by=-1
.overview docs
```

`.overview` opens the overview, or closes it if it is open. With `open` or `open=false`, it only does the one or the other.

The menu Window has these, too, with “Move Tab to New Window” and “Merge All Windows” if the view is `detachable`. For the
latter, there is an `!attach` for each tab of the other windows.

A new tab and closing one have no keys here, as those belong to the menus of the app, with ⌘T and ⌘W.

The middle button closes a tab, and the right one opens a menu of it.
