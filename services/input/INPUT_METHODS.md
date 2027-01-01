# Input methods

`byo-input` is for typing Korean, Japanese and Chinese, and letters with accents on an American keyboard. It is an ordinary client with an `ime` for each seat that needs
one, as in [`INPUT.md`](../../system/compositor/INPUT.md#input-methods). This is still an experiment: it is good enough to
write with, but others know more words.

## Sources

What someone can type with is a list, in the order that they like. Each seat has its own of them at a time:

```sh
byo-settings write input sources -list abc japanese pinyin
```

| Source | |
|---|---|
| `abc` | none: keys type what is on them. This is all that there is at first |
| `us-international` | an American keyboard with keys for accents, on any keyboard |
| `korean` | Hangul with two sets of letters (Dubeolsik, KS X 5002) |
| `korean-3` | with three sets (Sebeolsik 391) |
| `japanese` | Latin letters become kana, and those kanji |
| `pinyin` | simplified Chinese |
| `pinyin-traditional` | traditional Chinese |
| `zhuyin` | traditional Chinese with the letters of Taiwan, on the standard keyboard (Dachen) |

While someone types with `abc`, there is no `ime`, so nothing is between the keys and the app.

| Keys | |
|---|---|
| ⌃Space | The source before this one, and back again |
| ⌃⌥Space | The next one in the list |
| かな or 한/영 | To Japanese or Korean. 한/영 goes back as well |
| 英数 | To `abc` or `us-international`, or Latin letters if there is neither |

What it is now is shown next to the caret for a moment. If there is more than one source, the panel has an item with a
character for it, and a menu. Caps Lock stays what it is.

The other settings in `input` are all on (`true`) at first, except for `similar-sounds`:

| Key | |
|---|---|
| `predictions` | Japanese words are offered while one still types them |
| `wide-space` | the space bar types a full-width space in Japanese. With Shift, it is the usual one |
| `shift-switches` | Shift alone changes between Chinese and English |
| `wide-punctuation` | 。 and ， in Chinese |
| `similar-sounds` | z is also zh, c ch, s sh, and n at the end of a syllable ng |
| `learn` | what was chosen comes first the next time |

## U.S. International

The keys `'`, `"`, `` ` ``, `^` and `~` wait for the next one, which gets an accent: é, ü, à, ô, ñ, and ç for `'` and c. Only letters that
Windows and macOS have there do, so `don't` and `it's` can be typed as always.

| Then | |
|---|---|
| Space | The accent alone, such as `'` |
| A letter or sign that it doesn't fit, or an accent | Both |
| Backspace, Escape | Neither |
| Anything else | The accent, and then what the key does |

The right Alt key, or both Option keys on a Mac, have more: ⌥E is é, ⌥S is ß, ⌥5 is €, ⌥/ is ¿, and with Shift ⌥⇧E is É. All of them are in
`src/international.rs`. What has nothing there goes to the app, with whatever the system has for it.

It is about where keys are, like the layouts of the system. Keys that mean the same without it go to the app as they are. Keys of a
[keyboard on the screen](../keyboard/KEYBOARD.md) aren't changed. In fields for passwords, the keys type what is on them, as in all input methods.

One doesn't need this for the accents of the layout that was chosen in macOS or Linux, which work with `abc`, see
[`INPUT.md`](../../system/compositor/INPUT.md#text).

## Korean

Letters become syllables. If a vowel comes after a consonant at the end of one, that belongs to the next syllable: 한 and
ㅏ are 하나. Backspace takes back a letter as long as the syllable isn't finished. A syllable is in the text as soon as the
next one starts, or any other key is pressed. There is no Hanja.

## Japanese

| Keys | While typing | After converting |
|---|---|---|
| Space, 変換 | Convert | The next candidate. With Shift, the last one |
| ↓, ↑ | Predictions | The next and last candidate |
| Tab | Predictions | The next candidate |
| 1 to 9 | Choose, if one is marked | Choose, if they are shown |
| Page Up, Page Down | | Pages |
| ←, → | Move the caret | Another segment |
| ⇧←, ⇧→ | | Make the segment shorter or longer |
| Enter | Done | Done |
| Escape | Remove all | Back to the kana |
| Backspace | Remove a character | Back to the kana |
| F6, ⌃J | Hiragana | the same, for the segment |
| F7, ⌃K | Katakana | |
| F8, ⌃; | Half-width katakana | |
| F9, ⌃L | Full-width Latin letters. Again: capital ones | |
| F10, ⌃' | Latin letters. Again: capital ones | |
| 無変換 | One of these after the other | |

Typing goes on without Enter: the next letter finishes what is there. ⌃⇧J, ⌃⇧K, ⌃⇧L and ⌃⇧; stay in hiragana, katakana,
full-width and ordinary Latin letters, as the menu does. A capital letter begins a Latin word, until it is finished or
Shift is pressed alone.

## Chinese

What is typed is shown in syllables, and what it could be below it.

| Keys | |
|---|---|
| Space | Choose the marked one, which is the first |
| 1 to 9 | Choose that one. If it is only for a part, the rest stays |
| ←, → | Mark another one |
| `-`, `=`, ↑, ↓, Page Up, Page Down | Pages |
| `'` | Begins another syllable: `xi'an` |
| Enter | Leave the letters as they are |
| Escape | Take back the last part that was chosen, or remove all |
| Shift | English, and back again |

Punctuation takes the first candidate for all that is there. After a digit, a dot is a dot. A capital letter in the middle
makes it a Latin word.

With zhuyin, a tone ends each syllable, and the space bar is the first one. What is there becomes characters by itself. As
the digits are letters, one has to ask for others with Space or ↓ after a syllable, and can use digits then. Enter is
the end. Punctuation is on the keys with Shift (`<` is ，, `>` is 。), `'` is 、, and brackets are 「」.

## Dictionaries

They are in [`libs/conversion`](../../libs/conversion), and are a download of their own. Korean needs none. Without one,
Japanese still types kana, and Chinese what was typed. The window at the caret then says what is missing and offers to
download it, as do the menu of the panel and the settings. That is a [`task`](../DESKTOP.md#tasks).

The download is done by `libs/conversion/fetch.sh`. It writes how far it is to its stdout, as `progress <done> <total>` in
bytes, and what went wrong to stderr, the last line of which people get to see.

The menu also has “Show Keyboard”, for the [keyboard on a desktop](../keyboard/KEYBOARD.md#on-a-desktop). It only changes the setting
`keyboard panel`, which `byo-keyboard` follows.

## For other programs

There is always one object that says what there is:

```
+input-methods input:methods available="abc=ABC\nkorean=Korean (2-Set)…" chosen="abc\nkorean" missing="Japanese, Chinese" fetching trouble="…"
.fetch input:methods
.forget input:methods
.use input:methods source=korean seat=compositor:seat
```

- `available` has all sources, one per line: what the setting needs, and what it is called.
- `chosen` has those that someone has in the setting.
- `missing` says which dictionaries aren't there, though something in the list needs them. `.fetch` downloads them.
- `fetching` is there while that goes on, and `trouble` says why it has failed.
- `.forget` removes all that was learned.
- `.use` has a seat type with another one of those that are `chosen`.

Once a seat has another source than at first, there is an object that says which one, `+input-source input:source-1
seat=compositor:seat source=korean`.

### Above a keyboard on the screen

A [`reserve`](../windows/WINDOWS.md#panels) with the flag `keyboard` belongs to a [keyboard on the screen](../keyboard/KEYBOARD.md). What is at the caret
stays above it. If it says `candidates=44`, so much of its height at the top is for candidates: they are next to each other there, and
a finger can move them. They have no numbers, as there are no keys for those.

With several [screens](../../system/compositor/SCREENS.md), such as a phone next to a monitor, that is only so for fields on the `screen` of the `reserve`.
What someone types elsewhere has its candidates at the caret, on the screen that this is on.

Its keys with several letters, for `pinyin` and `pinyin-traditional`, send `②` to `⑨` for abc to wxyz, which are any of these letters, see
[`CONVERSION.md`](../../libs/conversion/CONVERSION.md#chinese). Kana and Hangul come as they are, as the keyboard has put them together itself.

## What is kept

- What someone is composing goes to the app only, and is in no log.
- Only words from the dictionaries that someone has chosen are remembered, not what they typed otherwise. They are in
  `~/.local/share/byo-os/input`, in text files that only the user can read.
- Password fields never get to an input method, which the compositor sees to. The text around the caret comes with the answer
  that says where that is (`?text-context`), and isn't looked at.
- The source of each seat is in a `state` object, so that it is the same after a crash.

## How it works

Each way to type is an engine (`src/engine.rs`): a key goes in, and text that is done comes out, as well as what is composed
and what can be chosen. They know nothing about the protocol, and take their words from a trait (`src/words.rs`), so tests
have a dictionary of a few words. `src/service.rs` does the rest.

If an engine doesn't want a key, what is composed is finished first, and the app gets the key after that. So ⌘S saves
what one sees.

To know where the window goes, it asks for the caret when a composition begins, *before* it sends that: then the answer is
about the text without it, however fast someone types. The index of any part of the composition follows from that.

If the focus moves, the compositor inserts what was composed. For Pinyin, that is with the spaces between the syllables.
