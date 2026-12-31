# The other side of Remote Desktop

`byo-remote-host` runs on the computer whose screen [Remote Desktop](../../apps/remote-desktop/REMOTE-DESKTOP.md) shows. It is one program with
four tasks:

| | |
|---|---|
| `byo-remote-host` | What `ssh` runs. It connects stdin and stdout with one of the two below, over a Unix socket, and starts the second one if there is none (`door.rs`) |
| `byo-remote-host --share` | A daemon in the desktop that people see |
| `byo-remote-host --session` | The same in a session that nobody sees otherwise |
| `byo-remote-host --compositor` | Stands for the compositor in such a session (`switch.rs`) |

The sockets are in `~/.local/share/byo-os/remote`, which only its owner may open. It doesn't depend on any variables, as those are others for
someone who comes over SSH.

## Sharing a screen

- Nothing is sent before someone has said yes to an `alert`, which only people can answer (`only-people`). They can also only let the other one
  look. Without an answer within a minute, it is a no. This is for those who come over SSH. For linked devices, `byo-devices` asks.
- Up to 8 can look at once. Each has pictures, a pointer, pressed keys and a clipboard of its own, so none has to wait for another one.
- Each can choose which screen it sees, if there are several (`FromHost::Screens` and `FromViewer::Choose` in `screens.rs` of `byo-remote`).
- As long as someone looks, there is a notification, an icon in the menu bar that can stop each of them, and the sign for everything that sees the screen. With administrator access (an `elevation` of `byo-devices`), it says so instead, with another notification.
- `byo-settings write remote-desktop share never` declines all requests.
- The other computer has the same pointer and the same focus as people there, so both see what happens.

## Linked devices

`links.rs` offers two services to [linked devices](../devices/CONNECTED.md):

| Service | Feature | |
|---|---|---|
| `screen` | `screen` | Look at a screen of this computer. The same protocol as over SSH |
| `screen` | `control` | Only keys and pointers, of the class `input`, so they don't wait for pictures. `token` in the arguments says which of the first kind it belongs to, and it has to be from the same device |
| `display` | `play` | Another device shows its screen here |

So someone can take back control, and the other one still sees the screen. While something is pressed, `Ping` has to come on that stream every 150 ms. After 500 ms without anything, all
is released, so no key stays pressed if the connection is lost.

**The other direction** starts here. The daemon makes `screen-host host`, with the devices that it is shown on in `mirrored` and `extended`:

- `?show 0 remote-host:host to=<device> mode=mirror screen=<id>` shows a screen there, the main one without `screen`. `mode=extend` makes a `virtual-screen` with the size
  and scale of the other device first.
- `?hide 0 remote-host:host to=<device>` ends that, as do Stop here and there.

If the connection is lost, it tries again for a minute. The additional screen stays that long, so windows don't jump. If the other device never was there, someone hears at once why
(`shows.rs`). Signs with Stop are in `signs.rs`.

If another device wants to show its screen here, the daemon makes an `incoming-screen` with `name`, `device`, `mode` and the `path` of a socket that takes one connection, and has
Remote Desktop opened, which does the rest.

A session (see below) has none of this, nor `byo-devices` or `byo-remote-shell`, which only run once.

## Sessions

`session.rs` takes the `system.toml` of the desktop (`BYO_CONFIG`, `/etc/byo-os`, the installed one, or that of the sources), has
`byo-remote-host --compositor` in the place of the compositor, and adds `byo-remote-host --session`, which makes a `virtual-screen`. All other daemons are the same. It writes the result to
`session.toml`, and starts an orchestrator that doesn't end with the connection. What that says is in `session.log`, next to the sockets.

There is one session per person. If another computer connects, it takes over, and the first one is told so.

Who draws a session changes. If the viewer is new enough, its own computer does, and gets the objects over the connection. If it isn't, `switch.rs` starts a `byo-compositor --headless`
here, and pictures of it are sent. While nobody is connected, neither runs. The orchestrator doesn't notice any of that. See
[`REMOTE-OBJECTS.md`](../../libs/remote-objects/REMOTE-OBJECTS.md).

The session has a D-Bus of its own if there is `dbus-run-session`. Otherwise, only the first of two sessions of a person has notifications and
so on from programs that use D-Bus.

## Pictures

Shared screens, and sessions for older viewers, are sent as pictures. `stream.rs` has a thread that reads each `!frame` of the compositor, and sends what is new as soon as the other side has shown what it got before.
See [`REMOTE-FRAMES.md`](../../libs/remote-frames/REMOTE-FRAMES.md).

All that depends on what the compositor offers ([`SCREENS.md`](../../system/compositor/SCREENS.md)) is in `screen.rs`: `virtual-screen`, `screen-copy`, `!cursor`, and
`.point`, `.press`, `.release` and `.scroll` of its `pointer`. Keys are those of a `keyboard` of our own.
