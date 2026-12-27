# Pictures of a screen, sent in parts

What [`byo-remote-desktop`](../../apps/remote-desktop/REMOTE-DESKTOP.md) and `byo-remote-host` say to each other. It goes over stdin and
stdout of `ssh`, which takes care of who may connect, and of encryption. Neither side trusts the other: everything that is read has
limits, and nothing panics (`tests.rs` sends damaged data).

## Messages

After `\nBYO-REMOTE-DESKTOP 1\n`, which the host writes first, each message is a byte for its kind, its length as 32 bits, and that many
bytes. Numbers are little-endian. All of them are in `messages.rs`. What would take long, such as an image that is pasted, comes in
parts of 32 KB, and only if there is nothing else to send (`link.rs`).

## Frames

A picture is divided into tiles of 64×64 pixels. The host keeps what is on its screen (`screen`), and what the viewer has (`sent`), so it
only sends what is different. For each frame:

1. **What has moved** up or down (`moves.rs`). Rows of pixels get hashes, and those that are at another place now say how far. If enough
   agree, the viewer copies them.
2. **Tiles** that are still different, from the top. Each is sent in the first of these ways that fits:

   | | |
   |---|---|
   | from the cache | It is one of the last 1024 that were sent exactly. Both sides keep the same ones |
   | a part | Less than half of it has changed, such as where someone types |
   | lossy | It has many colors that change from pixel to pixel. Like JPEG, with whole numbers only (`lossy.rs`), so that the host knows exactly what the viewer gets |
   | exact | One color, a list of up to 256 colors, or how each pixel is different from what one would expect after those next to it (`exact.rs`) |

3. All of that is compressed with Deflate.

Tiles that were lossy are sent exactly once they haven't changed for 350 ms, so what is still is always right. Text is never lossy.

```
number:u32 length:u32 deflate(
  count  { x y width height down }      moves
  { skipped kind … }                    tiles, with how many were skipped since the last one
)
```

## How much

The viewer answers each frame with its number once it is shown. At most two frames are on their way (`rate.rs`). What is drawn
meanwhile isn't queued, but is a part of the next frame. So a slow connection has fewer frames, and not old ones. From how long
answers take follows how many bytes a frame can have, so that it takes about 50 ms. If photos and videos need more, they get coarser. What
doesn't fit comes with the next frames.

## The clipboard

`clipboard.rs` is used by both sides. They only tell each other which types there are: text, HTML and PNG. The data is sent once someone
pastes it. What is `secret` stays where it is.
