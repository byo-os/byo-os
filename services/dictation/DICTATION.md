# Dictation

`byo-dictation` writes what someone says into the field that has the focus, while they speak. Unless someone has chosen an
[online service](#online-services) and agreed to it, that happens on this computer, so nothing that is said goes anywhere. Nothing of
it is ever in a file.

It is off until someone allows it to use the microphone, in the settings or when they first want to dictate. Then pressing Control
twice begins, in any app, as does “Start Dictation” in the menu of a field and in Edit. Escape, the same keys, or Done end it. So do
half a minute of silence, and leaving the field for nothing else.

```
.start dictation:main seat=compositor:seat
.stop dictation:main
.set-up dictation:main seat=compositor:seat
+dictation dictation:main languages="af=Afrikaans\n…" listening who=api.openai.com
```

Apps may not send these, as people should always know why the microphone is on. While it is, there is a
[panel](../windows/WINDOWS.md#floating-panels) with the level, and closing that ends it. If what is said goes to someone else, `who` says to whom, and so does the panel. It
is only turned on once a field has the focus, and passwords can’t be dictated.

| Setting in `dictation` | Meaning |
|---|---|
| `enabled` | whether it may use the microphone. `false` by default |
| `shortcut` | keys as in [`INPUT.md`](../../system/compositor/INPUT.md#shortcuts), such as `Control*2`, or `none` |
| `language` | `system`, a code such as `de`, or `auto`, which finds out for each sentence, and is wrong more often |
| `engine` | `whisper`, `live` or `online`, see below |
| `model` | `fast`, `balanced` or `accurate`, for `whisper` |
| `live-model` | `fast` or `accurate`, for `live` |
| `address`, `online-model` | the server for `online` and its model |
| `allowed` | servers that may hear what someone says |

## What is written when

`listen.rs` says when something begins that is louder than the noise around it, and when there is a pause of 0.7 seconds after it.
That is a sentence. While it lasts, the engine gets what was said as it comes, and says what it understands so far. That is in the
field as [unfinished text](../../system/compositor/INPUT.md#input-methods) (`.compose`), and changes until the sentence is over and
its final text replaces it (`.text`).

If someone presses a key that isn’t only a modifier, what can be seen becomes text before the key gets to the app, and the rest of
that sentence is dropped. The same if dictation ends. If someone goes to another field, the compositor makes text of it by itself. What
was said before that and wasn’t to be seen yet still goes to the first field, but only if that has the focus again once it is text:
the compositor doesn’t let input methods write anywhere else.

It asks the field for [`?text-context`](../../system/compositor/INPUT.md#input-methods) to know whether there has to be a space. In
English, “new line” and “new paragraph” do that, if there are pauses around them.

What the model writes about other sounds, such as `[BLANK_AUDIO]` or `(music)`, is left out.

## Engines

All of them are an `Engine` (`engine.rs`), and run in one thread after the other, so tests have one that only says what it got. If one
doesn’t work, an alert says why. Another one never takes over by itself.

### Whisper

[whisper.cpp](https://github.com/ggml-org/whisper.cpp) needs the package with `whisper-cli`, and one of the
[models](../components/list/speech-models.toml), which are in `~/.local/share/byo/speech-models`. A window offers what is missing. The
program has to be started each time and reads the model again, which takes about a third of a second for `balanced`, if it is still
in memory. It also gets all of the sentence each time. So there is only text while someone speaks if that is fast enough: the next
try waits until as much new sound is there as the last one took, and there are no more once one took longer than
2.5 seconds. The final text is always from the whole sentence.

### Live

[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) has models that are made for this, and go on where they were. `accurate` knows
35 languages, and takes up to as long as the sound itself on an old computer with four cores. `fast` is ten times as fast, but only
there for English, German and Spanish, so other languages take `accurate`.

Its own server listens on all networks in the versions that there are, so we don’t use that. `byo-dictation --recognize` loads the
library instead, in a process of its own (`sherpa.rs`), and gets samples through stdin. It ends with dictation, and so gives the memory
back. The structs there have to fit exactly the version in [`sherpa-onnx.toml`](../components/list/sherpa-onnx.toml).

### Online services

Any server with the transcription API of OpenAI works (`/v1/audio/transcriptions`), also one in one’s own network. `.set-up`, or
starting dictation, opens a window that names who will hear what someone says, and asks for the key. The button there takes only
people (`only-people`). Until someone has pressed it, no sound is recorded. It counts for one server only: another `address`
asks again. “Don’t Allow Anymore” there takes that back and removes the key.

A sentence is sent once it is over, as WAV over HTTPS (or HTTP, if it is this computer). If the server can stream its answer, that
appears as it comes. Text while someone still speaks would need the Realtime API over a WebSocket, which isn’t there yet.

The key is in `~/.local/share/byo-os/dictation/<server>.key`, which only the user can read, and never in the settings, in arguments
of a program or in a message to another one.

On macOS, the app that has started BYO/OS, such as Terminal, needs the permission for the microphone as well. If it doesn’t have that,
there is only silence, which an alert explains after a few seconds.

## Listening for commands

A program with a `voice-listener` object hears everything that someone says, without a field and until the object is gone:

```
+voice-listener voice
!heard 4 voice text="Click Sa" partial
!heard 5 voice text="Click Save."
```

`byo-accessibility` uses it for Voice Control, and nobody else may make one. It uses the same engine, model and language, and the same consent. While someone dictates as
always, the listener hears nothing. If the microphone or the recognizer doesn't work, it is only tried again once the object or a setting changes.

### What the computer plays

With `source=computer`, it hears what the computer plays instead, such as a video or a call, and no microphone is on. `byo-accessibility` uses that for Live Captions:

```
+voice-listener captions source=computer
!heard 6 captions text="To be or not" partial
```

This is always done on this computer, with `whisper` if someone has chosen an online service: who has agreed that a server hears what they say has not agreed that it hears
what they watch, or whoever they talk to. So it also works without `enabled`, which is about the microphone. Whisper finds out the language of each sentence, and `live` uses the one
of its model. Sentences end after shorter pauses, and after 8 seconds, as captions have to come while something is said.

Only one thing is heard at a time. Dictating comes first, then a listener for the microphone, then this one.
