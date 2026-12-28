# Pictures and videos of the screen

`byo-capture` takes them, as on a Mac:

| Key | |
|---|---|
| ⇧⌘3, PrintScreen | All of the screen. With several, there is a file for each |
| ⇧⌘4, Shift+PrintScreen | A part of it, which one draws. The size is next to the pointer |
| ⇧⌘5 | A bar with all that there is, also for videos |
| with Control | The picture goes to the clipboard, and there is no file |
| ⌃⌘⎋ | Stop recording |

While one draws an area:

- The space bar moves all of it while the pointer is pressed. Shift makes it a square, and Alt lets it grow in all
  directions.
- Before that, the space bar changes to windows and back. A click takes the one below the pointer, without what is in
  front of it, with its shadow, and nothing around it.
- Escape ends it.

With the bar, the area stays: it can be moved, its edges and corners can be dragged, and Enter or the button takes it. The
options have where to save, a timer, whether the pointer is on it, and what to record besides the pictures.

Afterwards there is a small picture in the corner for a few seconds. A click opens it, it can be dragged to where it is
needed, and the right button has a menu. The file exists already, so nothing is lost if one ignores it. With
“Share…” of that menu, it stays until someone has chosen who gets it.

## Colors

The flag `colors` of our `capture-tool` says that others can ask for a color of the screen:

```
?color 0 capture:capture seat=compositor:seat
.color 0 value="#1d4ed8"
```

A magnifier with the pixels around the pointer comes up. A click takes the one in the middle, and so does Enter, after the arrow
keys have moved it by one pixel, or by ten with Shift. Escape answers `error=cancelled`, and so does anything else that needs
the screen, such as ⇧⌘4. With `error=locked`, the screen was locked.

The colors are those from when it was asked, even if something moves. Whoever asks gets the one that a person has chosen, and
nothing else. Even so, programs need a rule for it, such as `allow ask capture-tool?color`, and apps that aren't ours have to ask people for
the permission `screen`.

### What is below the pointer

The flag `pixels` is for programs that show the color below the pointer all the time, wherever that is, such as
[`byo-color-meter`](../../apps/color-meter):

```
?pixels 0 capture:capture size=17
.pixels 0 x=812 y=344 size=17 scale=2 time=81234567 pixels="1d4ed81d4ed8ffffff…"

?pixels 1 capture:capture size=17 since=81234567 last="812 344"
```

| Prop | |
|---|---|
| `size` | So many pixels in each direction, up to 33, of the screen and not logical ones. It is an odd number, so that one is in the middle |
| `x`, `y` | There instead of where the pointer is, or only in one direction |
| `since`, `last` | The `time` and the `x` and `y` of the answer before. The next one then only comes once there is something else on the screen, or the pointer has moved |

`pixels` has six digits for each, row by row, and six dots for those beyond the edge of the screen. Whoever wants them for longer asks again and
again, as often as needed. So nothing is done for a program that has ended, or whose window is hidden. With `error=locked`, the screen is locked.

There is no sign for it in the menu bar, as it is so little. The profile `color-meter` allows it, and other apps need the permission `screen`. While it is in use, we can't
tell whether another program records the screen as well, so there is no sign for that either.

## Recording

A red sign is in the menu bar as long as something is recorded, and a click on it stops that. Its menu can also pause it.
Where a window fills the screen, and there is no menu bar, there is a red dot at the top. Around a part of the screen, there is
a red line, which isn't on the video. If the screen is locked, nothing is recorded until it is open again.

Videos need the program `ffmpeg`. The bar says [how to get it](../COMPONENTS.md) if it isn't there. We use the program and not its libraries, as

- nothing has to be built or linked, and it works the same on Linux and macOS;
- it has whatever the computer has: VideoToolbox on a Mac, else x264, OpenH264 or MPEG-4, in this order;
- a video that it can't make doesn't take us down with it.

It gets a Matroska stream of raw pictures, each with the time when it was on the screen (`mkv.rs`), and sound with 48 kHz
(`mixer.rs`). So there are only pictures when something changes, and nothing gets out of step. The recorder asks for the next
picture once the encoder has taken the last one, so the screen never waits.

Until it is done, the video is in `$XDG_DATA_HOME/byo-os/capture` (or `~/.local/share/byo-os/capture`) as `.mkv`, which can be read even
if it ends in the middle. After a crash, the next start makes a video of what there is, on the desktop. In the end, it
becomes an `.mp4` without being encoded again.

### Sound

| | Microphone | What the computer plays |
|---|---|---|
| Linux with PipeWire | `pw-record` | `pw-record` |
| Linux without it | ALSA | no |
| macOS | CoreAudio | CoreAudio, from macOS 14.6 |

macOS asks once whether the microphone may be used, and then again for the sound of the computer. It asks for the program that started
BYO/OS, so if that was in a terminal, it is the terminal that gets the permission. Without it, there is silence and no error. It can be changed in System Settings, Privacy &
Security, Microphone (or Screen & System Audio Recording).

## Several screens

There is one plane with all [screens](../../system/compositor/SCREENS.md), so an area can also be on two of them. Whoever chooses all of the screen in the bar gets the one with the
pointer, which is also the one that is recorded. ⌃⇧⌘3 copies the one that someone uses. `virtual-screen`s of remote desktops don't get files.

## Who may see the screen

What is on the screen is private. Only programs with the profile `screen` may ask the compositor for it (see
[`FIREWALL.md`](../../system/orchestrator/FIREWALL.md)). Apps can't, and don't have to: they send

```
.show capture:capture mode=area
```

to the `capture-tool` object, with a `mode` of `screen`, `window`, `area`, `record-screen` or `record-area`. That only opens the bar, and
the person decides. The app gets nothing back.

The compositor itself takes care that (`capture.rs`)

- fields for passwords are black, on pictures and on videos;
- there are no pictures while the screen is locked;
- there is a `screen-recording` object as long as anyone records. If that isn't us, there is a sign in the menu bar as well.

How to ask for pictures is in [`BUFFERS.md`](../../system/compositor/BUFFERS.md#screenshots).

## Settings

In the domain `capture` (see [`SETTINGS.md`](../settings/SETTINGS.md)):

| Key | |
|---|---|
| `save-to` | `desktop`, `documents`, `pictures`, `clipboard` or a path |
| `timer` | Seconds to wait, for the bar |
| `pointer` | Whether it is on pictures and videos |
| `thumbnail` | The small picture afterwards |
| `shadow` | Whether windows have theirs |
| `microphone` | `none`, `default` or the ID of an input |
| `computer-sound` | |
| `pictures-per-second` | At most, 30 without this |
| `mode`, `area` | What the bar had the last time |

## For other programs that record sound

The crate is a library, too: `byo_capture::sound` lists inputs and records from them on all systems, as
[`byo-audio-recorder`](../../apps/audio-recorder) does.

For videos, it also has `encoder` (`ffmpeg` as a program), `mkv` and `mixer` for what that reads, and `videos`, which makes the
finished file or saves what a crash has left. [`byo-camera`](../../apps/camera) uses these for pictures of its own.

## Limits

- One can't record a single window, only the part of the screen where it is.
- The picture of a window doesn't have dialogs that hang below its toolbar, as these are views of their own. Glass has
  nothing behind it.
- Pointers of the system aren't on pictures on macOS, only those that a program has made.
- Passwords in [planes that are turned in space](../../system/compositor/LAYERS.md) aren't covered.
- If BYO/OS runs in a window on a Mac, macOS may keep ⇧⌘3 to ⇧⌘5 for itself. The app Screenshot opens the bar then.
