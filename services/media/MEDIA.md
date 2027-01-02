# Videos and music

`byo-media` plays files for everyone, as `media-view`. So a video looks and works the same in the player, in
quick previews and in any other app, and no app needs a decoder. libmpv does the work.

```
+media-view film path="/home/ana/film.mkv" controls autoplay class="w-full h-full"
```

| Prop | Meaning |
|---|---|
| `path` | A file, or an address such as `https://…`. If it changes, that one is opened instead |
| `controls` | There is a bar with a button to play, a time line and the volume. A click anywhere plays and pauses. Without this, the app has all clicks for itself |
| `autoplay` | Each file plays once it is open. Otherwise, one sees its first picture |
| `lazy` | It is only opened when someone wants to play it. Until then, one sees [what is in the object](#before-it-plays) |
| `playing` | `true` or `false`, for apps that start and stop it with props |
| `position` | Where to begin, in seconds, or where to go now |
| `volume`, `muted` | From 0 to 1, which it is without this |
| `speed`, `loop` | 1 is as it was recorded |
| `resume` | It goes on where it was when it was closed the last time |
| `show-title` | The title is at the top, next to the [buttons of the window](../windows/WINDOWS.md#our-buttons-on-your-content). Clicks at that height are for the window, which can be moved there |
| `window` | With that: the window that it is in. If that has a title bar, the title is there |
| `buttons` | What else there is in the bar: `"previous next list share full"`. The app gets `!press` for these |
| `events` | Which of those below it wants |
| `class`, `width`, `height`, `order` | as on views. Corners that are `rounded` are so for the video, too |

People can change most of these with the controls, so a prop counts only when the app gives it another value.
Flags can also be `true` or `false`.

## What it says

`!press` comes for all `buttons`. The others only come if they are in `events`, as in `events="state,position"`:

| Event | Meaning |
|---|---|
| `!state` | Something is different now. It has everything that there is to know, see below |
| `!position` | `position` in seconds, about twice a second while it plays |
| `!tracks` | Which sound and subtitles there are, one per line: `audio 1 chosen English` or `sub 2 - Director (German)` |
| `!chapters` | Where the chapters of the file begin, in seconds, and what they are called, one per line: `61.50 The letter`. A name can be missing |
| `!press` | `button`: one of `buttons`. A double-click is `full`, for full screen |

```
!state 4 film state=playing position=12.50 path="/home/ana/film.mkv" title="My film" duration=5400.00
  volume=1.00 speed=1 width=1920 height=1080
```

- `state` is `idle` (it is `lazy`), `loading`, `playing`, `paused`, `ended` or `error`, with an `error` that is for people.
- `artist` and `album` are there if the file says so. Without a title, it is the name of the file.
- `width` and `height` are those of the video. With the flag `cover`, it is only a picture that belongs to music.
- `muted` and `loop` are flags.

It also comes when someone goes to another place in the file, which `!position` doesn't tell apart from time that goes by.

## What it can be told

| Message | |
|---|---|
| `.play`, `.pause`, `.toggle` | If it is over, it starts again |
| `.stop` | Pause, and go to the start |
| `.seek position=60`, `.seek by=-10` | In seconds |
| `.step`, `.step by=-1` | One picture forward or back |
| `.set` | `volume`, `muted`, `speed` and `loop` as above. `audio` and `subtitles` are the number of a track, `next` or `no` |

Keys belong to the app, as only it knows what else they are for. The view never takes the focus.

A view ends what it plays when it is destroyed. Several can play at once.

## Before it plays

What an app puts into the object is shown until there is something to see. If nobody claims `media-view`, it is all
there is:

```
+media-view film path="/home/ana/film.mkv" controls lazy {
  +view still class="w-full h-full" background-image="$img(1)"
}
```

`byo-preview` does that in a `file-preview` of a video or of music, so these can be played wherever files are
shown (see [`FILES.md`](../files/FILES.md#previews)).

## What it needs

libmpv is loaded when the first file is played. Without it, the view says what to install: `mpv` on macOS
(`brew install mpv`), `libmpv2` on Debian and Ubuntu. It is tried again for each file, so nothing has to be
restarted after that. Loading it can take a second or more, which is why that isn't done in the loop that
answers events, but in a thread for each view. What the view wants from it meanwhile waits there.

Each view has an instance of libmpv, which draws into shared memory for a [`buffer`](../../system/compositor/BUFFERS.md).
Decoding is done by the GPU, if it can. Videos that are shown much smaller than they are also get smaller pictures.

While a screen shows [HDR](../../system/compositor/COLOR.md), videos with PQ or HLG are drawn with ten bits for each color as they are, and the
`buffer` says what that is. Otherwise, libmpv converts them to sRGB. Subtitles are as bright as white then, but those that bring their
own colors (ASS) can be brighter. In the first moment of a video, a picture can have the wrong brightness.

Where files were closed is in `$XDG_STATE_HOME/byo-os/media`, or `~/.local/state/byo-os/media`.

On phones, the platform plays everything instead, as it does wherever a backend has [`player`](../../platforms/WIDGETS.md#players): see
[`hosted.rs`](src/hosted.rs), which takes the same words as libmpv. There are only the formats that the system knows, and no tracks, chapters, subtitles or frames to step through.

## Limits

- It has no `media-player` object. An app that wants the keys of a keyboard makes one, as
  [`apps/player`](../../apps/player) does.
- Pictures go through the main memory, so 4K with 60 pictures per second needs a fast computer.
- Only addresses that are read from are allowed, not those of cameras or filters.
