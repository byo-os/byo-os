# RFB

`byo-rfb` is a client for RFB, the protocol of VNC ([RFC 6143](https://www.rfc-editor.org/rfc/rfc6143) and its
[extensions](https://github.com/rfbproto/rfbproto)). `byo-machines` shows the screens of virtual machines with it.

```rust
let stream = UnixStream::connect(path)?;
let options = Options { is_local: true, is_qemu: true, has_clipboard: true };
let client = Client::connect(Transport::unix(stream)?, options, move |event| drop(sender.send(event)));
let mut surface = Surface::default();
```

- A `Transport` is anything to read from and write to, and what ends both: `unix`, `tcp`, or `child` for a program whose stdin
  and stdout are the connection, such as `ssh -W localhost:5900 host`.
- Nothing waits. One thread reads, another one writes, and what happens comes as an `Event`. Closing ends both, as does dropping
  the `Client`.
- `Event::Picture` only comes again once someone has looked with `surface.show(client.picture())`. That returns the props of a
  [`buffer`](../../system/compositor/BUFFERS.md), to be sent with `+buffer`, or nothing if there is no memory that the compositor isn't
  reading. Give the `frame` of `.release` to `surface.released`, and show again if that says so. After the `buffer` was
  removed, call `surface.start_over`.
- While nobody can see it, `client.pause(true)` asks for nothing new.
- Keys are `client.press(key, code)` and `client.release(code)`, with the props of our events. Call `release_all` when the focus goes
  elsewhere. Servers such as QEMU get the number of the key, so the keyboard of the guest decides what it means. Others get the
  symbol of X11.
- The pointer is `client.point(x, y, buttons(props))` in pixels of the picture, or `client.push` after
  `Event::IsRelative(true)`. A `Cursor` can be a `buffer`, too.
- `client.resize` asks for another size, once there was `Event::CanResize`. If that works, there is an `Event::Size`.

## The clipboard

Neither side gets text without asking for it:

1. Someone has copied something here: `client.has_text(true)`. If the other side wants it, there is `Event::WantsText`, which
   `client.give_text` answers.
2. Someone has copied something there: `Event::HasText(true)`. `client.ask_text` asks for it, and `Event::Text` has it. There may be no
   answer.

Servers without the extension for that only know Latin-1. They send their text at once, and have to get ours at once, so
`WantsText` comes right after `has_text`.

## What it knows

| | |
|---|---|
| Versions | 3.3, 3.7 and 3.8, also what Macs call 3.889 |
| Signing in | without anything, and with the old password of VNC |
| Pixels | raw, copies, ZRLE and zlib. Raw comes first if it `is_local` |
| Others | sizes, cursors with and without alpha, names, the bell, keys and relative pointers of QEMU, the clipboard |

What it doesn't know:

- **Encryption.** Neither the password nor the picture is protected. Put it into SSH, or use a socket that nobody else can open.
- Lossy encodings (Tight with JPEG, H.264), which slow networks would need for videos.
- The ways to sign in of macOS, RealVNC and VeNCrypt. macOS can be told to accept a VNC password.
- More than 3 buttons and a wheel.

All that a server says has limits: sizes, counts, and how large something is once it isn't compressed any more.
