# Camera

`byo-camera` takes photos and videos, on phones and desktops. It is one process with one window.

## Where pictures come from

All of this is in [`libs/cameras`](../../libs/cameras), which the [`code-scanner`](../../services/pickers/PICKERS.md#codes) uses, too.

Each way to get at cameras is a `Backend` in `src/source`, which lists them and opens one. An open one is a `Feed`, which gives one frame after the
other in a thread of its own. All frames are YUV 4:2:0 (`frame.rs`), whatever the camera sends.

| Backend | Where | How |
|---|---|---|
| `v4l2` | Linux | the kernel, from `/dev/video*`, with JPEG, YUYV, NV12 or YUV 4:2:0. It uses the largest size that is wanted and has 24 pictures per second |
| `pipewire` | Linux | cameras that only PipeWire has, such as those of libcamera, with the programs `pw-dump` and `gst-launch-1.0` |
| `avfoundation` | macOS | `ffmpeg`, which the app offers to install |
| `pattern` | everywhere | a picture that moves, with `BYO_CAMERA_PATTERN=1`. It is the only one then: `BYO_CAMERA_PATTERN=1 ./run.sh --phone`. With the path of a PNG or JPEG instead of `1`, the camera sees that picture |

Another one needs its file there, and a line in `source::all`.

Cameras say how they are built in: which side they are on (`Facing`) and how far their pictures have to be turned. If a phone is held sideways, the
`orientation` of its [`screen`](../../system/compositor/SCREENS.md#orientation) is added. That doesn't change while a video is recorded.

## What is done with them

- **Shown**: in shared memory, as a [`buffer`](../../system/compositor/BUFFERS.md) with `yuv420`. Zooming in is only `background-image-source`.
  Mirroring is done while it is copied.
- **Photos**: a JPEG of the frame that one sees, with the time and camera in its Exif. They aren't larger than the live picture.
- **Videos**: the frames and the microphone go to `ffmpeg`, with what the recorder of the [screen](../../services/capture/CAPTURE.md) has for that.
  Until a video is done, it is in `~/.local/share/byo-os/camera`. After a crash, what is there is finished at the next start.
- **Effects**: a table for the brightness and one for each color (`effects.rs`).

- **Codes**: four times per second, in photo mode, what one sees of a frame is searched for QR codes with [`libs/codes`](../../libs/codes) (`code.rs`).

Everything is saved in `~/Pictures/Camera`, where Photos finds it, too.

The light is an LED with `torch` or `flash` in its name, in `/sys/class/leds`, if the user may write to it. It is only used for cameras on the back.

## Codes

A small label below a QR code says what is in it. Nothing happens before someone presses that:

| In the code | Label | When it is pressed |
|---|---|---|
| A link (`http`, `https`) | Its host, as a browser would see it | It is opened with `?open` |
| A pass for guests (`byo-guest1:`) | Open Guest Pass | The same, which opens Devices |
| A code that adds a device (`byo1:`, `byo-setup1:`), also inside of a link | Add this device in Settings | Settings are opened, without the code. [Links never add devices](../../services/devices/CONNECTED.md#pairing) |
| Anything else | The first line | A menu to copy the text |

## Privacy

As long as the camera is on, there is an object that others can observe:

```
+camera-use on camera="HD Webcam" app-id=org.byo.Camera
```

The panel shows a green dot for it. Anything else that turns on a camera has to make one, too. It isn't enforced: programs without a sandbox can open
`/dev/video*` by themselves.

The camera is off if nobody can see the picture, such as in a minimized window. With each picture, the app asks for a
[`?frame`](../../system/compositor/BUFFERS.md#when-to-draw), which is only answered while the view can be seen. After 2 seconds without an answer, the
camera is turned off, and on again with the answer. It stays on while a video is recorded or a timer runs.
