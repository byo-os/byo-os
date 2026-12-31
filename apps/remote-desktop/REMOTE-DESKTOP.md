# Remote Desktop

`byo-remote-desktop` shows the screens of other computers, and controls them:

| Type | What one sees | What it needs there |
|---|---|---|
| Separate session | A desktop of one's own, as large as the window. It goes on when nobody is connected | BYO/OS and an SSH server |
| Shared screen | The screen that people there see. Someone there has to allow it each time | The same, and someone has to be logged in to BYO/OS |
| VNC | The screen of a Mac or of anything else with a VNC server | A VNC server, and an SSH server unless that is turned off |

[Linked devices](../../services/devices/CONNECTED.md) that share their screen, or can show one, are in the list by themselves:

| | |
|---|---|
| Connect | The screen that people see there. `byo-devices` asks them if they want that. One's own devices are controlled at once, others only after Request Control |
| Open Separate Session | Over [SSH without a password](../../services/remote/REMOTE.md#linked-devices) |
| Show My Screen There | The other device shows a copy of this screen |
| Use as Second Display | The other device is one more screen of this computer |

## Trying it

On a computer with an SSH server and BYO/OS, also the same one:

1. Open Remote Desktop, choose Add Computer, enter `localhost` and choose Add.
2. Choose Connect. SSH asks for a password if it needs one, and there is a new desktop in the window.

If BYO/OS was only built there and not installed, `byo-remote-host` isn't in its `PATH`. Then the file with the
[computers](#files) can say where it is: `command = "/home/ana/byo-os/target/debug/byo-remote-host"`. Next to it, there have to be
`byo-orchestrator` and all others.

A Mac has to allow this in System Settings › General › Sharing › Screen Sharing, with “VNC viewers may control screen with password”, as
we only know that way to sign in. With Connect through SSH, it needs Remote Login as well.

## How it works

```
byo-remote-desktop ── ssh ana@office byo-remote-host ── socket ── byo-remote-host --share      in the desktop there
                                                              or byo-remote-host --session    in one of its own
```

- We have no port and no passwords of our own. SSH says who may come in, and encrypts everything. Whoever can log in as someone could do
  all that this can anyway.
- `ssh` is that of the system, so its keys and `~/.ssh/config` count. It runs us once more to ask something (`SSH_ASKPASS`, in `ask.rs`), and
  we show that as an `alert`. Passwords aren't saved.
- What goes over it is in [`REMOTE-FRAMES.md`](../../libs/remote-frames/REMOTE-FRAMES.md). The other side is in
  [`REMOTE-HOST.md`](../../services/remote-host/REMOTE-HOST.md).
- For linked devices, the same goes over a stream of `byo-devices` instead of `ssh` (`linked.rs`), with a second one for keys and pointers. `screens.rs` of `byo-remote` has what is
  only for that. The versions of BYO/OS can be different.
- A device that hasn't confirmed this one has someone asked. Until then it says “Waiting for confirmation…”. If nobody confirms, it says what to do, and doesn't try
  again by itself, so nobody is asked again and again.
- “Show My Screen There” is a request to the [`screen-host`](../../services/remote-host/REMOTE-HOST.md#linked-devices) of this computer. On the other one, that makes an `incoming-screen`
  and opens `byo-remote-desktop:incoming`. The screen fills the display there, with the name and Stop in the toolbar for the first seconds, and at the upper edge. Escape leaves the
  full screen. After a loss, the window waits 75 seconds for it.
- VNC is done by [`byo-rfb`](../../libs/rfb/RFB.md), over `ssh -W localhost:5900`, or directly. Then nothing is encrypted.

| File | |
|---|---|
| `main.rs` | the list of computers, and all windows |
| `viewer.rs` | one window with a screen |
| `devices.rs`, `linked.rs` | what is known about linked devices, and streams to them |
| `ours.rs`, `vnc.rs` | the two kinds of connections |
| `ssh.rs`, `ask.rs` | `ssh`, its questions, and why it didn't work |
| `fit.rs` | where the other screen is in the window |
| `pointers.rs`, `thumb.rs` | what the pointer looks like, and the small pictures |
| `draw.rs` | all that one sees |

## Separate sessions are drawn here

Nothing in a separate session is a video, except for what its apps draw by themselves. The objects of the session come over the connection, and a second
`byo-compositor --headless` on this computer draws them at the size and scale of the window, into memory that the window shows as a `buffer`. It only writes
what has changed. [`REMOTE-OBJECTS.md`](../../libs/remote-objects/REMOTE-OBJECTS.md) says how.

This needs a version of BYO/OS here that is at least as new as there. Otherwise, the session comes as pictures, like shared screens, and a note says so. The
same happens without a note if that compositor doesn't start or has ended. All versions understand the pictures.

## Using it

- If the other computer has several screens, the menu Screen chooses one. Several windows on different computers can look at the same one.
- **Match Window Size** gives the other screen the size of the window. That is possible for sessions, and some VNC servers. **Zoom to Fit**
  shows all of it, and **Actual Size** moves it with the pointer if it is larger than the window.
- While the screen has the focus, all keys go there. Only what the desktop here takes for itself doesn't arrive, such as the keys for
  other windows. In the full screen, the toolbar is at the upper edge.
- The pointer is drawn here, in the shape that it has there, so it doesn't lag.
- What was copied here can be pasted there while its screen has the focus. What was copied there can be pasted here once something else has
  it. Data is only sent when someone pastes. Text and images work, text only with VNC. Something that is marked as secret, such as from a password
  manager, isn't passed on.
- If the connection is lost, it connects again by itself, after 1, 2, 4 … 30 seconds. It doesn't if nobody could have wanted that, such as
  if the password was wrong or someone has stopped sharing.
- Disconnect closes the window, and a session goes on. **End Session** ends it, with all of its apps.

## Files

`$XDG_DATA_HOME/byo-os/remote-desktop` (or `~/.local/share/…`) has `computers.toml`, and small pictures of the screens in `screens`:

```toml
[[computer]]
id = "c1"
name = "Office"
address = "ana@office.local"
kind = "session"              # share, vnc
port = 22
view-only = false
```

Settings are in the domain `remote-desktop`: `clipboard`, `screens` (the small pictures), and `share`, which is for the other side.

## What it can't do

- **Sound** stays on the other computer.
- Files can't be copied or dragged from one to the other. [Files](../../services/remote/REMOTE.md) does that.
- Several screens at once in one window. One of them can be chosen.
- Pinching and fingers aren't sent, only the pointer, its buttons, scrolling and keys.
- VNC servers that need an Apple ID, a user name or their own encryption.
