# Pictures of remote apps

An app that draws by itself shares memory in a [`buffer`](../../system/compositor/BUFFERS.md). If it runs on
[another computer](../remote/REMOTE.md), nobody here can open that. `byo-buffer-feeds` makes it look as if they could: the app has its memory there, the
compositor has some here, and what changes in one is sent to the other. The app doesn't have to know. So apps for Wayland and X11 work as well, as
`byo-wayland` has a `buffer` for each of their windows.

[`byo-remote-objects`](../../libs/remote-objects/REMOTE-OBJECTS.md) uses the same for all apps of a session in Remote Desktop at once.

How pictures are sent, with tiles, videos and lost connections, is in [`REMOTE-FRAMES.md`](../../libs/remote-frames/REMOTE-FRAMES.md).

```
             the other computer                                       this one
app ⇄ byo-buffer-feeds far ⇄ byo-remote-helper ⇄ ssh ⇄ byo-remote-run ⇄ orchestrator ⇄ compositor
               ⇅ socket                                       ⇅
       byo-buffer-feeds join   ⇄ ssh, for the pictures ⇄   feeds.rs
```

The package has another name than its folder, as `byo-feeds` is the library for feeds of news.

| Module | |
|---|---|
| `far.rs` | What the app says and hears there. Only a state machine, like the next one |
| `near.rs` | The same here |
| `reading.rs` | The formats of buffers |
| `serve.rs` | The program there, with the app as its child |
| `feeds.rs` | A thread in `byo-remote-run`, which makes the second connection once an app has a `buffer` |

## What becomes of what the app says

| The app | |
|---|---|
| `+buffer b path=… width=… frame=5` | Is read at once, only where it says `damage`. The app gets `.release b frame=5` right away, so it never waits for the connection to have its memory back. The other side only hears `+buffer b feed=3`, and that only once for each size |
| `@buffer b frame=6` | Goes no further. Its pixels do |
| `?buffer-formats` | We answer that there are none for the GPU, so apps use shared memory. A `modifier` is an `error` in `.release` |
| `?frame` | See below |
| `$buf(b)`, also as a cursor, `$view(v)` | Nothing special, as the objects have the same names here |
| `G` images | They go through `byo-remote-run` already, if they have the data itself |

All formats of `BUFFERS.md` work except for `p010` and `abgr16161616f`. Colors with ten bits are sent with eight.

Here, the feed gets a `buffer` with memory of this computer, of which there are two pieces by turns. A window that changes its size does so together with its
new picture: commands wait for that up to 200 ms, or 1 s if there is no connection for pictures yet. After that, they go on without it, and it comes later.

## How fast apps draw

Apps that ask with `?frame` draw when they get an answer. It is also passed on to the compositor here, but an app that waited for that could only draw
once in the time there and back. So there are answers from the program next to it:

- not before the last picture is on its way. On a slow connection, there are fewer pictures instead of old ones
- not faster than the screen here
- only as many before the compositor has answered as fit into the time there and back. If nobody sees the window, that never answers, and the app
  stops drawing
- without a connection, one a second at most, so that nothing hangs

`time` is always from the clock of the computer that the app is on.

## Apps for Wayland and X11

`byo-buffer-feeds far <token> --wayland -- foot` starts `byo-wayland` with a socket of its own, for this app alone. Everything besides pictures is
ordinary commands: `app-window` and `!configure`, popups, keys and pointers, input methods here, cursors, and the clipboard. Some objects only make sense on the
computer that they are from, such as `environment`, `window-bus`, `reserve` and `ime`, and are left out.

`byo-wayland` doesn't end with its app, so that is done here: 5 seconds after its last window has closed, or 3 minutes after it has started without any.

## Who trusts whom

- The app, `byo-buffer-feeds` and the socket belong to the same person there. The folder of the socket can't be opened by anyone else.
- `byo-remote-run` trusts nothing. It leaves out `path` and `shm` first. A `buffer` gets only `feed` from the app, and `color` with its luminances, and
  never says anything about memory that isn't ours.
- There are limits for how many buffers and pixels there are, and for all that a connection can have waiting.
- Memory of the app is read like a file on Linux, and not mapped. If it gets smaller meanwhile, that is an error, not a crash.

## Without it

If `byo-buffer-feeds` isn't on the other computer, apps run as before, and those with a `buffer` have empty windows. The same is true for a single command that
someone opens there, as that runs without the helper. If `ffmpeg` is missing on either
side, there are no videos, but tiles.

## Trying it

Both computers can be the same one. It needs an SSH server, such as `apt install openssh-server`, and a key that may log in without a password.

1. `/usr/sbin/sshd -p 2222`, and the programs in the `PATH` of whoever logs in: `ln -s "$PWD"/target/debug/byo-* ~/.local/bin/`
2. `./run.sh`, then add `you@localhost` with port 2222 in Remote Apps. Terminals and other apps for Wayland are in its list now
3. Open `foot`, type, scroll with `seq 10000`, change its size. Then `mpv` with a video. For one that speaks our
   protocol, write a `.desktop` file for `examples/buffer/plasma.py` with `X-BYO-Protocol=true`
4. A slow way there: `tc qdisc add dev lo root netem delay 50ms rate 8mbit`, and `tc qdisc del dev lo root` afterwards
5. A lost connection: end the `sshd` processes of the session. The windows stay, and go on when it is back

Without a desktop, `byo-buffer-feeds far <32 hex digits> -- examples/buffer/plasma.py` shows what goes on in place of the buffers, and
`byo-buffer-feeds join <the same>` has the pictures.

## Not there

- Pixels in memory of the GPU, `p010`, and more than eight bits for each color
- Sound of the apps
- A `buffer` inside of another object is only removed with it if the app says `-buffer`
- Streams of `byo-peers` for each picture. `libs/remote-frames` can do it (`Lanes::Many`), but all goes over SSH so far
