# Keyboards, focus and text

## Seats

A **seat** is a person, with their keyboards and pointers. Each seat has its own
focus. Several people can use the same screen, or the same app, at the same time, and
one of them typing doesn't disturb the others.

The focus has nothing to do with which window is on top, or with where the pointer is.
It only changes when

- someone presses an object with the `focusable` prop, or something in one. Pressing
  anything else changes nothing, so a toolbar doesn't take the focus from the text. With
  `focusable=tab`, that changes nothing, either: whoever has made the object asks for the focus
  once it is clear what the press was for. A field in a toolbar does that, as one can also drag
  the window there.
- Tab or Shift+Tab isn't handled by anyone. They go through the `focusable` objects of
  the window, in the order of the tree, and scroll to them. Buttons and other controls are
  only among them with “keyboard navigation”, see below.
- a client asks for it, with `.focus` or `.blur`. With the flag `inside`, that is about the first object in the view that isn't
  just a control, or the one in it that has the focus. So whoever draws something around a field of others doesn't have to know it.
- there is a new object with the `autofocus` prop, and nothing has the focus yet. With a
  value, such as `autofocus="compositor:seat"`, it is only for those seats. The text daemon
  uses that to give the focus back after a crash.
- the object that has it is destroyed.

On a phone, neither a client nor `autofocus` gives it to something that takes text before someone has touched anything, as a keyboard would cover half of an app that was only opened.

The object that gets or loses it has a `!focus` or `!blur`. These don't bubble, but what is around it hears of them with
`events="focus capture,blur capture"`. `target` is the object that they are about.

The compositor makes these objects, and other clients can make more of them:

| Type       | Meaning               | Props                                             |
|------------|-----------------------|---------------------------------------------------|
| `seat`     | A person              | `no-ime`                                          |
| `keyboard` | A keyboard            | `seat`, `disabled`, `within`, `without`           |
| `pointer`  | A mouse or so, see [Several people](#several-people) | `seat`, `disabled`, `name`, `color`, `within`, `without` |
| `ime`      | An input method       | `seat` (all seats without it), `disabled`         |

```
+seat bob
+keyboard usb2 seat=bob          a second keyboard, for Bob
@keyboard usb2 seat=compositor:seat          and now it isn't his any more
```

`#observe seat,keyboard` finds all there are, e.g. for a settings app. `.assign` asks
the owner of a device to give it to a seat:
`.assign compositor:keyboard seat=players:bob`.

The compositor's `keyboard` stands for all that are attached to it, because the
library that it gets its keys from doesn't tell them apart. A client that can, or that
gets keys from elsewhere, makes its own `keyboard` and sends what is pressed:

```
.keydown usb2 key=a code=KeyA text=a
.keyup usb2 key=a code=KeyA
```

`key`, `code`, `text`, `repeat`, `mod-shift`, `mod-ctrl`, `mod-alt` and `mod-meta` are
as in the events below. On-screen keyboards work like that, too.

Events and messages name the seat they are about in the `seat` prop. An app for
one person can ignore it. One that sends messages in response to an event should pass
it on. Without it, messages are about the compositor's own seat.

### Controls

What one types into, or chooses from, is just `focusable`: text fields, lists, web pages and so on.
Buttons, switches and the like are `focusable=controls`. Pressing one doesn't give it the focus, only
what it is in, if that is `focusable`. Tab only goes to them if the `key-bindings` object has the flag
`keyboard-navigation` (see [`SETTINGS.md`](../../services/settings/SETTINGS.md)), or if there is no such
object. `.focus` and `autofocus` always work. If it is turned off while one of them has the focus, that
one keeps it until the next Tab.

If an app has a toolbar with many of them, it would take long to get past it. Everything in a view with
`focus-group` is a single stop: Tab goes to the first control in it, and Left and Right to the others, as one sees them.
One in another is a part of the outer one. A control that has `focus-group` itself uses these keys for
something else, such as a slider, so it is a stop of its own, wherever it is.

```
+view bar focus-group {
  +view save focusable=controls events="click"
  +view name focusable events="textinput"          not a part of the group
  +view volume focusable=controls focus-group events="keydown"
}
```

If nobody handles Enter or Space, a control that has the focus gets a `!click`, if it wants one, with
only `target` and `seat`. As a window hears of Enter first, it can press its default button instead.

## Whether someone is there

`?idle` is answered once nobody has used a seat for a while, in milliseconds. `?active` is
answered when someone uses it again. That is what turns off the screen, or tells others that
you are away:

```
?idle 0 compositor:seat after=300000
.idle 0
?active 0 compositor:seat
.active 0
```

While a view with `keep-awake` can be seen, such as a video, every seat counts as used,
unless the request has `only-input`.

## Keys

`keydown` and `keyup` go to the object that has the focus, through everything that it
is in, like pointer events do: `capture` subscribers from the outside in, then the
others from the inside out, until one answers `handled=true`.

```
!keydown 0 field key=a code=KeyA text=a target=field keyboard=compositor:keyboard seat=compositor:seat
```

- `key` is what the key means and `code` is which one it is, as in the
  [W3C's specification](https://www.w3.org/TR/uievents-key/): `key=é code=Digit2`.
- `text` is there if it would insert something.
- `repeat`, `mod-shift`, `mod-ctrl`, `mod-alt` and `mod-meta` are flags.
- `rtl` is there if lines begin at the right in the object that gets it. Left then goes on to what comes next.

If an input method takes a key that the app knows to be pressed, because it is held, the app
gets a `keyup`, and nothing about that key until it is pressed again.

If nobody handles a press, it inserts its text, moves the focus if it is Tab, or presses the
control that has the focus if it is Enter or Space, see below.

A seat's next key waits until that is done. So what is typed after Tab, or after Enter
in an app that then moves the focus, goes to the right object. For that, send the
`.focus` before the `!ack`, in an escape sequence of its own. Other seats don't wait.

## Keys and pointers that are harder to use

Sticky, slow and repeated keys, a pointer without shaking, other times for double-clicks, and keys or fingers that belong to a screen reader are in
[`ACCESSIBILITY.md`](ACCESSIBILITY.md).

## Without a pointer

The arrows of a `keyboard` with the flag `directional` go to what is next in that direction, if the app doesn't handle them: to controls, and to all else that
can be clicked, also if Tab doesn't stop there, unless it is `focusable=never`, such as the label of a switch. That is for controllers of games and remote controls, see [`byo-controllers`](../../services/controllers/CONTROLLERS.md).

- What has the focus scrolls into view. If nothing is next there, but there is more to scroll to, that is scrolled by a part of what one sees, so that long texts can be read.
- It stays in the active window, a menu or a sheet, and gets to panels, the dock and the home screen if there is no window.
- Enter clicks what has the focus, whatever that is.
- If an app has the focus as a whole, to hear of all keys, they go to what is in it. If that shows a current row with `focus-mark`, its list gets the focus first. Once something in it has the focus, the app doesn't hear of the arrows any more.
- What needs the arrows itself, such as a slider or a text field, has the flag `focus-enter`. They go past it until someone presses Enter. Then it is *entered*, and gets them all, until Enter or Escape.
  An input method on the screen hears of that with `entered` in its `!focus`, so that someone can [type with a controller](../../services/keyboard/KEYBOARD.md).
- Lists, tabs and so on leave the arrows that lead nowhere to the compositor, which then goes on to what is next to them. What is as large as the screen, such as the desktop, is never next.
- Escape goes back if nobody handles it, as the button at the side of a mouse does.
- Whatever doesn't show by itself that it has the focus gets a bubble around it, for as long as such a keyboard is used, which glides from one thing to the next (`src/directed.rs`).
  Themes have their own look for it, the skins `controller-focus` and, for what was entered, `controller-focus-entered`. What has the flag `focus-mark` in the object with the focus, such as the current row of a sidebar, gets it instead of all of that.
  `!focus` has the flag `directional` then, so that controls don't show their own ring as well.

Events of its keys have the flag `directional`, too. `.scroll-by <keyboard> dx=0 dy=40` scrolls what is around the focus, or the largest thing that scrolls in the active window.

## Scrolling

Views with `overflow-y-scroll` or `overflow-x-scroll` scroll by themselves. `events=scroll` is only for
who wants to know about it. If all that is in one of them can be seen, what is around it scrolls instead, if that has
more to show.
`delta-x` and `delta-y` of `!scroll` are how far the content should move to the right and
down, in logical pixels. So `delta-y` is negative when scrolling down. One step of a wheel
is 20.

Where something is scrolled to is always how far it is from where it begins. If [lines begin at the
right](../../services/localization/LOCALIZATION.md#layout-from-right-to-left), that is the right side: `scroll-x=0` shows what is there, and more of it goes to the left. `delta-x` stays what one sees.
Pointer events have the flag `rtl` then, as keys do, while `x` is always from the left.

Touchpads that say when fingers are there have a `phase`, too: `move` while they are, `momentum` if they are gone and the
system goes on, and `end`, without a delta, after each of these. `move` can also come without a delta, as fingers may only rest there. Only objects that the
compositor doesn't scroll itself get `momentum`: from touchpads on a Mac, and everywhere from [fingers](#fingers-and-pens) with `touch-action=scroll`.
Whoever goes from one thing to the next, instead of moving something, should ignore it. In Rust, `byo_kit::scrolls` tells all of this from a wheel.

## Pinching

Two fingers that move apart or together, on a touchpad or the screen, or that turn, are a `pinch`:

```
!pinch 0 map phase=start source=touchpad scale=1.00000 delta=1.00000 x=320.0 y=200.0 client-x=… seat=…
!pinch 1 map phase=move source=touchpad scale=1.20000 delta=1.20000 rotation=4.00000 rotation-delta=4.00000 x=322.0 y=200.0 …
!pinch 2 map phase=end …
```

| Prop | |
|---|---|
| `phase` | `start`, `move`, `end`, or `cancel` if it was taken away from the object. `double-tap` stands for itself: two fingers have tapped a touchpad twice, to see something larger, or all of it again |
| `scale` | how much larger, since the start |
| `delta` | the same since the last event that you got, so it is right even if you were slow |
| `rotation`, `rotation-delta` | how far it was turned to the right, in degrees |
| `x`, `y` | the middle of the fingers in the object, as for pointers. What is there should stay there, also when they move together, so this is for moving, too |
| `source` | `touchpad`, `touch` or `wheel` |

- It goes to where it has started until it ends, through everything that this is in, like pointer events: with
  `capture`, `handled=true` and so on.
- With two fingers on the screen, neither is a pointer any more, if anything there wants a `pinch`. What has got a
  `pointerdown` gets a `pointercancel`.
- The wheel with Ctrl or ⌘ is one as well. Then it isn't scrolling. Objects that don't have `pinch` in their `events` get
  `!scroll` with `mod-ctrl`, as always. A wheel goes in steps, so what is shown may have to move there by itself.
- A `click` goes to what was pressed, also if something around it has captured the pointer since then. So something with
  buttons in it can be dragged, and the buttons still work.
- A double click, or a double tap on the screen, is `dblclick`.

Touchpads can do it on a Mac, and on Linux if the compositor is a window of another Wayland compositor that has
`zwp_pointer_gestures_v1`. Others, such as with three fingers, will be a `gesture`, which there isn't yet. How it is found out is in
[`gesture.rs`](src/events/gesture.rs).

## What can be dragged

A view with `draggable` says that pressing it may be the start of [dragging](CLIPBOARD.md) it. A
`pointerdown` on it or on anything in it has the flag `on-draggable`. The window then only comes to
the front with a click, so that one can drag something from a window to one that is in front of it.

## Fingers and pens

Events of pointers that aren't a mouse have `pointer-type=touch` or `pen`. In a window that stands for the screen of a [phone](../../services/PHONES.md), the mouse
does what a finger does, and its events have `pointer-type=touch`, so that one can try things out on a computer. On another screen next to it, and on a real
phone that it is connected to, it is a mouse.

- **Scrolling**: a finger moves what is in views with `overflow-y-scroll` or `overflow-x-scroll`, and they go on when it is
  lifted. While it isn't clear whether it presses something or scrolls, which is at most 120 ms, nobody hears of it. If it scrolls
  after a `pointerdown`, there is a `pointercancel`. A pointer that someone has captured never scrolls,
  except for what has `touch-action=scroll` and has captured it itself, as it does that for a mouse. A `!scroll` of a finger has
  `pointer-type=touch`, so one can tell it from a touchpad.
- **Holding** something for half a second is what the right button is with a mouse: `pointerdown` and `pointerup` with `button=2`,
  and an `auxclick`. So a menu that opens with the right button opens this way, too. The finger is still pressed after that, and can be
  moved to an item of the menu, or drag something.
- A finger that is lifted isn't over anything, so there is a `pointerleave`.
- What only moves to the side, in something that scrolls up and down, is for the app.

A view says with `touch-action` that it wants something else, for itself and all that is in it:

| `touch-action` | |
|---|---|
| `none` | It gets everything that fingers do right away. They don't scroll, and holding them is nothing special. For a grip that something is moved with, or a game |
| `scroll` | They scroll, though the compositor doesn't know how far, as the app does that itself. It gets `!scroll` with `phase=move` and `phase=end`, as from a touchpad, and `phase=momentum` if the finger was fast, until that ends, or a finger is put on it again. After a finger was held for half a second, it moves without scrolling, so that one can select text. For a website or a terminal |

How it is found out is in [`touch.rs`](src/events/touch.rs).

## Buttons

`button` is 0 for the left one, or a finger, 1 for the one in the middle and 2 for the right one. All but the left one
make an `auxclick` instead of a `click`. Those at the side of a mouse, 3 to go back and 4 to go forward, make only that,
as soon as they are pressed. A [`navigation-view`](../../services/controls/CONTROLS.md#navigation) goes back with it.

## Locked pointers

Games and 3D editors care about how far the mouse moves, not where it is. While a view with
the `pointer-lock` prop has the focus, and the pointer is over it when it gets that, the
pointer stays where it is, and all of its events go to that view:

```
!pointermove 7 scene x=320.0 y=200.0 … movement-x=-12.5 movement-y=3
```

Set `cursor=none` to hide it. It ends when the view loses the focus or the prop.

With the flag `all-keys`, such a view also gets the keys that are [shortcuts](#shortcuts) of others, for as long as it has the pointer.
That is for another computer that someone types on from here. Shortcuts of the same client still work, and those with `always`. It ends
with the locked pointer, and does nothing while the screen is locked. Only programs with the profile `input` can
have `all-keys` or `always`, as others could keep people from getting away.

## Edges of the screen

At the edge of a screen, the pointer can't go any further, but people can go on moving the mouse. Whoever wants to know makes an object:

```
+screen-edge e of=compositor:dp-1 side=right from=0 to=982
!push 4 e x=1511.0 y=410.0 by=43.0 seat=compositor:seat
!push 5 e by=0 end seat=compositor:seat
```

- `side` is `left`, `right`, `top` or `bottom`. `of` is a [`screen`](SCREENS.md), or the main one without it. `from` and `to` are the part of the
  edge that counts, in logical pixels from its left or upper end, or all of it.
- `by` is how far the mouse was moved outwards since this began, in logical pixels, and comes at most once in a frame. `x` and `y` are where the pointer is on
  that screen. `button` is there while one is held.
- `end` says that it is over: someone has stopped for a quarter of a second, or gone back or elsewhere.
- Where another screen is next to it, there is no edge.
- Nothing comes while the pointer is [locked](#locked-pointers), or the screen is. Only programs with the profile `input` can have one.

If we have the whole screen, this works with any mouse, and with `.point … dx=… dy=…` always. In a window on another desktop, the pointer leaves
the window there, so only the last bit before that counts.

## Text

Something that takes text subscribes to `textinput` and doesn't look at keys for it. It
gets text the same way whether it was typed, or came from an input method, an emoji
picker, or voice recognition:

```
!textinput 0 field text=日本 seat=compositor:seat
!composition 0 field text=にほ cursor=2 seat=compositor:seat
```

`composition` is text that an input method hasn't finished. Show it at the caret, usually
underlined, without making it part of the content. It replaces the last one, and
the next `textinput` replaces it. If `text` is empty, there is none any more.
`cursor` is where the caret is in it, in characters.

`spans` says what the parts of it are, so that they can look different:

```
!composition 0 field text=私は日本語 cursor=5 spans="0-2 converted, 2-5 active" seat=…
```

| Kind         | Meaning                                                     |
|--------------|-------------------------------------------------------------|
| `raw`        | As it was typed. What isn't in any span is raw.             |
| `converted`  | Turned into something else, which can still change          |
| `active`     | What the keys that choose something else are about          |
| `dead`       | An accent that waits for its letter                         |
| `suggestion` | Not typed, but offered                                      |

The positions are in characters, and the end isn't included. An input method says what
the parts are, and whoever draws the text decides how they look. Ignore kinds that you
don't know.

A `textinput` can replace text, too: `delete-before` and `delete-after` are how many
characters around the caret to delete first. That is how holding `e` turns it into `é`.

Accents of the keyboard's layout, such as ⌥E on a Mac, wait for the next key as a `composition`, too, which is `dead`. On
Linux, the system does that before we hear of it. On a Mac, the compositor asks the layout, so it is the same in everything
that takes text (`dead_keys.rs`):

- The press of the accent is a `keydown` with `key=Dead`. Only an input method can take it.
- The next key makes a letter with it, or is the accent alone if it is a space, or both if they don't fit. That arrives as
  `textinput`, and there is no `keydown` for it. Something that takes keys, but no text, gets that with the `text`.
- Backspace and Escape drop the accent. Any other key that isn't for text inserts it first, and so does losing the focus.

The `input-purpose` prop of the object tells input methods what it is for, e.g. `email`,
`number`, `social`, `code` or `terminal`. All of them are in [`KEYBOARD.md`](../../services/keyboard/KEYBOARD.md#keys). With `password`, they don't get to see any of it. Only a [keyboard on the screen](../../services/keyboard/KEYBOARD.md), which
is an `ime` with the flag `on-screen`, is told that such a field has the focus, but not what is typed there.

## Input methods

An input method is a client like any other, and needs no support by the compositor or
the apps. It makes an `ime`, and gets the events for it:

```
+ime pinyin

!focus 0 pinyin target=notes:field purpose=search seat=compositor:seat
!keydown 0 pinyin key=n code=KeyN text=n target=notes:field …
!blur 0 pinyin target=notes:field seat=compositor:seat
```

- `focus` and `blur` tell it which objects it serves. Only those that take text count.
- `focus` has the flag `touch` if someone has used a finger last, not a mouse or the keyboard of the window. An `ime` that is
  `on-screen` gets it again if a finger touches what has the focus already.
- `pull` tells one that is `on-screen` that a finger scrolls something and has got to its keys, so that it can go down with the finger:
  `!pull 0 k:ime client-y=612 type=start`, then `type=move`, and `type=end` with the `speed` in pixels per second, which is more than 0 if it went down.
  The keys are all views of the same client. What is below goes on scrolling meanwhile.
- It gets keys before the app does. `handled=true` keeps them from it, along with
  their releases.
- `.compose` and `.text` become the events above. They go to the object that they name:

  ```
  .compose notes:field text=你 seat=compositor:seat
  .text notes:field text=你好 seat=compositor:seat
  ```

  `.compose` can have `cursor` and `spans`, and `.text` can have `delete-before` and
  `delete-after`.

- `?text-context` asks for the text around the caret, and for an object that is where the
  caret is. Whoever draws the text answers. For a `text-field`, that is the text daemon:

  ```
  ?text-context 0 notes:field seat=compositor:seat
  .text-context 0 before="I like " selected="" after="" caret=text:t0 caret-index=7
  ```

  With `around=200`, `before` and `after` have at most so many characters, as a text can be long. The flag `multiline` says that there can be
  several lines, and `enter`, `capitals` and `spelling` are those of the field. If nothing can be typed there, the answer has `error`. It can still have
  `selected` and `caret`, which dictionaries use.

- A `seat` with the flag `no-ime` has none, as what is typed there is meant as it is. The tools for agents use that.
- It draws its own candidates. `?measure` of the caret says where, with `index` if there is a
  `caret-index` in the answer: `x` and `y` are in the
  window.

As with keys, send these before the `!ack`, in an escape sequence of their own.

If the focus moves while something is being composed, or the input method crashes, the
unfinished text is inserted as it is. What the input method sends afterwards for an
object that doesn't have the focus any more is ignored, so it never ends up elsewhere. An
input method that doesn't answer is skipped after half a second.

## Text fields

The compositor knows nothing about carets, selections or undo. The text daemon
([`services/text`](../../services/text)) does, for everyone:

```
+text-field name value="Ada" placeholder="Name" events="input,change"
```

`!input` comes with every change, and `!change` once someone is done: with the flag `entered` if
that was with Enter, and without if the focus went elsewhere. Each seat has its own caret, selection and undo
history in it.

| Prop            |                                                                                     |
|-----------------|-------------------------------------------------------------------------------------|
| `value`         | What is in it. If the app doesn't say anything new, what people type stays          |
| `default-value` | What is in it at first                                                              |
| `placeholder`   | What is shown while it is empty                                                     |
| `purpose`       | Such as `password`, or `search` for a field to find something, which has a magnifying glass in some themes |
| `multiline`     | It can have several lines                                                           |
| `rows`          | How many of them can be seen, 4 if it doesn't say                                   |
| `grow`          | It gets higher with what is in it. `rows` is the least, and `class="max-h-40"` the most |
| `read-only`     | One can only select and copy what is in it                                          |
| `submit`        | With several lines, Enter is for the app, and Shift and Enter breaks the line       |
| `tabs`          | With several lines, Tab is text, and doesn't go to the next field                   |
| `enter`         | What Enter does, for the key of a keyboard on the screen: `return`, `search`, `go`, `send`, `next` or `done` |
| `capitals`      | What a keyboard on the screen begins with a capital letter: `sentences`, as without it, `words`, such as for names, `all` for every letter, or `none` |
| `spelling`      | With `off`, words that are wrong aren't underlined, such as for names. Passwords and those with another `purpose` never are |
| `menu`          | With `none`, the app shows a menu for the right button itself                       |
| `variant`       | `inline` takes the place of a name while someone changes it. `plain` fills what it is in, without a border, such as in an editor. `bubble` is for toolbars, next to buttons that are bubbles. One can drag the window there until it has the focus, which it gets with a click |
| `class`         | More classes for the field, such as its size                                        |
| `rich`          | It has styles, see [below](#rich-text)                                              |
| `wrap`          | With `off` and `variant=plain`, long lines go on to the right                       |
| `text-class`    | More classes for the text in it, such as `font-mono text-[16px]`                    |
| `font-family`   | The font of the text in it, as for a [`text`](TEXT.md#fonts)                        |
| `disabled`      |                                                                                     |
| `autofocus`     |                                                                                     |

A double click selects a word, and another one the paragraph. Fingers can do [more](#text-fields-and-fingers).

Keys don't edit text themselves. They are bound to verbs, as in AppKit, and anyone can
send those as messages:

| Verb                             | Props                                              |
|----------------------------------|----------------------------------------------------|
| `.move`                          | `by`, `to`, and `extend` to take the selection along |
| `.delete`                        | `by`, `to`                                         |
| `.kill`                          | The same, but it can be yanked                     |
| `.yank`                          | Insert what was killed last, or with `other`, replace that with what was killed before |
| `.select`                        | `by`, or `from` and `to`: from one character to another |
| `.replace`                       | `text` for all of `ranges="3-6, 10-13"`, which is undone at once |
| `.mark`                          | `ranges`: show where something was found, until the next one |
| `.newline` `.open`               | Break the line, before or after the caret          |
| `.transpose`                     | `by` `character` or `word`: exchange the two around the caret |
| `.case`                          | `to` `upper`, `lower` or `title`                   |
| `.format`                        | `style`, `paragraph` or `link`, see [below](#rich-text) |
| `.cut` `.copy` `.paste`          | `.paste` with `plain` leaves styles out            |
| `.undo` `.redo`                  |                                                    |

`by` is `character`, `word`, `line`, `paragraph` (up to a line break), `block` (up to an empty line) or `all`, and
with several lines also `row` (up or down) and `page`. `to` is `forward` or `backward`:
`.move notes:name by=word to=backward extend seat=compositor:seat`.

`.move` also has `to=left` and `right`, as AppKit has `moveLeft:` next to `moveBackward:`. This is where the caret goes for the eye, and what the arrow keys do.
In text with Hebrew or Arabic, that isn't the same: a character at a time, it goes through what one sees, and by words or to the end of a line, the direction of
the paragraph says which way is forward. What is selected is always one part of the text, which can be several places on the screen. ⌃F and ⌃B on a Mac stay
`forward` and `backward`.

If `events` has `selection`, `!selection 0 name from=3 to=6 caret=6` says where a seat is, in characters.

### Text fields and fingers

Every event with `pointer-type=touch` counts, on any device. Apps do nothing for it. What is there for fingers goes as soon as someone types or uses a mouse.

| | |
|---|---|
| Tap | The caret goes exactly there. If it is there already, or something is selected there, the bar comes, or goes |
| Two to five taps | Select the word, the sentence, the paragraph and everything. Those that wouldn't select more are left out. In a password, two select all of it |
| The last of them, moved | Selects whole words on the way |
| Hold | Selects the word, and more words when the finger moves. Where there is none, it takes the caret along. On what is selected, it is for the bar |
| Move to the side | Takes the caret along from wherever the finger is, without covering it. Up and down scrolls, if there is something to scroll |
| Move an end of the selection | Each has a line with a dot, as on iOS: above the line of text at the start, and below it at the end. Each can go past the other one |
| Move the caret itself | Takes it along in all directions |
| Another finger taps while one moves the caret | Begins to select there. The next tap stops that, with the caret at the finger that moves it |
| Another finger moves as well | It takes the other end of the selection |

- While something is moved, a magnifying glass shows the text there. Close to an edge behind which there is more, the field scrolls.
- The bar has Cut, Copy, Paste, Select All and Deselect, as far as they can be used, and “More” for the [menu](#text-fields) with everything. What doesn't
  fit on a narrow screen is only in the menu. With `menu=none`, neither comes.
- In [vertical text](VERTICAL.md), the dots are next to the column: where the one before is at the start, and where the next one is at the end.
- Themes can change `skin-text-grip` and `skin-text-loupe`. The bar looks like a menu.

A first `pointerdown` isn't captured, as the finger may still scroll. The field sends `.capture` once it knows better. How it works is in
[`touch.rs`](../../services/text/src/touch.rs).

### Masks

`format=br.cpf`, `format=currency` or `mask="AAA-0000"` say what can be in a field. It is checked and written in the right way while someone types, and events say if something is
wrong with it. There are also fields with a list of values (`combo-box`) and with tokens (`token-field`). See [`FIELDS.md`](../../services/text/FIELDS.md).

### Rich text

```
+text-field doc multiline rich value="Title\nSome bold text" spans="11-15 bold" paragraphs="0 heading-1"
!input 0 doc value="Title\nSome bold text!" spans="11-15 bold" paragraphs="0 heading-1" seat=compositor:seat
```

- `spans` are ranges of characters, without the end, with any of `bold`, `italic`, `underline`, `strike`, `code` and
  `link=https://…`. In a link, a comma is `%2C`.
- `paragraphs` are numbers of paragraphs, or ranges such as `2-5`, with `heading-1` to `heading-3`, `bullet`, `number`, `quote` or
  `code`. All others are `plain`.

`.format doc style=bold` turns that on for what is selected, or for what is typed next, and off if it is on already.
`paragraph=bullet` works the same way. `link=https://…` makes a link, and `link=""` removes it. For the
buttons that do this, `!format` says how what is selected looks, if `events` has it:
`!format 3 doc bold paragraph=bullet seat=compositor:seat`.

⌘B, ⌘I, ⌘U, ⌘E (code) and ⇧⌘X are for styles. ⌥⌘1 to ⌥⌘3 are for headings, ⌥⌘0 for none, and ⇧⌘7, ⇧⌘8 and ⇧⌘9 for numbers, bullets and
quotes. `- `, `1. `, `# `, `> ` and so on at the start of a paragraph turn it into what that is in Markdown, and undoing
that brings back what was typed. Lists go on with Enter, until there is an empty item.

It is on the clipboard as `text/html` as well, and HTML from other programs keeps what the field knows. ⇧⌘V pastes the
text only.

### Spelling

Words that aren't in a dictionary are underlined once someone has been in the field, except for the one that is
being typed. The menu of the right button has corrections, and can learn the word. The text daemon
reads dictionaries for Hunspell, which most distributions have as `hunspell-en-us` and so on, from
`/usr/share/hunspell` and `~/.local/share/hunspell`. The page “Keyboard” of the settings can also download those of LibreOffice, into
`~/.local/share/byo/dictionaries`. New ones count once someone gets into a field.

`byo-settings write text spelling "en_US de_DE"` says in which languages, `auto` that it is those of the system, and
`off` not to do it at all. What it has learned is in the list `learned` of the same domain.

### Which keys

`byo-settings write keys text-editing emacs` changes them in all fields at once, as does the page “Keyboard” of
the settings:

- `standard`: those of a Mac or a PC, as [`style`](../../services/settings/SETTINGS.md#keys-as-on-a-mac-or-not)
  says. A Mac also has some of Emacs everywhere: ⌃A, ⌃E, ⌃F, ⌃B, ⌃N, ⌃P, ⌃D, ⌃H, ⌃K, ⌃Y, ⌃T and ⌃O.
- `emacs`: these, and `C-w`, `M-w`, `C-SPC`, `C-g`, `C-v`, `M-v`, `C-/`, `M-f`, `M-b`, `M-d`, `M-DEL`, `M-y`, `M-t`,
  `M-u`, `M-l`, `M-c`, `M-<`, `M->`, `M-{` and `M-}`. What is killed in a row is yanked together.
- `vim`: fields with several lines start in normal mode, and those with one line in insert mode. In one line, Enter, up
  and down are for others, as is Escape in normal mode. Passwords are typed without it. There are insert, replace, visual and visual line
  mode, counts, operators (`d c y > < gu gU g~`) with motions and text objects (`iw`, `a"`, `i(`, `ip` …), `f t ; ,`,
  `/ ? n N * #`, `%`, `r`, `J`, `p`, `u`, `^R` and `.`. A corner says which mode it is. Escape is only for others, such as to close a
  dialog, in normal mode, and not within a second of another one, as many press it twice. What is yanked is on the
  clipboard as well, but what is deleted isn't. `p` puts what was copied elsewhere, if that was later. ⌘C and so on,
  or Ctrl+C with `pc`, are what they are everywhere.

An app can draw its own text instead. The compositor helps with what depends on the
layout: `?text-hit` says which character is at a point (`client-x`, `client-y`),
`?measure` where an object is, with the flag `hidden` if nothing of it can be seen, and
`.reveal` scrolls until one can be seen. With the flag `fit`, `?measure` answers with the `width` and `height` that an
object would need to show all that can be scrolled in it, or with an `error` if there is nothing like that.

A view with `fit` in its `events` doesn't have to ask: it gets `!fit` with the same `width` and `height` once it is laid out, and
again whenever that changes, such as when something in it is added, hidden or gets longer. That is once per frame at most, and
never if nothing in it scrolls. It doesn't depend on how high the view is, so whoever hears it can make it that high. The window daemon
does that for [windows as high as their content](../../services/windows/WINDOWS.md#windows-as-high-as-their-content).

```
+view body class="w-full h-full flex-col" events="fit" { … }
!fit 0 body width=460 height=381.4
```

### Fields of whoever shows them

If `text-edit` is in `types` of a [`native-widgets`](../../platforms/WIDGETS.md) object, the text daemon still draws the frame of a `text-field` and what is around the
text, but the text itself is a `text-edit`, which the compositor edits. That is for browsers, where only an `<input>` gets the keyboard of a phone, autofill and
input methods. Both say to each other what the text is, with a number that tells which one is newer, see
[`native.rs`](../../services/text/src/native.rs). A `rich` field is drawn by the daemon as usual. This compositor has no `text-edit`.

## Focus over focus

An input method can have fields of its own: think of the search field of an emoji
picker. It takes the keys, but the app's text field has to stay where the emoji go.

For that, an object can have the `focus-over` prop. When something in it gets the focus,
it goes on top of what had it, which doesn't lose it, and isn't told anything:

```
+view picker focus-over {
  +view search focusable events="textinput"
}
```

- Keys go to the top. Tab stays in the `focus-over`.
- `.text` and `.compose` work for all objects in the stack. So the picker can insert an
  emoji into `notes:field` while its own field has the keys.
- When the top loses the focus, by `.blur` or because it is destroyed, the one below has
  it again.
- When one further down loses it, those above do, too.
- Focusing something else outside replaces the whole stack.

Input methods are told of each with its own `focus` and `blur`, so they can also serve
the search field. The `!focus` of what is on top has the flag `over`.

The same is good for menus, dialogs and command palettes.

## Focus instead of something

As long as a view with `focus-instead=<id>` is there, nothing in the view with that ID gets the focus, whether someone presses it or a
program asks for it. Both have to be from the same client. `byo-windows` uses it for modal dialogs, so an app that answers `!activate` of its window
a bit late doesn't take the focus from the dialog that it has opened in the meantime.

## Trust

An `ime` sees what is typed, and `.text` and `.focus` put things where they don't belong. So
only those with the profile `input` may have one, or send these to objects that aren't their own.
Nobody gets what is typed into something with `input-purpose=password`, except whom it is for. See
[`FIREWALL.md`](../orchestrator/FIREWALL.md).

## A mouse somewhere else

Remote desktops and so on can use the pointer that people have at the computer. It takes messages from programs with the profile `input`:

```
.point compositor:pointer x=120 y=45 screen=compositor:dp-2
.point compositor:pointer dx=-3 dy=0
.press compositor:pointer button=left
.release compositor:pointer button=left
.scroll compositor:pointer dx=0 dy=24 phase=start
```

`x` and `y` are on that [screen](SCREENS.md), or in the plane of all of them without one, in logical pixels, as are `dx` and `dy`. Buttons are `left`, which is also what
is meant without one, `right`, `middle`, `back` and `forward`. `.scroll` is to the right and down, and can have the `phase` `start` or `end`. Whoever has pressed a button has to release it,
also if whoever wanted that has gone. Keys are for a [seat](#seats), with `.keydown` and `.keyup`.

With the flag `snap`, which the left stick of a controller uses, the pointer is slower on what can be clicked. `.point compositor:pointer snap` without anything else says that
the stick was let go of: the pointer then glides to the middle of something that is at most 36 px away ([`magnet.rs`](src/screens/magnet.rs)).

With the flag `shown`, `.point` has the compositor draw a pointer there until a mouse moves it again, as that of the system stays where it is. The trackpad in the panel of the
[keyboard on the screen](../../services/keyboard/KEYBOARD.md) uses that. Those who show this screen elsewhere draw one themselves.

With the flag `remote`, in these messages or on a `keyboard`, it is a hand at another device, which people here haven't let in completely, such as a
[trackpad](../../services/reach/REACH.md): it does nothing while the screen is locked, and its events have the flag, too. The orchestrator doesn't pass those on to
anything with `only-people`.

`?typed` of a `keyboard` is answered once everything that was typed on it has got to what it was for, so a program that types and then presses something
else doesn't lose the end.

## Several people

Someone who isn't at this computer can have a pointer of their own here, next to that of whoever is. A client with the profile `input` makes one, with a
seat, and usually a keyboard:

```
+seat ana
+keyboard k seat=ana
+pointer p seat=ana name="Ana" color="#e11d48"
.point p x=120 y=45
.press p
```

It takes the same messages as `compositor:pointer`, but only from its client. It is drawn as an arrow in that color, with the name, and isn't there before the first
`.point`. It is over something, presses, clicks, captures and drags by itself, and what it presses gets the focus of its seat. Its events have that `seat`, and always a
`pointer-id`, which is from 2 to 99.

- `seat` has to be one of the same client, or `compositor:seat`. Without one, there is no pointer.
- With `seat=compositor:seat`, it is one more pointer of whoever is here. What it presses gets their focus. The trackpad and the
  [controller](../../services/controllers/CONTROLLERS.md) on the screen have one, so that a mouse can also be the finger there, and doesn't move itself. In Rust, `byo_kit::own_pointer` makes it, and
  knows its events (`is_made`), which must not count as fingers on what moves it.
- `snap` works as for the mouse, for each on its own.
- Shift, Ctrl, Alt and Meta are those that are held on the keyboards of that seat, not on the one here. Escape there cancels what it drags.
- It is gone with its object, its seat or its client, and with `disabled`. After that, `dx` and `dy` go on from where it was. What it has pressed gets `!pointercancel`, and what it drags is cancelled, not dropped.
- While the screen is locked, there are none.
- `pointer-lock` and the shape of the pointer (`cursor`) are only for the mouse here.

An app that wants to do it right keeps what someone is doing by `pointer-id`, passes `seat` or `pointer-id` on to `+drag`, and says `pointer-id` in `.capture`. Without that,
it is the one here that is meant, if both would fit.

Both can be kept to a part of the screen: with `within`, a list of IDs separated by spaces, they only reach what is in one of those, and with `without` nothing that is in one of
these. A pointer doesn't go through what it may not use to what is behind, and keys do nothing while the focus of the seat is somewhere else. The
[tools for agents](../../services/assistant/ASSISTANT.md#tools-for-agents) use that.

## How it works

[`seat.rs`](src/events/seat.rs) holds the seats, each with its stack of focuses and a
queue of keys. It runs after layout, so new objects can get the focus at once. A key
becomes a spine: the input methods, then the objects around the focus. The engine
([`engine.rs`](src/events/engine.rs)) delivers it, waiting for each answer, and reports
back. Then the seat starts the next.

## Shortcuts

A `shortcut` is a key that works wherever the focus is. Whoever wants one makes an object:

```
+shortcut search keys="Meta+Space Ctrl+Escape"
!activate 0 search seat=compositor:seat
```

- `keys` has one or more, with spaces between them. Each is the `key` or `code` of the event,
  after `Shift+`, `Ctrl+`, `Alt+` or `Meta+`, all of which have to match. `Space` is the space.
- Without Ctrl, Alt or Meta, only keys that nobody types with will do: `F1`, `PrintScreen`,
  `AudioVolumeUp`, `MediaPlayPause` and so on.
- `Meta` alone is that key being pressed and released with nothing in between.
- `Control*2` is a modifier that is pressed and released twice within half a second, with nothing in between.
- `repeat` is a flag: it happens again while the keys are held. `disabled` turns it off.
- With `hold`, there is a `!release` once Ctrl, Alt and Meta aren't held any more. That is for
  switching between apps, where the last one that was reached counts.
- `while-locked` is for keys that still work while the screen is locked, such as those for the volume.
- `always` is for keys that also work while a view has [`all-keys`](#locked-pointers), to get away from there.

Nobody else gets that key, not even input methods. If there are several for the same keys, the
one that was made last counts.

## Locking the screen

While there is a `lock`, nothing else is seen, and nothing outside it gets the focus, keys, pointers or
touches. Otherwise it is a view, which is on top of everything:

```
+lock screen class="absolute w-full h-full" focus-over { … }
@lock screen open
-lock screen
```

Only the prop `open` ends it. If the object goes away without it, because the program has crashed, the
screen stays black until there is another `lock` that is opened. Input methods aren't told about anything in
it, and `?screenshot` is answered with `error=locked`.

Only programs with the profile `lock` can make one, and nobody else can put anything into it. It is
[`byo-lock`](../../services/lock/LOCK.md) that does.
