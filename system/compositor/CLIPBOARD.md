# Clipboard

Whoever has copied something makes an object that says so, and keeps the data until someone
wants it:

```
+clipboard copy7 seat=compositor:seat types="model/gltf-binary,image/png" name="Teapot.glb"
```

- Each seat has its own clipboard.
- `types` are the kinds of data that there are, as MIME types, separated by commas and the
  best one first. They are different ways to say the same: here, a 3D model and a picture of it.
- `name` is what to call it if it becomes a file.
- `secret` is a flag for passwords and the like. Nobody should keep those or show them.
- With the `primary` flag, it is what was selected last, which the middle button pastes, as
  people know it from X11. It is separate from the other one, and each seat has both.
  `byo-text --no-primary` and `byo-wayland --no-primary` turn it off. It isn't kept when its
  owner ends.

`#observe clipboard` tells everyone else about it. When someone else has copied something,
destroy your own `clipboard` of that seat. So there is only one. To clear it, destroy it.

The text daemon does all of this for text fields, and the Wayland daemon for Wayland and X11
apps.

## Pasting

Nothing is copied until someone wants it. They ask the owner for the types that they can use,
the best one first. `image/*` is any picture, and `*/*` anything. The answer says which one
it is:

```
?paste 0 notes:copy7 type="model/gltf-binary,model/obj,image/*"
.paste 0 type=model/gltf-binary path=/proc/88/fd/31
```

The data is in one of these:

| Prop   |                                                                              |
|--------|------------------------------------------------------------------------------|
| `text` | The text itself                                                              |
| `data` | Something else, in base64                                                    |
| `path` | A file to read it from. It is usually one without a name, in memory or on a disk |

What has more than 64 KB should be a `path`, so that it doesn't have to go through the pipes.
It can also be the file that was copied, so a video doesn't need to be read at all until
someone does. Open it at once: the owner only has it open for a few seconds more. After that,
it stays for as long as you need it. Don't write to it.

If you can't open it, as you are on another machine, ask again with the flag `inline`. You get
up to 32 MB then.

If it doesn't work, there is an `error`: `no-such-type`, `too-large` or `failed`. The owner
never gives only a part of the data.

The `byo` library has `memory::Stash` for files without a name. They are in memory up to
64 MB, and on a disk after that. They are gone once everyone has closed them.

## Types

Use the names that are [registered](https://www.iana.org/assignments/media-types/). Many have
others, too, like `audio/x-wav`. Owners should also accept those: `mime::choose` in the `byo`
library knows them, and finds the best one for a list. Offer the original, and something that
more programs understand:

| What            | The original                                        | For others              |
|-----------------|-----------------------------------------------------|-------------------------|
| Text            | `text/html`, `text/rtf`, `text/markdown`            | `text/plain;charset=utf-8` |
| Pictures        | `image/svg+xml`, `image/avif`, `image/x-exr`, …     | `image/png`             |
| Sound           | `audio/flac`, `audio/mpeg`, `audio/midi`, …         | `audio/wav`             |
| Video           | `video/mp4`, `video/webm`, `video/matroska`, …      | `image/png` of a frame  |
| 3D              | `model/gltf-binary`, `model/obj`, `model/stl`, `model/3mf`, `model/vnd.usdz+zip`, `model/step` | `image/png` |
| Tables          | `text/csv`, those of office programs                | `text/html`, plain text |
| Documents, fonts | `application/pdf`, `font/ttf`, …                   |                         |
| Colors          | `application/x-color`                               | `#rrggbb` as text       |
| Files           | `text/uri-list`, and the type of what is in it if it is only one | |

As nothing is made until someone asks for it, it costs nothing to offer many.

- **Pixels**: Making a PNG takes time. With `image/vnd.byo.pixels`, the answer has the props
  of a [`buffer`](BUFFERS.md) instead: `path`, `width`, `height`, `stride`, `offset`, `format`
  and what says which colors it has, also HDR. Offer `image/png` as well, for others.
- **Sound** as samples is `audio/wav`, which is just that with a header.

## Several things

If one copies three pictures, each is an item of its own, with its own types:

```
+clipboard copy8 seat=compositor:seat types="text/uri-list" {
  +clipboard-item copy8-a name="a.png" types="image/png"
  +clipboard-item copy8-b name="b.mp4" types="video/mp4,image/png"
}
?paste 0 notes:copy8-b type="video/*"
```

The `types` of the clipboard itself are for programs that only know about one thing, such as
all apps of Wayland and X11.

## When the owner ends

Then nobody could paste any more. So `byo-clipboard` keeps the data. It only copies it if it
has to:

- A program that is about to end says `@clipboard copy7 leaving`. `byo-clipboard` asks for
  all types then, and makes a `clipboard` of its own once it has them. That is the sign that
  the program can go. It shouldn't wait for more than two seconds.
- Not everyone can say so before they end, so it always asks for plain text at once.
  That is offered if the owner is gone. The Wayland daemon marks a clipboard as `leaving`
  just before it destroys it if the app has ended.
- If the owner destroys its `clipboard` in any other way, it was cleared, and stays so.

What it gets as a `path` it only opens. What is in memory goes to a disk if it is larger than
64 MB. It keeps nothing that is `secret`.
