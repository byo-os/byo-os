# Reading aloud

`byo-speech` reads text to people, with programs and voices that work offline: `say` on macOS, and
[Piper](https://github.com/rhasspy/piper) or [eSpeak NG](https://github.com/espeak-ng/espeak-ng) on Linux. Phones have
voices of their own (`phone.rs`). Nothing is sent to anyone.

```
.speak speech:main text="It is raining." seat=compositor:seat
.pause speech:main
.resume speech:main
.stop speech:main
```

| Prop of `.speak` | Meaning |
|---|---|
| `text` | what to read. A new one takes the place of what is read now |
| `language` | such as `de-AT`, if it is known. Without one, it finds out by itself, see [below](#languages) |
| `voice` | one of `voices`, instead of the one that people have chosen |
| `rate` | from 0.5 to 6, instead of theirs |
| `for` | an object that hears about it, with its whole ID |
| `seat` | who wants it |
| `quiet` | No panel, and nothing is said if there is no voice for a part of it. A screen reader uses that |

The object says what goes on:

```
+speech speech:main voices="say:Anna=Anna – German (DE)\n…" speaking paused
```

`voices` has a line for each, with what it is saved as and its name. `speaking` and `paused` are flags. `.look speech:main`
has it look for new voices.

With `for`, that object gets an event for each word, with where it is in `text`, in characters, and one at the end, however that came:

```
!speaking 4 text:app_-f-root from=12 to=17
!spoken 0 text:app_-f-root
```

No engine says when it is at which word. So the time for a sentence is divided by how long its words are, which is about right, and
exactly right again at the start of the next one.

## Languages

`detect.rs` in `libs/kit`, which `byo-translate` uses, too, says which language a text is in: by its letters, and for those that share the Latin or Cyrillic alphabet by words that nearly every
sentence has, such as “the” or “nicht”. That needs nothing else, and works for 50 languages. Each paragraph can be in another one, but a short one is taken
for that of the whole text. If there is too little to say, such as for a single word, the text is read with the voice that people have chosen, or in the language of the system.

A voice only reads languages that it knows. If there is none for a paragraph, that is left out, and the panel says so, with a button to
install one. The rest is read from there on once that is done.

## What people see

While it reads, there is a small [panel](../windows/WINDOWS.md#floating-panels) with the current words, and buttons to read slower or faster, to pause and
to stop. Another rate counts at once, also in the middle of a word, and is kept as the setting, as it is if someone changes that in the settings meanwhile. Closing
the panel stops, too. The settings in the domain `speech`
are `voice`, `rate` and `controls`, which shows that panel.

If there is no voice at all, a window offers what is needed: a voice for Piper, if there is one for it, or else eSpeak NG. The text is
read once that is there. macOS always has voices. Better ones can be downloaded in System Settings > Accessibility > Spoken Content.

If the chosen voice doesn’t know the language of a text, the best one that does reads it. `say:` is the voice that is chosen
in System Settings.

## In fields

The text daemon has “Speak Selection” in the menu of each `text-field`, and “Start Speaking” in Edit, as `speak` and
`stop-speaking` of `app-actions`. It marks the word that is heard. It never does that with passwords.

## Voices

They are components, see [`speech-voices.toml`](../components/list/speech-voices.toml): each is a folder in
`~/.local/share/byo/voices`, such as `en_US-kristin`, with `voice.onnx`, `voice.onnx.json` and what its makers say about it. Voices
of others for Piper work, too, if they are in such a folder, and Settings can remove them (`speech:installed`). We only offer those with licenses that allow everyone everything
that free software does.

## How it works

`text.rs` splits a text into sentences. `engine.rs` has a program turn each into sound, two before they are needed. It gets the text
through a pipe, so it isn’t in the list of processes. `say` can only write into a file, which is in a folder that nobody else can
open, and is gone right after. `player.rs` plays them. If the rate changes, it has the rest of what is there already played closer together or farther apart
(`wav::at_pace`), without another voice. What comes after that is made at the new rate. The output is closed when nothing was read for two seconds.

`byo_speech::setup` is the window that offers components one after the other, also for [`byo-dictation`](../dictation/DICTATION.md).
