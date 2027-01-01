# The keyboard on the screen

`byo-keyboard` is for phones, and for others who have a touchscreen but no keyboard at hand. It is an ordinary client with a `keyboard` and an
`ime`, as in [`INPUT.md`](../../system/compositor/INPUT.md#input-methods). Its keys go through the input methods like those of any other
keyboard, and pressing them never changes what has the focus.

```
+keyboard screen-keys name="On-Screen Keyboard" seat=compositor:seat
+ime screen-ime on-screen
+reserve space bottom=273 keyboard
.keydown screen-keys key=a code=KeyA text=a
```

The `ime` is only there to hear what has the focus. It takes no keys.

## When it is there

With `show` in the domain `keyboard`:

| Value | |
|---|---|
| `auto` | On a phone (`device=phone`), whenever something that takes text has the focus. Elsewhere, only if someone has touched the field |
| `always` | Whenever something that takes text has the focus |
| `never` | It isn't there at all, and nothing is between the keys and the apps |

It leaves when the focus does, a short moment later, as the next field may get it. Its hide key hides it until something gets the focus
again or someone touches the field once more. A key of a real keyboard that types or moves something hides it as well, and on a phone it stays away
until someone touches a field. Keys for the volume and so on don't count.

While it is there, it has a `reserve` with the flag `keyboard`, and `bottom` as its height. Windows keep their size, as their layout would jump
otherwise, and get that as their safe area at the bottom. It asks the field where the caret is, and has that shown with `.reveal`, or all of the field if it has one line. On a phone, the last 20
pixels of the keyboard have no keys, for the bar with which one goes home.

It is as wide as the screen, but not wider than 760 pixels, in the middle.

## With several screens

If one of them is a phone, such as one that is [connected to a monitor](../DEVICES.md), it asks with `?measure` where what has the focus is, and is on that screen, with
`screen=<id>` on its views and in its `reserve`. So with `auto`, it comes on the phone for what is on the phone, and never on the monitor, unless a finger
has touched a field there. If the window goes to another screen (`screen` in `window-info`), it asks again.

With only a phone, or only desktops, it is on the main screen, and asks nobody.

## On a desktop

`byo-settings write keyboard panel true` shows a small panel with all keys of a computer keyboard, for the mouse, a pen or a finger. So does “Show
Keyboard” in the menu for [input sources](../input/INPUT_METHODS.md), in the settings, and with the `tray-item` of this program, which is only in the
menu bar while the panel is there, unless people want it there always. The panel is an ordinary
[`floating-panel`](../windows/WINDOWS.md): it never has the focus, takes no space from windows, and is where people have put it. The corner at the
bottom right resizes it. While it is there, the other keyboard doesn't come on desktops. Phones have only that one. With a phone next to
a monitor, the panel is on the monitor.

| Key in the domain `keyboard` | |
|---|---|
| `panel` | Whether it is there, `true` or `false` |
| `panel-width` | How wide it is, from 420 to 1200 pixels. It is as high as that needs |
| `function-keys` | It has a row with Escape, F1 to F12 and Delete |

Its keys are where they are on a PC keyboard of the chosen layout, which are the same `layouts`, and the globe goes through them. They count when they are
pressed, and again while they are held. ⇧, Ctrl, Alt, ⌘ and AltGr stay for the next key. Pressed twice, they stay until the third time. Programs get
`.keydown` and `.keyup` for them, so shortcuts that end with the release of ⌘ work.

Accents that wait for a letter have another color, and all letters then show what they would be. The space bar types the accent alone, and ⌫ takes it back.
They are composed here, and input methods aren't asked.

If someone presses a key of a real keyboard, it looks pressed here, too. This is known only from what the `ime` hears anyway: keys that are
pressed while something takes text, and never in a field for passwords. There is no rule for more than that, so nothing lights up while no field has the
focus. While a field for passwords has it, the keys here don't look pressed either.

## Keys

- A key is pressed as soon as a finger is there, and counts when the finger leaves. Whoever slides to another key means that one.
- What is between keys belongs to the closest one.
- With two thumbs, the first key counts as soon as the second finger is there, so no letter gets lost or is in the wrong place.
- The letter is shown above the finger, unless the screen is so wide that keys are larger than fingers, or `previews` is off.

| | |
|---|---|
| Shift | Once for one letter, twice for all of them, or held by another finger. Sliding from it to a letter is a capital one |
| 123 | Numbers and signs, and from there to symbols. Sliding from it to a sign types that, and comes back. A space or an apostrophe goes back to the letters |
| Backspace | At once, and again after a moment, faster and faster |
| Space | Held, it moves the caret: 9 pixels are a character, and 22 a line. The keys have nothing on them then. With `full-stops`, a second space right after a word makes it a full stop |
| Return | Shows what it does, if the field says so or is for searching or addresses |
| Globe | If there are several languages: the next one, or held, all of them |
| Smiley | A [`character-view`](../characters/CHARACTERS.md) with emoji |

Holding a letter or a sign offers what is similar, those of the language first. The one that was held is right below the finger, so lifting it types that.

Sentences begin with a capital letter in fields for text (`capitals`), or all words or letters if the field says that. To know where that is, it asks for 200 characters around the caret
(`?text-context`), after someone has typed and each second, as nobody tells when the caret moves. Fields that don't answer, such as terminals, get exactly
what is pressed.

What the keys are depends on the `input-purpose` of the field, or `inputmode` of a website:

| Purpose | |
|---|---|
| `text`, `search` | Letters, and emoji |
| `email` | Also `@` and `.` |
| `url` | Also `.`, `/` and `.com`. Holding that offers others |
| `digits`, `numeric` | Large keys for digits |
| `number`, `decimal` | Also a comma, a dot and minus |
| `phone`, `tel` | Also `+`, `*` and `#` |
| `terminal` | Letters, and nothing is corrected |
| `password` | Letters, see below |

## Languages

`layouts` has those that someone wants, such as `en de`: `en`, `en-gb`, `de`, `fr`, `es`, `pt`, `pt-br`, `it`, `sv`, `fi`, `da` and `no`. With
`auto`, they are those of the keyboards of the computer (`XKB_DEFAULT_LAYOUT`, `/etc/default/keyboard`, or the file for X11). If that is only the
American one, which many leave as it is, the language of the system counts. They are tables in `src/layouts.rs`.

Korean, Japanese and Chinese come from [`byo-input`](../input/INPUT_METHODS.md), with the list that people have there. The keys have the letters of each: what
they send are the keys of an American keyboard, which its input methods expect. The globe goes through these as well, with `.use`, and follows if
someone changes them elsewhere. Candidates are above the keys: `candidates=44` in the `reserve` says that there are so many pixels for them, and
`byo-input` draws them there.

`us-international` is only about real keyboards, and has the same letters here as `abc`: those with accents are there if one holds a key.

## Other settings

| Key | |
|---|---|
| `size` | `small`, `normal` or `large` keys |
| `capitals` | Sentences begin with a capital letter |
| `full-stops` | Two spaces make a full stop |
| `previews` | The letter is shown above the finger |

## Passwords

While someone types a password, keys don't look pressed, no letter is shown above a finger, and nobody asks what is in the field. There are no emoji
and no capital letters by themselves. Input methods get nothing of it, so the keys have Latin letters. What was typed is never kept or logged,
whatever the field is.

The [lock screen](../lock/LOCK.md) hides everything else and tells no `ime` what someone does there, so this keyboard can't be on it.
It has keys of its own, with the same layouts, also on a desktop.

## What it may do

It has no [profile](../../system/orchestrator/FIREWALL.md), but two rules: to have an `ime` and a `keyboard`, and to ask fields for the text at the
caret, move that, insert emoji and give the focus back. So it can't click, see what others show, or read what is copied.

## How it works

| File | |
|---|---|
| `layouts.rs` | What is on the keys of each language, variants, and which layout someone needs |
| `board.rs` | Where each key is, and which one a finger means |
| `field.rs` | What has the focus, and whether a sentence begins there |
| `draw.rs` | What one sees |
| `full.rs` | What is on the keys of a computer keyboard, and accents |
| `desk.rs` | The panel on a desktop |
| `service.rs` | What fingers do, and when all of it is there |

The keys get no events themselves. The view around them gets all fingers and captures them, as only the whole knows which key is the closest.
What it looks like is up to the skins `keyboard…`, see [`THEMES.md`](../../assets/themes/THEMES.md#names-of-skins).

There are no suggestions of words: the spell checker of the text daemon has no interface for others.

To try it on a computer, start `byo-compositor --size 390x844` with `device=phone`, or have it with
`byo-settings write keyboard show always`.
