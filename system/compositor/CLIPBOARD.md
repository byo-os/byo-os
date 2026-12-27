# Clipboard, and drag and drop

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
- `from` is what it is from if that isn't an app here, such as `macOS`, see [Outside](#outside).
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

## Who may paste

An app that isn't ours gets what was copied only if someone wants that. It doesn't matter whether it asks with `?paste`, or
has it pasted into a field of its own with `.paste`:

- What people do in a `text-field`, `web-view` or `file-view` always works, with keys, the middle button, a menu or by dropping
  something. Whoever draws it does the pasting.
- For 5 seconds after someone has clicked in the app, dropped something there, chosen something in its menus or pressed a key with
  ⌘ or Ctrl, it can also do it itself.
- At any other time, someone is asked. `?paste` is answered once they have, or with `error=not-allowed`.

See [`PERMISSIONS.md`](../orchestrator/PERMISSIONS.md) and [`FIREWALL.md`](../orchestrator/FIREWALL.md#pasting).

## Outside

If BYO/OS runs in a window of another system, both have the same clipboard. The compositor sees to that, for its own seat, in
a thread of its own (`clipboard.rs`):

- **From outside**: when its window gets the focus, and twice a second while it has it, the compositor looks whether something
  new was copied there. Then it makes a `clipboard` for it, with the types that there are, as any app would. The data is
  only read when someone pastes, but `byo-clipboard` asks for text at once, as always.
- **To the outside**: when someone here has copied something, the compositor asks for all types below, and puts them there. So
  they stay after BYO/OS has ended. What doesn't come within 10 seconds is left out.

| Type | macOS | X11 |
|---|---|---|
| `text/uri-list` | `public.file-url`, one for each file | the same name |
| `text/html`, `text/rtf`, plain text | `public.html`, `public.rtf`, `public.utf8-plain-text` | the same names |
| `image/png` | `public.png`, or made from `public.tiff` | the same name |
| `image/jpeg`, if there is no PNG | `public.jpeg` | the same name |

Each can have 32 MB. Files don't bring pictures of themselves with them. Those of a [source](../../services/files/FILES.md),
such as `archive:`, stay here.

Neither side gets what is `secret`, or has one of the types that say so, such as `org.nspasteboard.ConcealedType` and
`x-kde-passwordManagerHint` (`mime::is_secret` in the `byo` library). The `primary` selection isn't shared either.

What the compositor has put outside isn't something new there. If the same thing is copied again here, such as by `byo-clipboard`
when an app has ended, it isn't put there again, as someone may have copied something else meanwhile.

`clipboard share-with-host` turns it off. With `--fullscreen` there is nothing outside, except on a Mac. In a window of a Wayland
desktop, it isn't shared yet: programs there only get to know about the clipboard over the connection that their window is on, and can
only set it with the number of a key or click that was sent to them. So the compositor would need a `wl_data_device` and a
`wl_keyboard` of its own on winit's connection, as `events/gesture/wayland.rs` has a `wl_pointer`.

Newer versions of macOS can ask people whether an app may read what they have copied, for all apps that don't use its own “Paste”
menu. They can allow it for good in its settings, under “Privacy & Security”.

## Dragging

What someone drags is like a clipboard, with the same `types`, `name`, `secret` and items, and
the same `?paste`. Only how one finds out about it is different. Make the object while the
pointer is pressed:

```
+drag d1 seat=compositor:seat types="image/png,text/uri-list" actions="copy,move" x=-20 y=-20 {
  +view d1-picture class="w-10 h-10 rounded"
}
```

- What is in it follows the pointer, in front of everything else. `x` and `y` are where it is
  relative to the pointer.
- `actions` are `copy`, `move` and `link`. The first is used unless they hold Ctrl for `copy`,
  Shift for `move`, or both for `link`. Without it, one can only copy.
- Each seat can drag something of its own at the same time. `pointer-id` says with which finger,
  if there are several.

From then on, the pointer's events only go to whoever has captured it, and to nobody if that is
no one. It is best to do that with `!ack pointerdown … capture=true`, because one only knows that
it is a drag once the pointer has moved a bit.

Objects that something can be dropped on have `dragover` in their `events`. It bubbles, and has
what is needed to decide:

```
!dragover 5 inbox x=10 y=20 … drag=photos:d1 types="image/png,text/uri-list" actions="copy,move" action=copy seat=compositor:seat
!ack dragover 5 handled=true action=copy
```

Whoever answers with `handled=true` would take it. `action` is what they would do, and is the
one that was suggested if it isn't there. The flag `chosen` says that someone holds a key for it. `!dragover` comes again and again, even if the pointer
doesn't move, so the answer can change at any time. One can also use it to scroll.

| Event         | To                   | When                                                      |
|---------------|----------------------|-----------------------------------------------------------|
| `dragleave`   | who would take it    | It isn't there any more                                   |
| `drop`        | who would take it    | It was released there. It has the props of `dragover`     |
| `dragtarget`  | the `drag`           | `action` has changed. Without it, nobody would take it    |
| `dragend`     | the `drag`           | It was released, or cancelled if there is no `action`     |

These don't need to be in `events`. After `!drop`, ask for what you want, and say so when you
have it:

```
!drop 0 inbox drag=photos:d1 types="image/png,text/uri-list" action=copy x=10 y=20 …
?paste 0 photos:d1 type="image/*"
.paste 0 type=image/png path=/proc/88/fd/31
.dropped photos:d1 action=copy
```

After `.dropped`, the owner destroys the `drag`, and also the original if the `action` is `move`.
Without an `action`, it didn't work. If the drag was cancelled, the owner destroys it at
`!dragend`. Destroying it while it is being dragged cancels it, as does the escape key.

## Holding

Someone can put down what they drag for a while, and drag it on later. Neither its source nor whoever gets it in the end is
told. `byo-shelf` does this, see [`SHELF.md`](../../services/shelf/SHELF.md). For the source, that means:

- The `drag` goes on until `!dragend`, which can be much later than the release of the pointer. Meanwhile, someone uses the app as
  always, and can drag something else. So there can be several `drag` objects, and only the ID in an event says which it is
  about. In Rust, `byo_kit::drags` keeps what belongs to them.
- `name` is what it is called while it is held, such as that of the file.
- If the source destroys the `drag`, or ends, it isn't held any more.
- `hold` says what can be done with it. If it isn't there, it can be held.

| `hold` | Meaning                                                                                               |
|--------|-------------------------------------------------------------------------------------------------------|
| `copy` | It has to end when the pointer is released, as in Wayland and X11 apps. One can only take a copy of it |
| `none` | It only makes sense where it is from, such as a tab, or something in a toolbar                         |

Whoever holds things answers `!dragover` with the action `hold`. The source hears the same as if nobody would take it. When it is
released, there is a `!drop`, but no `!dragend`. Within 5 seconds, the holder makes a `hold` for it:

```
!dragover 5 shelf … drag=photos:d1 name="Beach.jpg" action=copy
!ack dragover 5 handled=true action=hold
!drop 0 shelf … drag=photos:d1 action=hold
+hold h1 drag=photos:d1 class="w-24 h-16" events="pointerdown, pointermove"
.carry h1
!dragend 0 h1 action=move
```

A `hold` is like a view, but the picture of the `drag` is in it, as large as there is space. It can't have other children. While
the pointer is pressed, `.carry` has the `drag` follow it again (`pointer-id` says which one). `!dragend` says what became of it:

| `!dragend` of a `hold` | Meaning                                                                        |
|------------------------|--------------------------------------------------------------------------------|
| with an `action`       | Someone has taken it. Destroy the `hold`                                       |
| with the flag `gone`   | Its source doesn't have it any more. Destroy the `hold`                        |
| with neither           | It is back in the `hold`, as nobody took it, or someone pressed the escape key |

Destroying the `hold` lets go of it: its source gets `!dragend` without an `action`.

A `drag-watcher` is told when something is dragged anywhere, with `!dragwatch`:

```
+drag-watcher w edge=right
!dragwatch 0 w what=start drag=photos:d1 client-x=400 client-y=300
```

`what` is `start`, `shake` if someone shakes it, `edge` if it is at the edge of the screen, and `end`. The end comes before the
`!drop`. Each comes at most once for a `drag`. Apps can have neither of the two types.

The Wayland daemon passes on drags between its apps and all others. Text fields take text. See
[`examples/drag`](../../examples/drag/colors.py) for a program that does both.
