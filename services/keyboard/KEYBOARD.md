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
| `pinned` | All the time, also if nothing takes text, but not next to the panel for desktops. The controls of `byo-panel` have a switch for it. The screen ends above it for everything else. Its keys then go to whatever has the focus, and its hide key goes back to `auto` |
| `never` | It isn't there at all, and nothing is between the keys and the apps |

It leaves when the focus does, a short moment later, as the next field may get it. Its hide key hides it until something gets the focus
again or someone touches the field once more. A key of a real keyboard that types or moves something hides it as well, and on a phone it stays away
until someone touches a field. Keys for the volume and so on don't count.

While it is there, it has a `reserve` with the flag `keyboard`, and `bottom` as its height. Windows keep their size, as their layout would jump
otherwise, and get that as their safe area at the bottom. It asks the field where the caret is, and has that shown with `.reveal`, or all of the field if it has one line. On a phone, the last 20
pixels of the keyboard have no keys, for the bar with which one goes home.

A finger that scrolls what is above, and gets to the keys, pulls them down with it. The compositor tells the `ime` so with `!pull`, see
[`INPUT.md`](../../system/compositor/INPUT.md#input-methods). Halfway down, or if the finger is fast, they stay away as after the hide key.
The `reserve` gets lower with them, with the flag `pulled`, so what they push up, such as the address bar of the browser, comes along.

With `pinned`, or if the panel for desktops is `docked`, it has a [`screen-inset`](../../system/compositor/SCREENS.md#a-part-that-is-taken-away) instead, so all
that there is becomes lower: also the home screen, the dock, panels and the lower bar of a phone. It can't be pulled down then. One that floats takes nothing away.

It is as wide as the screen, but not wider than 760 pixels, in the middle, unless there is space for the keys of a computer.

## On large screens

There is no type of device for tablets. From 700 to 600 pixels on, it has the keys of a computer keyboard: its proportions are those of a Mac
(`large.rs`), with the same gaps everywhere, and with the rows, signs and dead keys of the chosen layout (`full.rs`, `tables.rs`). Those with one more
key next to the left Shift, a high return key (an L that `high_key` puts together from rectangles), or the keys of Japan and Brazil have them where they belong. ⌘, ⌥ and ⌃, or Ctrl, Alt and a
window, are on the modifiers as `style` in [`key-bindings`](../settings/SETTINGS.md) says. Those of a Mac have their names below them if the keys are
large enough, on the side where the space bar is. `large-keys` adds `navigation` (arrows, Home and so on) or
`numbers` (these and a number pad), if they fit, and `function-keys` a row with F1 to F12.

## Where it is

`place`, and `place-sideways` while a phone is on its side. Holding the hide key offers the same.

| Value | |
|---|---|
| `full` | As wide as it gets |
| `left`, `right` | For one hand: nearer to that side, or a column at that side of a phone on its side |
| `split` | Two halves at the sides. Each has one more column of the other half, without anything on it, for thumbs that are used to that, and a space bar up to its edge. From 600 pixels on, they float |
| `floating` | A small one, which can be moved at its handle. Where it is then is in `moved` |

One that floats takes no space from windows, and what is between two halves can be touched.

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
| `panel-place` | `floating`, `docked` at the bottom of the screen, or `screen`: one that isn't the main one is only a keyboard, such as the lower one of a laptop with two |
| `panel-keys` | `navigation` or `numbers`, as above |
| `panel-trackpad` | A trackpad below the keys, if it is docked or fills a screen |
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
| Shift | Once for one letter, twice for all of them, or held by another finger. Twice also selects with arrows and the like. Sliding from it to a letter is a capital one |
| 123 | Numbers and signs, and from there to symbols. Sliding from it to a sign types that, and comes back. A space or an apostrophe goes back to the letters |
| Backspace | At once, and again after a moment, faster and faster. With Shift or ⌥, it deletes what is after the caret |
| Space | Held, it moves the caret: 9 pixels are a character, and 22 a line. The keys have nothing on them then. A tap of a second finger selects the word there, two taps the line, three the paragraph and four everything, and while the second finger stays, moving extends what is selected. With `full-stops`, a second space right after a word makes it a full stop |
| Return | Shows what it does, if the field says so with `enter` (`search`, `go`, `send`, `next`, `done`) or is for searching or addresses |
| Globe | If there are several languages: the next one, or held, all of them |
| Smiley | A [`character-view`](../characters/CHARACTERS.md) with emoji, which scrolls `sideways`, in the order that people know from phones. There are also pages for characters and stickers |
| Microphone | [Dictation](../dictation/DICTATION.md), if there is one (`dictation-key`) |

Holding a letter or a sign offers what is similar, those of the language first. The one that was held is right below the finger, so lifting it types that.

Sentences begin with a capital letter in fields for text (`capitals`), or all words or letters if the field says that. To know where that is, it asks for 200 characters around the caret
(`?text-context`), after someone has typed and each second, as nobody tells when the caret moves. Fields that don't answer, such as terminals, get exactly
what is pressed.

What the keys are depends on the `input-purpose` of the field, or `inputmode` of a website:

| Purpose | |
|---|---|
| `text`, `search` | Letters, and emoji |
| `social` | Also `@` and `#` |
| `email` | Also `@` and `.` |
| `url` | Also `.`, `/` and `.com`. Holding that offers others |
| `digits`, `numeric` | Large keys for digits |
| `number`, `decimal` | Also a comma, a dot and minus |
| `calculator` | The same, with 7 8 9 at the top |
| `phone`, `tel` | Also `+`, `*` and `#` |
| `terminal` | Letters, and nothing is corrected. Above them are esc, tab, ctrl, arrows and so on |
| `code` | The same, with brackets, quotes, `;`, `_` and so on |
| `password` | Letters, see below |

`number-pad=calculator` has 7 8 9 at the top everywhere but for phone numbers.

## Keys that not everyone wants

| Setting | |
|---|---|
| `number-row` | Digits above the letters |
| `modifiers` | Ctrl, Alt and so on above the letters: `auto` (for `terminal` and `code`), `always` or `never`. They stay for the next key, which then does what it does with a real keyboard, as a shortcut, too |
| `arrows` | Arrows between the space bar and the return key, with up and down sharing a key as on a Mac |
| `writing-tools` | A key for the [writing tools](../assistant/ASSISTANT.md#writing-tools), if a provider was chosen |
| `trackpad` | A page that moves a pointer on this device, which is there as long as the page. Two fingers scroll |
| `stickers` | A page with the pictures in `~/.local/share/byo-os/stickers`. They are pasted, and say with `sticker` in the `clipboard` that they are some |

## Languages

`layouts` has those that someone wants, such as `en de+dvorak`. With `auto`, they are those of the keyboards of the computer (`XKB_DEFAULT_LAYOUT`,
`/etc/default/keyboard`, or the file for X11). If that is only the American one, which many leave as it is, the language of the system counts. They
are in `src/layouts.rs`:

English (US) `en`, English (UK) `en-gb`, Catalan `ca`, Czech `cs`, Danish `da`, German `de`, German (Switzerland) `de-ch`, Estonian `et`, Spanish
`es`, French `fr`, French (Canada) `fr-ca`, French (Switzerland) `fr-ch`, Croatian `hr`, Indonesian `id`, Icelandic `is`, Italian `it`, Latvian `lv`,
Lithuanian `lt`, Hungarian `hu`, Dutch `nl`, Dutch (Belgium) `nl-be`, Norwegian `no`, Polish `pl`, Portuguese `pt`, Portuguese (Brazil) `pt-br`,
Romanian `ro`, Albanian `sq`, Slovenian `sl`, Slovak `sk`, Serbian (Latin) `sr-latn`, Finnish `fi`, Swedish `sv`, Turkish `tr`, Greek `el`, Belarusian
`be`, Bulgarian `bg`, Bulgarian (Phonetic) `bg-phonetic`, Kazakh `kk`, Macedonian `mk`, Russian `ru`, Serbian `sr`, Ukrainian `uk`, Georgian `ka`,
Armenian `hy`, Hebrew `he`, Arabic `ar`, Persian `fa`, Urdu `ur`, Hindi `hi`, Thai `th`.

Those with Latin letters can have another arrangement after a `+`: `qwerty`, `qwertz`, `azerty`, `dvorak`, `colemak`, `colemak-dh` or `bepo`. What holding a key
offers stays that of the language. `bg-phonetic` is the one of Bulgarian where letters are where similar Latin ones are.

Korean, Japanese and Chinese come from [`byo-input`](../input/INPUT_METHODS.md), with the list that people have there. The keys have the letters of each: what
they send are the keys of an American keyboard, which its input methods expect. The globe goes through these as well, with `.use`, and follows if
someone changes them elsewhere. Candidates are above the keys: `candidates=44` in the `reserve` says that there are so many pixels for them, and
`byo-input` draws them there.

Settings shows all of them as one list, also those that are there because of `auto`, which is what stays in the file while they are the same. The names of
the usual arrangements, such as ABNT2, are in `usual_name`.

`us-international` is only about real keyboards, and has the same letters here as `abc`: those with accents are there if one holds a key.

### A few large keys

`pads` has the layouts that should have nine or twelve keys with several letters each, such as `en japanese pinyin` (`pads.rs`):

- Alphabets: with `pad-typing=predictive`, each key is pressed once, and the dictionary finds the word. With `multitap`, it is pressed until it is the right letter.
- Japanese: kana, by pressing a key several times or by sliding to a side.
- Korean: the keys of Cheonjiin, where ㆍ, ㅡ and ㅣ make all vowels.
- Pinyin: each key once. `byo-input` finds the syllables.

## Words

Above the keys are words that someone may want to type (`suggestions`). The one in the middle is what a space makes of what was typed, if that is very
likely a mistake (`corrections`). The first one is what was typed, for whoever wants exactly that, and Backspace right after a correction takes it back. Words come from:

- how common words are: a download from Settings › Components, which is made from `wordfreq`. Files `~/.local/share/byo-os/words/<language>.txt` with a word and
  a number per line count more,
- the dictionaries for spelling, with all forms of each word, if they are there, and
- what someone has typed before (`learn`), which stays in `~/.local/state`, and is only learned from fields that check spelling. `.forget screen-keys` deletes it.

Without any of them, there are no words, and nothing is corrected. With `multilingual`, words of all chosen languages are offered together, and holding a letter offers what
the others have, too. Fields with `spelling=off` and those for passwords, addresses and so on get no words.

### What fits the sentence

With the download “Language model for typing”, [`byo-inference`](../inference/INFERENCE.md) says how well each word fits what is before it. The words are still those from
above, in another order, so it can't invent any. It changes three things:

- what is offered: words that fit come first, and there are some after a space, before anything is typed,
- which word a mistake is corrected to, but never whether it is one, and
- which word was drawn with `swipe`. Another one that fits better replaces the one that is there, but only in the first 0.7 seconds.

It is asked again for each letter, which takes about 20 ms, and the words from before stay for up to 90 ms until there is an answer, so that they don't change twice. Without
one, all is as it is without the model. With `phrases`, several words at once are offered on the right if they are likely. They are at least six letters shorter
to type like that. This is off at first, as they are right about half of the time.

It gets at most the last 200 characters, and nothing from fields that get no words.

Holding a word asks whether it should never be offered again. These words are in `never`.

The same words say which letters are likely next. Close to an edge between two keys, a finger means the likely one. Nobody sees this.

With `swipe`, a finger that goes over the letters without leaving them writes a word. How that and the corrections are found is in
[`WORDS.md`](../../libs/words/WORDS.md).

`emoji-suggestions` offers 🍕 for “pizza”. `smart-punctuation` makes “ ” of \" and – of two hyphens, where the language has these.

### What apps can offer

An app knows better what someone may write in its fields, such as the names of people in a conversation, or answers:

```
+typing-hints reply-words for=reply words="Mordor\nFrodo" phrases="On my way!\nI can't today."
```

`for` is a field of the same app, and there is one per line in the others. `phrases` are offered while the field is empty, and words once they fit what is typed. Only the
keyboard may see these objects. They come before all others, and aren't learned.

## Other settings

| Key | |
|---|---|
| `size` | `small`, `normal` or `large` keys |
| `capitals` | Sentences begin with a capital letter |
| `full-stops` | Two spaces make a full stop |
| `previews` | The letter is shown above the finger |
| `sounds`, `haptics` | Keys click, or the device vibrates a bit. [`byo-hardware`](../hardware/HARDWARE.md#feeling-keys) does that |

## With a controller

If someone confirms on a text field with a [controller](../controllers/CONTROLLERS.md#without-a-game), its `!focus` says `entered`. The keyboard comes, and its `keyboard` object has the flag `steered`:
`byo-controllers` then sends all buttons there, as keys such as `GamepadWest`. A ring, which looks like the one around what has the focus, goes from key to key (`service/steering.rs`). Presses from before the keys
can be seen don't count.

## Passwords

While someone types a password, keys don't look pressed, no letter is shown above a finger, and nobody asks what is in the field. There are no emoji
and no capital letters by themselves. Input methods get nothing of it, so the keys have Latin letters. What was typed is never kept or logged,
whatever the field is.

The [lock screen](../lock/LOCK.md) hides everything else and tells no `ime` what someone does there, so this keyboard can't be on it.
It has keys of its own, with the same layouts, also on a desktop.

## What it may do

It has no [profile](../../system/orchestrator/FIREWALL.md), but a few rules: to have an `ime` and a `keyboard`, to ask fields for the text at the
caret, move that, insert and paste, and give the focus back, to move the pointer of this computer for its trackpad, and to ask for dictation, writing tools, clicks and what fits a sentence. So it
can't see what others show, or read what is copied.

## How it works

| File | |
|---|---|
| `layouts.rs` | What is on the keys of each language, variants, and which layout someone needs |
| `board.rs` | Where each key is, and which one a finger means |
| `pads.rs` | A few large keys with several letters each |
| `large.rs` | Where the keys of a computer keyboard are |
| `words.rs` | The words of each language, and what was learned |
| `track.rs` | The trackpad |
| `mods.rs` | Shift, Ctrl and so on |
| `service/fitting.rs` | Asking the language model what fits |
| `field.rs` | What has the focus, and whether a sentence begins there |
| `draw.rs` | What one sees |
| `full.rs`, `tables.rs` | What is on the keys of a computer keyboard, and accents. The second one is made by `tables/make.py` from xkeyboard-config |
| `desk.rs` | The panel on a desktop |
| `service.rs` | When all of it is there. What fingers and keys do, and words, are in the folder `service` |

The keys get no events themselves. The view around them gets all fingers and captures them, as only the whole knows which key is the closest.
What it looks like is up to the skins `keyboard…`, see [`THEMES.md`](../../assets/themes/THEMES.md#names-of-skins).

Handwriting isn't there yet, as it needs a model for that.

To try it on a computer, start `byo-compositor --size 390x844` with `device=phone`, or have it with
`byo-settings write keyboard show always`.
