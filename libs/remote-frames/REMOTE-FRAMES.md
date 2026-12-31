# Pictures for other computers

Pictures that change, such as a screen or the `buffer` of an app, sent so that in the end both sides have exactly the same pixels.
Until then, older pictures are left out, photos can be coarse, and a part can be a video. [`byo-buffer-feeds`](../../services/feeds/FEEDS.md)
uses this for apps of other computers, and [`byo-remote-desktop`](../../apps/remote-desktop/REMOTE-DESKTOP.md) with `byo-remote-host` for whole screens that are shared.
Separate sessions only need it for what their apps draw, see [`REMOTE-OBJECTS.md`](../remote-objects/REMOTE-OBJECTS.md).

The messages for remote desktops must stay as they are, as this is also what different versions of BYO/OS fall back to. New ones go to the end.

Neither side trusts the other: everything that is read has limits, and nothing panics.

| Module | |
|---|---|
| `encoder`, `decoder` | One picture as frames of tiles |
| `rate` | How much to send |
| `feed`, `wire` | Many pictures at once, with videos, new connections, and what both sides say |
| `lanes`, `link` | Writes that to one stream, or to many |
| `codec`, `ffmpeg` | Videos, with programs |
| `memory`, `yuv` | Pictures in shared memory, and colors of videos |
| `messages`, `clipboard` | Only for remote desktops |

## Tiles

A picture is divided into tiles of 64×64 pixels. The encoder keeps what is there (`screen`), and what the other side has (`sent`), so it
only sends what is different. For each frame:

1. **What has moved** (`moves.rs`), up and down or to the sides, in up to four ways at once. Rows or columns of pixels get hashes, and those that are
   at another place now say how far. The other side reads all of these places before it writes any, so two can also swap.
2. **Tiles** that are still different. Each is sent in the first of these ways that fits:

   | | |
   |---|---|
   | from the cache | It is one of the last 1024 that were sent exactly. Both sides keep the same ones. It means those from before this frame |
   | a part | Less than half of it has changed, such as where someone types |
   | lossy | It has many colors that change from pixel to pixel. Like JPEG, with whole numbers only (`lossy.rs`), so that the encoder knows exactly what the other side gets |
   | exact | One color, a list of up to 256 colors, or how each pixel is different from what one would expect after those next to it (`exact.rs`) |

3. All of that is compressed with Deflate.

Photos come after everything else, and each tile has its turn if there is never enough space for all. Tiles that were lossy are sent
exactly once they haven't changed for 350 ms, so what is still is always right. Text is never lossy.

A frame can also be empty, if there is nothing to draw, but the other side doesn't know yet that it has everything.

```
number:u32 length:u32 deflate(
  count  { x y width height right down }    moves
  { skipped kind … }                        tiles, with how many were skipped since the last one
)
```

**Transparency** is on with `set_alpha`, which both sides need before the first frame: all is transparent then until something is drawn, instead
of black. In memory, the highest byte of a pixel is how *transparent* it is, so opaque pictures have 0 there. A
kind with 128 added has that after its colors, always exactly: one number for all, or one for each pixel.

## How much

The other side answers each frame with its number. What counts is how many bytes are on their way (`rate.rs`): as many as the connection takes in the
time there and back, and up to 50 ms more. What is drawn meanwhile isn't queued, but is a part of the next frame. So a slow
connection has fewer frames, and not old ones.

- The speed is how much arrives in which time. It only counts if there was enough to send, or if it is faster than one thought.
- It begins with 1 Mbit/s, or what it was before, and grows by about half each time there and back.
- If answers are late, something waits on the way, and there is less at once.
- The shortest time there and back is measured anew every 10 s, with little on the way for a moment.
- If photos need more than there is, they get coarser.

## Videos

Tiles have no memory of what was there before, so a video would need a whole photo for each picture. Instead, it *covers* some tiles for
as long as it plays. There is one rectangle for each feed, and two at the same time.

- **Where** (`region.rs`): the largest group of tiles that are like photos and change all the time, without sides that aren't. At least 256×192 pixels, and
  70 % full. It only begins if tiles would need more than 40 % of the speed, or if the app says that it is a video (`Far::set_video`).
- **What isn't like a photo** in there, such as subtitles and buttons, stays with the tiles. Each picture has a mask that says for which tiles it is.
- Tiles below a video are *unknown* to the encoder. Nothing is moved from there, and they are sent as a whole afterwards. So it doesn't
  matter what exactly a decoder makes of them.
- **Order**: frames and pictures have numbers from the same row. Each tile remembers the newest that it shows, and ignores older ones. A picture
  also says which frame has to be there before it. So they can come over different streams.
- **The end**: nothing has changed for 500 ms, or most of it isn't like a photo any more. The last picture stays until exact tiles come.

`ffmpeg` is a program of its own, for each run. It can't change how many bits it uses, so there is a new run if that is off by more than 25 %, at most every
2 s. Pictures are left out *before* the encoder, never after it. With less than 1.2 Mbit/s, a video has half the size and 15 pictures a second.
If an encoder or decoder doesn't work, or takes too long, there are tiles instead, and after the second time no more videos.

Encoders are tried once, in this order: `h264_videotoolbox`, `h264_nvenc`, `h264_vaapi`, `libx264`, `libopenh264`. What worked is remembered in
`~/.cache/byo-os/video-encoder` for 30 days, or until there is another `ffmpeg`. Without `ffmpeg`, all is tiles.

The decoder gets data of others. It is always told that it is H.264 and which size the pictures have, only has pipes, no environment, and can't write files.
It isn't in a sandbox beyond that. `-threads 1` is there twice: also for what writes the raw pictures, as that would keep some of them otherwise.

## Feeds

`Far` is the side that has the pictures, `Near` the one that shows them. They don't read, write or wait, so tests can have any connection (`simulation.rs`).

```rust
// Far
let ffmpeg = Ffmpeg::new(wake);
ffmpeg.look_for_encoder();
let mut far = Far::new(Box::new(ffmpeg));
let feed = far.add(width, height, has_alpha);     // another size is another feed
far.update(feed, pixels, stride, &areas, now);
far.connected();                                  // then write wire::GREETING
far.hear(ToFar::receive(&mut input)?, now)?;      // whatever comes
lanes.send(far.next(now));                        // until it is empty, then again after far.wait(now), a wake, or something new

// Near
let ffmpeg = Ffmpeg::new(wake);
let can_decode = ffmpeg.can_decode();
let mut near = Near::new(Box::new(ffmpeg), can_decode);
send(near.connected());                           // for each new connection
near.hear(ToNear::receive(&mut input)?, now)?;
for news in near.poll(now) { … near.picture(feed) … }
near.say()                                        // to send
```

After a **lost connection**, keep both. `Near::connected` says which frame of each feed was the last one, and only tiles that were sent after it come again. If
either side is another process, it has to be new, and so everything is sent.

### Lanes

Each message belongs to a lane: `Control`, one for each feed, and one for each run of a video. What `Far` says can be in one stream
(`Lanes::One`), or in one for each lane (`Lanes::Many`). Then a lost packet only holds up one of them, and what is left of a video can be thrown away by ending
its stream. All that `Near` says is in one lane.

With `byo-peers`, `Lanes::Many` opens each stream with a pass of its own: `Pass::open()?.into_socket()`. At the other side, each stream that comes in gets a
thread that reads `ToNear` messages. It doesn't matter which lane it is, as messages say what they are about. What `Info` says can go to
`far.rate().hint(info.rtt, info.rate / 8000.0)`.

## Remote desktops

After `\nBYO-REMOTE-DESKTOP 2\n`, which the host writes first, each message is a byte for its kind, its length as 32 bits, and that many
bytes. Numbers are little-endian. All of them are in `messages.rs`. What would take long, such as an image that is pasted, comes in
parts of 32 KB, and only if there is nothing else to send (`link.rs`). Frames are those of a single `Encoder`, without videos so far.

`clipboard.rs` is used by both sides. They only tell each other which types there are: text, HTML and PNG. The data is sent once someone
pastes it. What is `secret` stays where it is.
