# Widgets of a platform

What daemons and backends say to each other about `native` objects. [`PLATFORMS.md`](PLATFORMS.md#the-two-looks) says why there are any.

```
+native-widgets widgets types="button checkbox slider"          the backend, once, before anything else if it can
+native app_-save-root widget=button label="Save" variant=primary default focusable=controls events="keydown,keyup,focus,blur"
!press 0 app_-save-root seat=host:seat from="80 40 60 28"       the widget was pressed
```

`types` are names from the tables below, with spaces between them. Only the compositor may make this object. It can change it with `@`, or take it away with `-`: everything is drawn again then.
With several of these objects, only what all of them have counts. `look=byo` in `appearance` is as if there was none.

The object also says what people have chosen in the system around the app, if the backend knows it: `color-scheme` is `dark` or `light`, and `accent` a color such as `#3584e4`. With GTK and Qt,
`icon-theme` is the name of the system's theme, for both [icons and symbols](../services/icons/ICONS.md#themes). `byo-settings` puts these into
`appearance`, unless someone has chosen something else for our apps, and daemons only look there. With our look, a backend leaves the accent color out. A backend must not say what it has made of `appearance` itself.

## For all of them

| Prop | |
|---|---|
| `widget` | Which one it is. The ID stays the same if this changes, and also if the object becomes a `view` |
| `class` | Only for layout: sizes, margins, `flex-1`, `self-…`, `order-…`, `absolute`, `left-…`, `hidden` and so on, also `md:…` and `phone:…`. No paddings, colors, text sizes or skins |
| `label` | What one can read on it or next to it. Those with options and a `stepper` have none, but an `aria-label` |
| `aria-label` | What it is called for screen readers, if that is something else than `label` |
| `tooltip` | A hint while the pointer is on it |
| `size` | `sm`, `lg` or `xl`. Without it, the usual one. A platform with fewer sizes takes the closest |
| `disabled` | A flag. It takes no input |
| `focusable`, `focus-group`, `events` | For the engine, as with a `view`. The events in the tables below come without being in `events` |

- **Flags** are there without a value, or not there. Numbers are plain, such as `0.5`. A prop that isn't there has the meaning that the table says, or none. Ignore props that you don't know.
- **`options`** has a line for each: `value=label`. Only the first `=` counts, and every line has one. In a `select`, a line that is only `-` is a separator.
- **Icons** are names for an [`icon`](../services/icons/ICONS.md), with spaces between them, such as `sf:xmark fd:window-close`. Take the first that the platform has (`sf:` on Apple's, `fd:` with GTK and Qt), or
  say that there is none: with `Input::Widget`, `event: "no-icon"`, and as props the `icon` and the `size` that one would have. Only do that if one misses it, as there are no words, or others next to it have one.
  The daemon then puts one of ours into the widget, and the widget gets the flag `drawn-icon`: leave space for an icon in the same place, but draw neither that nor words instead.
- **Size**: without a size in `class`, the widget is as large as it wants to be. Tell the engine again if that changes, such as with another `label`.

### Events

Each has a sequence number for its type, `seat`, and gets an `!ack`, like those of a pointer. If the widget has been pressed with a pointer or finger, `from` says where it is on the screen: `x y width height`.

### What it shows

The props say what is on it. After an event, the daemon changes them, or it asks the app, which may say no. So:

1. The widget may show what someone has chosen at once.
2. The next `+` or `@` for it counts, whatever it says.
3. If none comes within a second after the `!ack`, it shows again what the props say.
4. While someone drags, `value` waits until they let go.

A change of props never causes an event.

### Keys

The engine has the focus. It sends keys to the daemon as with a `view`, which moves a slider and so on, so all of this is the same in both looks. `!ack` with `handled=true` means that it is done.
With `handled=false`, the widget may do something with it itself, such as a `select` that opens. So a key never gets to both. The widget shows the focus ring of its platform while the engine says that
it has the focus.

## From the controls daemon

| `widget` | Props | Events |
|---|---|---|
| `button` | `label`, or `icon` with an `aria-label`, or both: the icon is before the label then, or left out if the platform has no such button. `variant`: `primary` (the most important one), `danger` (destroys something), `plain` (no border), or none for an ordinary one. `default`: Return presses it. `pressed`: it looks held. `focused`: it has a focus ring, although the focus is elsewhere. `opens-menu`: send `!press` as soon as the pointer is down | `!press` |
| `checkbox` | `label`, `checked`, `mixed` (neither on nor off, then `checked` isn't there) | `!change checked=true` or `false`. A press on a `mixed` one is `true` |
| `switch` | `label`, `checked` | `!change checked=` |
| `radio-group` | `options`, `value` (none is chosen without it), `inline`: next to each other | `!change value=` |
| `segmented` | `options`, `value` | `!change value=` |
| `select` | `options`, `value`, `placeholder` if there is no `value`, `icons` (a line for each option that isn't a separator, which can be empty, or a picture such as `$img(3)`), `width` | `!change value=`. The menu is up to the widget, nobody is told about it |
| `slider` | `min`, `max`, `value`, `step` (any value with `0`), `label` above it at the start, `text` above it at the end, `mark` (a value with a line), `ticks` (how many lines, evenly), `from` (it is filled from this value instead of `min`) | `!input value=` while it is dragged, then `!change value=` once. Send values as they are: the daemon rounds them to steps, and has `mark` attract them |
| `stepper` | `value`, `text` (what is shown between or next to the buttons, with its unit; nothing without it), `min` and `max` (no limit without them), `step` | `!change value=`, each time. If it can't hold a button down by itself, it sends one after 400 ms, and then every 60 ms |
| `progress-bar` | `value` from 0 to 1 (nobody knows how far it is without it), `label` above it at the start, `detail` above it at the end, `state`: `paused` or `error` | |

`!press` for a `checkbox` or `switch` also works, and turns it over, for a platform that only says that.

A `segmented` with too many options for a phone comes as `widget=select` if that is in `types`.

### What we still draw

These are always views, also if `button` is in `types`:

- buttons with `variant=row`, and those with `variant=bubble` unless `bubble` is in `types`, as well as a `select` with `variant=bubble`
- `share-bar`, `tabs`, `tab-view`, `list-view`, `grid-view`, `scroll-view`, `form-group` and `form-row`

Ordinary controls *in* these, such as a `switch` in a `form-row` or a `button` in an item of a list, are widgets. So a backend has to scroll, cut off and hide them with what they are in.

## Widgets with something in them

Other objects can be inside a `native`. They are laid out by us as in a view, from its `class`, unless the backend puts them somewhere else: with `Input::Place`, it says where an element is in its
parent, and how large, or that this is up to the element. It does so if the platform decides about it, such as what is in a toolbar or split view of its own. Everything else then follows by itself: pointers, menus
that open next to something, and what someone drags. It still has to draw all that is in it, and to pass on pointers from wherever that is now, with their place in the window.

What a backend can't do in some place, such as a toolbar of the system that is in the middle of a page, it leaves where our layout has it, and draws it with the style that is closest. Nobody is told.

### Toolbars

If `toolbar` is in `types`:

```
+native w_bar-root widget=toolbar title=Inbox back class="w-full h-safe-top-or-toolbar px-safe-top-or-toolbar flex-row …" {
  +view w_bar-row class="flex-row flex-1 …" {
    +native w_new-root widget=button toolbar icon="sf:plus fd:list-add" label="New Event" order=2
    +native w_steps-root widget=button-group toolbar label=Go separators {
      +native w_back-root widget=button toolbar spot=first navigation icon="sf:chevron.left fd:go-previous" label=Previous
      +native w_next-root widget=button toolbar spot=last navigation …
    }
    +view w_title-root class="flex-1 …" { … }
  }
}
```

| `widget` | Props | Events |
|---|---|---|
| `toolbar` | `title` and `back`: what is at the start while a `navigation-view` has only space for one page, and that one can go back. Only if `toolbar-title` is in `types`, as they are in the row otherwise. `solid`: it is on top of a picture | `!back` |
| `button-group` | `toolbar`, `label`, `separators`, `disabled`, `solid`, and `caption` if its `label` is to be seen below it. Most platforms draw nothing for it | |
| `button` with the flag `toolbar` | `icon`, `label`: with both, one only sees the icon, and the label is for screen readers and the `tooltip`. `caption`: the label is below it. `selected`: it stays down, as what it is about is there. `spot` in a group: `first`, `middle`, `last` or `only`, and `navigation` if all in there go back or forward. `overflow`: it shows what there was no space for. `tone`: `accent`, `danger` or `quiet`. `solid`. `opens-menu` | `!press` |

Everything in the row that is none of these is a view with what the app has there, such as a title or a field to search in. Things have an `order`, and are `hidden` if there isn't enough space for them, for which the daemon
goes by the width of the row. So a backend that puts them into a toolbar of its own also has to place the row.

The toolbar at the top of a window with `decorations=overlay` is the one of the window. On macOS, that is an `NSToolbar`, and on iOS a `UINavigationBar`. In GNOME and Windows, it is already in the title bar, as the
buttons of the window are next to it. All others are only a background, if the platform has one, with buttons in the style of toolbars.

### Bubbles

With `bubble` in `types`, `button` can have `variant=bubble`, outside of toolbars: it is above what is behind it, such as a map. `tone`, `solid` and `selected` are as above. Apple’s are of glass.

### Sidebars

With `navigation-view` in `types`:

```
+native w_split-root widget=navigation-view shows=both sidebar-width=240 min-sidebar-width=168 max-sidebar-width=432 resizable collapsible events=resize {
  +view w_split-side slot=sidebar class="…" { … }
  +view w_split-content slot=content class="…" { … }
}
```

| Prop | |
|---|---|
| `shows` | `both` next to each other, or only `sidebar` or `content`, as there is no space for more. Pages slide then |
| `first` | `content` if that is the page that the other one is above. It is the sidebar otherwise |
| `can-go-back` | There is a page before this one, so swiping leads to it |
| `collapsed`, `collapsible` | The sidebar is closed, and people may close it at its edge |
| `sidebar-width`, `min-sidebar-width`, `max-sidebar-width`, `resizable` | as in [`CONTROLS.md`](../services/controls/CONTROLS.md#sizes) |
| `side=right` | It is at the other side |
| `title`, `sidebar-title` | What the pages are called |

`!back` says that someone has gone back. The page is told with the next `shows`, or stays. `!change` has `collapsed=`, or `sidebar-width=` once someone has let go of the edge. Without `navigation-view`, all of that is ours.

With `tab-bar` in `types`, the tabs at the bottom of a phone are a `native widget=tab-bar` with `options`, `icons` and `badges` (a line for each), and `value`. `!change value=` says which one someone has chosen.

### Lists in sidebars

- With `source-item` in `types`, each row of a `source-list` is a widget in our own list. It has the `class` for its height, and gets pointers as if we had drawn it, so a backend only draws it.
- With `source-list` as well, the list is one, too, with the rows directly in it. The platform scrolls them, and places each. When `selected` changes, it scrolls there. It may send `!select index=` to the list, instead of passing pointers on to
  the rows.

| `widget` | Props |
|---|---|
| `source-list` | `selected` (ranges such as `0-2 5`), `alone`: it is a page of its own, so nothing looks selected |
| `source-item` | `index`, `label`, `detail` (a second line), `icon`, `count` (faint, at the end), `badge` (stands out, at the end), `level` (how far in, from 0), `selected`, `highlighted` (something is dragged over it), `disabled`, `heading`, `collapsible` and `collapsed` for headings. A `heading` without a `label` is only some space. `editing`: it doesn't look selected |

Our layout has boxes for what the widget draws, which are direct children of it, with a `slot`. The space for `level` and what the app has in the row, such as a button at the end, are next to them.

| `slot` | |
|---|---|
| `start` | The icon goes here, unless something is in it already |
| `label` | All the space that is left: `label` and `detail` at the start, `badge` and `count` at the end. Draw none of them if something is in it already, such as a field for the name with `editing` |

If texts in selected rows have another color, the look of the platform says that for what apps have in them, with the skin `side-item-selected-inside`.

## Containers

Each direct child of one of the following is an *island*, with `slot=<name>` that says where it belongs, and is placed by the backend. Several with the same `slot` are next to each other, in their order. An island with a `slot` that isn't known is left out, and logged.

```
+native app_-new-root widget=dialog title="New Folder" parent=windows:w {
  +view app_-new-content slot=content { … }
  +view app_-new-cancel  slot=cancel  { +native app_-no-root widget=button label="Cancel" }
  +view app_-new-confirm slot=confirm { +native app_-ok-root widget=button label="Create" variant=primary default }
}
```

**No daemon makes the following yet: they are planned**, and what is here may still change. Leave them out of `types` until then.

| `widget` | Props | Islands | Events |
|---|---|---|---|
| `dialog` | `title`, `parent` (the window that it is about), `modal` | `content`, and `confirm`, `cancel`, `danger`, `extra` with only buttons in them. The backend can place these islands, or make buttons of its own from each `native` with `widget=button` in them, and send `!press` for that object | `!cancel`: Escape, or closed in another way. It stays until the object is gone |
| `alert` | those of an [`alert`](../services/controls/ALERTS.md), with `default` and `cancel` always there | `content`, only if the app has put something into it | `!press button=<name>`, with `text` and `checked` as there |
| `menu` | those of a [`popup`](../services/popups/POPUPS.md) | none: its children are `menu-item` objects as there, which are only data | `!activate` and `!open-menu` for an item, `!close reason=` for the menu |
| `tabs` | `options`, `value` | one for each option, with its value as `slot`. All exist, one is shown | `!change value=` |
| `list-view` | `count`, `selected` (ranges such as `0-2 5`), `multiple`, `item-size` | the items that there are, with their number as `slot` | `!range from= to=`: which ones are needed. `!select selected=`, `!open item=` |
| `scroll-view` | `direction`, `scroll-x`, `scroll-y`, `refreshing` | `content` | `!scroll scroll-x= scroll-y=`, `!refresh` |

### The frame of a text field

If `text-frame` is in `types`, the text daemon draws the text of its fields, and the platform what is around it:

```
+view app_-name-root class="relative flex items-center w-full h-control px-field …" focusable … {
  +native app_-name-frame widget=text-frame class="absolute inset-0 pointer-events-none" focused
  +view app_-name-line … { … }
}
```

Its flags are `focused`, `disabled`, `read-only`, `multiline` and `search`, and `variant` is `bubble` in a toolbar, or `inline` if it takes the place of a name while someone changes that. It has no events, gets no pointers, and
says nothing to screen readers. How high fields are, and how far their text is from the edge, is in `look.toml` (`field-padding`). A field with `variant=plain` has no frame.

### Text without its frame

The opposite is `text-edit`. It can be in `types`, too, but isn't a `widget`: it is an object of its own, for browsers, where only an `<input>` gets the keyboard of a phone, autofill and input methods.
The text daemon still draws the frame of a `text-field`, its label and its buttons, and there is one of these where the text would be. Those with `rich` are drawn as always.

```
+text-edit app_-name-edit class="…" value=Ana revision=1 placeholder=Name focusable events="focus,blur,input,keydown" autofocus
!input 0 app_-name-edit value="Ana L" seat=host:seat
```

| Prop | |
|---|---|
| `class` | Its size and paddings, and what its text looks like. It has no background and no border of its own |
| `value`, `revision` | What is in it. That only counts if `revision` is another one than before, as `value` can be older than what someone has typed since |
| `placeholder`, `purpose`, `lang`, `enter`, `capitals`, `font-family`, `aria-label` | As in a [`text-field`](../system/compositor/INPUT.md) |
| `disabled`, `read-only`, `multiline` | Flags |
| `wrap`, `spelling` | `off` and `none` turn that off |
| `autofocus` | It gets the focus when it appears |

- `!input value=` says all that is in it, with every change. `!focus`, `!blur` and `!keydown` are those of a view. Enter in a field with one line is only told to the app, as `!change`.
- Messages for the field, such as `.focus` and `.select`, come to it.

What says this in the daemon is [`native.rs`](../services/text/src/native.rs).

## Adding one

A daemon asks `byo_kit::native::Native::has("…")`, and makes one object with the ID that the root of its own drawing would have. What comes back goes through the code for the drawn one. In the controls
daemon, that is in [`native.rs`](../services/controls/src/native.rs).
