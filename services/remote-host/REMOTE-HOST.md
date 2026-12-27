# The other side of Remote Desktop

`byo-remote-host` runs on the computer whose screen [Remote Desktop](../../apps/remote-desktop/REMOTE-DESKTOP.md) shows. It is one program with
three tasks:

| | |
|---|---|
| `byo-remote-host` | What `ssh` runs. It connects stdin and stdout with one of the two below, over a Unix socket, and starts the second one if there is none (`door.rs`) |
| `byo-remote-host --share` | A daemon in the desktop that people see |
| `byo-remote-host --session` | The same in a session that nobody sees otherwise |

The sockets are in `~/.local/share/byo-os/remote`, which only its owner may open. It doesn't depend on any variables, as those are others for
someone who comes over SSH.

## Sharing a screen

- Nothing is sent before someone has said yes to an `alert`, which only people can answer (`only-people`). They can also only let the other one
  look. Without an answer within a minute, it is a no. Only one computer can be connected.
- As long as someone looks, there is a notification, an icon in the menu bar with Stop Sharing, and the sign for everything that sees the screen.
- `byo-settings write remote-desktop share never` declines all requests.
- The other computer has the same pointer and the same focus as people there, so both see what happens.

## Sessions

`session.rs` takes the `system.toml` of the desktop (`BYO_CONFIG`, `/etc/byo-os`, the installed one, or that of the sources), has the compositor
run with `--headless`, and adds `byo-remote-host --session`, which makes a `virtual-screen`. All other daemons are the same. It writes the result to
`session.toml`, and starts an orchestrator that doesn't end with the connection. What that says is in `session.log`, next to the sockets.

There is one session per person. If another computer connects, it takes over, and the first one is told so.

The session has a D-Bus of its own if there is `dbus-run-session`. Otherwise, only the first of two sessions of a person has notifications and
so on from programs that use D-Bus.

## Pictures

`stream.rs` has a thread that reads each `!frame` of the compositor, and sends what is new as soon as the other side has shown what it got before.
See [`REMOTE-FRAMES.md`](../../libs/remote-frames/REMOTE-FRAMES.md).

All that depends on what the compositor offers ([`SCREENS.md`](../../system/compositor/SCREENS.md)) is in `screen.rs`: `virtual-screen`, `screen-copy`, `!cursor`, and
`.point`, `.press`, `.release` and `.scroll` of its `pointer`. Keys are those of a `keyboard` of our own.
