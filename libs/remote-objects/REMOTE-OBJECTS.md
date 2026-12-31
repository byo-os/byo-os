# Sessions of other computers, drawn here

In `byo-remote-desktop`, a separate session on another computer with BYO/OS isn't a video of a screen. What comes over the connection are
the objects themselves: views, texts, layers and so on, as the compositor there would get them. A second `byo-compositor --headless` on this
computer draws them, at the size and scale of the window, and the window shows the result as a `buffer`. So text is as sharp as everything
else here, and scrolling, animations and typing don't wait for a video.

Only what programs draw by themselves, in a `buffer`, is still sent as pictures, with [`byo-buffer-feeds`](../../services/feeds/FEEDS.md).
Wallpapers are such buffers, too.

```
  the other computer                                          this one
  orchestrator ── byo-remote-host --compositor ─┐
                      keeper, far               │
               ── byo-remote-host --session ────┴── SSH ── byo-remote-desktop ── byo-compositor --headless
                                                               near                      │
                                                     window with a `buffer`  ◄── memory ─┘
```

The screens that other people see (“Share”) and VNC are still pictures, see [`REMOTE-DESKTOP.md`](../../apps/remote-desktop/REMOTE-DESKTOP.md).

## Versions

`VERSION` in `src/lib.rs` is what the compositor of this version understands. **Increase it whenever the compositor learns something that
others count on**, such as a new type, prop, class or event that daemons use.

The viewer says its version in `Start`, and the host answers with its own in `Host`. If that of the viewer is at least as high, objects are
sent. Otherwise, the session is sent as pictures, as the compositor there draws it, and the window says why. That also happens if
there is no `byo-compositor` here, or it has ended. So the messages for pictures have to stay as they are, see `messages.rs` of
`byo-remote-frames`.

## Keeper

For the orchestrator of the session, its compositor is always the same process: `byo-remote-host --compositor`. What draws can be another one
at any time: that of whoever is connected, one in the session itself for pictures, or none. If nobody is connected, nothing is drawn, which
costs nothing.

- `!ping` is answered by the keeper, however far away the compositor is.
- A new compositor gets everything anew, with `#unobserve` and what it wants to observe itself. What was on its way to the one before is
  left out: the answer to a question about an object that never exists says when that is over.
- What only the one before knew is told to the new one: where things are scrolled to, what has the focus, and what was written to terminals
  (1 MB for each of the last 64). What terminals answer to old output is left out.
- Objects of the one before, such as its `screen`, stay until the new one has a `screen`, so that windows don't move.
- While there is none, `?write` works, `?frame` waits, and everything else is `unhandled`.

## Far and near

- Everything that is said is one stream, compressed with deflate, in order.
- Files that the compositor reads (`path` of a `font`, the images of a `skin`) become a hash. Near asks for those that it doesn't have, and
  keeps them in `~/.cache/byo-os/remote-files` for the next time (512 MB). Until one is there, the prop is missing.
- Images of Kitty graphics in files are refused with `EBADF`, so the orchestrator sends them.
- Pictures that the compositor has in memory for someone, such as those of `?screenshot`, are sent back as files.
- Keys and pointers go directly to the compositor here. Its `!frame` and `!cursor` for the screen stay here, too. The next frame is drawn
  once the window has read the last one.

## Security

Nothing from the other computer is ever a path here. Near takes all `path` and `shm` props out, whatever the type, and graphics that aren't
sent as data. The files that it adds have names that it has made from their content. The compositor is a process of its own, and only sees
the session.

The other way around, the host only sends files that the session itself has given to its compositor.
