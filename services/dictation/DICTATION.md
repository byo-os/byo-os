# Dictation

`byo-dictation` writes what someone says into the field that has the focus. It uses
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) on this computer, so nothing that is said goes anywhere, and nothing of it
is ever in a file.

It is off until someone allows it to use the microphone, in the settings or when they first want to dictate. Then pressing Control
twice begins, in any app, as does “Start Dictation” in the menu of a field and in Edit. Escape, the same keys, or Done end it. So do
half a minute of silence, and leaving the field for nothing else.

```
.start dictation:main seat=compositor:seat
.stop dictation:main
+dictation dictation:main languages="af=Afrikaans\n…" listening
```

Apps may not send these, as people should always know why the microphone is on. While it is, there is a
[panel](../windows/WINDOWS.md#floating-panels) with the level, and closing that ends it. It
is only turned on once a field has the focus, and passwords can’t be dictated.

| Setting in `dictation` | Meaning |
|---|---|
| `enabled` | whether it may use the microphone. `false` by default |
| `shortcut` | keys as in [`INPUT.md`](../../system/compositor/INPUT.md#shortcuts), such as `Control*2`, or `none` |
| `language` | `system`, a code such as `de`, or `auto`, which finds out for each sentence, and is wrong more often |
| `model` | `fast`, `balanced` or `accurate` |

## What is written when

`listen.rs` waits for a pause of 0.7 seconds after something that is louder than the noise around it. What was said until then goes to
`whisper-cli` through a pipe, and its answer to the field. So text comes sentence by sentence, not word by word. If someone goes
to another field, what was said before still goes to the first, but only if that still has the focus once it is text: the
compositor doesn’t let input methods write anywhere else.

It asks the field for [`?text-context`](../../system/compositor/INPUT.md#input-methods) to know whether there has to be a space. In
English, “new line” and “new paragraph” do that, if there are pauses around them.

What the model writes about other sounds, such as `[BLANK_AUDIO]` or `(music)`, is left out.

## What it needs

The package with `whisper-cli`, and one of the [models](../components/list/speech-models.toml), which are in
`~/.local/share/byo/speech-models`. A window offers what is missing. A program can only be started for each sentence and has to read
the model each time, which takes about a third of a second for `balanced`, if it is still in memory.

On macOS, the app that has started BYO/OS, such as Terminal, needs the permission for the microphone as well. If it doesn’t have that,
there is only silence, which an alert explains after a few seconds.
