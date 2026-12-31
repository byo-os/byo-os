# Widgets of a platform

What daemons and backends say to each other about `native` objects. [`PLATFORMS.md`](PLATFORMS.md#the-two-looks) says why there are any.

```
+native-widgets widgets types="button checkbox slider"          the backend, once, before anything else if it can
+native app_-save-root widget=button label="Save" variant=primary default focusable=controls events="keydown,keyup,focus,blur"
!press 0 app_-save-root seat=host:seat from="80 40 60 28"       the widget was pressed
```

`types` are names from the tables below, with spaces between them. Only the compositor may make this object. It can change it with `@`, or take it away with `-`: everything is drawn again then.
With several of these objects, only what all of them have counts. `look=byo` in `appearance` is as if there was none.

The object also says what people have chosen in the system around the app, if the backend knows it: `color-scheme` is `dark` or `light`, and `accent` a color such as `#3584e4`. `byo-settings` puts both into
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
  let the engine draw an `icon` with these names.
- **Size**: without a size in `class`, the widget is as large as it wants to be. Tell the engine again if that changes, such as with another `label`.

### Events

Each has a sequence number for its type, `seat`, and gets an `!ack`, like those of a pointer. If the widget has been pressed with a pointer or finger, `from` says where it is on the screen: `x y width height`.

### What it shows

The props say what is on it. After an event, the daemon changes them, or it asks the app, which may say no. So:

1. The widget may show what someone has chosen at once.
2. The next `+` or `@` for it counts, whatever it says.
3. If none comes within a second after the `!ack`, it shows again what the props say.
4. While someone drags or types, `value` waits until they let go. In text, see [there](#text-fields).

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

- buttons with `variant=bubble` or `row`, those in a `button-group`, and those in a `toolbar`, whose looks depend on what is next to them, and a `select` with `variant=bubble`
- `button-group`, `toolbar`, `share-bar`, `tabs`, `tab-view`, `navigation-view`, `list-view`, `grid-view`, `source-list`, `scroll-view`, `form-group` and `form-row`

Ordinary controls *in* these, such as a `switch` in a `form-row` or a `button` in an item of a list, are widgets. So a backend has to scroll, cut off and hide them with what they are in.

## Containers

Each direct child of a `native` with a container for a `widget` is an *island*, with `slot=<name>` that says where it belongs. The backend decides where that is and how large, and tells the engine, which lays out what is in it as at the top level
of a window. If the platform wants to know how large an island would like to be, the engine says so. Several with the same `slot` are next to each other, in their order. An island with a `slot` that isn't known is left out, and logged.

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
| `toolbar` | `title` | `start`, `middle`, `end`: one for each thing in it | `!customize`: someone wants to change what is in it |
| `tabs` | `options`, `value` | one for each option, with its value as `slot`. All exist, one is shown | `!change value=` |
| `navigation-view` | `showing`: `sidebar` or `content`, `collapsed`, `sidebar-title`, `title`, `sidebar-width` | `sidebar`, `content` | `!back`, `!change collapsed=` |
| `list-view` | `count`, `selected` (ranges such as `0-2 5`), `multiple`, `item-size` | the items that there are, with their number as `slot` | `!range from= to=`: which ones are needed. `!select selected=`, `!open item=` |
| `scroll-view` | `direction`, `scroll-x`, `scroll-y`, `refreshing` | `content` | `!scroll scroll-x= scroll-y=`, `!refresh` |

### Text fields

`text-field` is planned, too, and will be from the text daemon. It has no islands.

| Props | Events |
|---|---|
| `value`, `placeholder`, `purpose` (`password`: nobody can read it, and it is neither copied nor kept. `search`), `selection="3-6"` in characters, `read-only`, `enter`, `capitals`, `spelling`. With `multiline`: `rows`, `submit`, `tabs` | `!input value=` with every change, `!change value=` when someone is done, with the flag `entered` if that was with Enter, `!selection from= to= caret=` |

Only here, the widget knows more than the props: a `value` that it has sent itself since the last `!ack` is old, and doesn't change what is in it. Any other one does. Unfinished text of an input method isn't sent.

### Text without its frame

`text-edit` can be in `types`, too, but isn't a `widget`: it is an object of its own, for browsers, where only an `<input>` gets the keyboard of a phone, autofill and input methods.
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
