# Without another desktop below

`byo-compositor --kms` has the whole screen of a Linux console by itself. There is no winit, wgpu, cage, Wayland or X11, and no GPU is needed: our own
[renderer](SOFTWARE.md) draws into memory that the kernel shows. That is for old and weak computers, small systems, and virtual machines.

```sh
byo-orchestrator                       # with args = ["--kms"] for the compositor in system.toml
BYO_KMS=1 byo-session                  # the whole desktop, see system/boot
```

| Flag | |
|---|---|
| `--kms` | all screens of all graphics cards, or `/dev/fb0` if there is no card with KMS |
| `--kms=/dev/dri/card1`, `--kms=/dev/fb0` | only this one |
| `--mode 1024x768@60` | for screens that the settings say nothing about. Without `@60`, the best one of that size |
| `--depth 16` | how many bits each pixel has, in the same way |

Those of [`SOFTWARE.md`](SOFTWARE.md) work, too, such as `--software=simple` for very slow computers. With `--fullscreen`, the variable `BYO_KMS=1`, or with a
path, is the same as `--kms`.

## What it needs

Only the kernel. These are loaded if they are there, and not linked:

| Library | Without it |
|---|---|
| `libseat`, with seatd or logind | The devices are opened directly, which only root may do, or someone in the groups `video` and `input` on their own console |
| `libinput` and `libudev`, with udev running | Keyboards, mice, tablets, touchscreens and the most important things about touchpads work, but less well |
| `libxkbcommon`, with its data | Keyboards don't work |

The layout of the keyboard is what `XKB_DEFAULT_LAYOUT` and so on say, or `/etc/default/keyboard`, `/etc/vconsole.conf` or the one of X11.

## Screens

Each screen is a window that fills a monitor to all others in the compositor, so everything in [`SCREENS.md`](SCREENS.md) is the same: several screens, one on its
side, settings by the name of the plug, and copies for others. They come and go as they are plugged in. If the last one is gone, the desktop goes on, and is there again with
the next one.

Their `screen` also says what they show, and what else they could:

```
+screen compositor:vga-1 … mode=1024x768@60 modes="1024x768@60 800x600@60.32 640x480@59.94" depth=16 depths="32 16"
```

The first of the modes is the best one. An entry in the list `screens` of the domain `display` can have `mode` and `depth`, which `byo-settings` passes on in
`screen-settings`. Both change while it runs, and so they can in Settings > Display:

```sh
byo-settings write display screens "vga-1 mode=800x600 depth=16"
```

If a screen can't show that, it stays as it is, and the log says why. A monitor can be wrong about it, too, so Settings asks whether one sees anything, and goes back
after 15 seconds without an answer.

### How a picture gets there

`software/output.rs` has the interface between both: an `Output` has a [`Format`](src/software/output.rs), lends its memory, and hears what is new in it. It says how
many frames old the memory is, so only what has changed since then is copied.

- Most graphics cards read the memory all the time. They have two buffers, and the kernel goes from one to the other between two pictures (`PAGE_FLIP`). That is the
  clock, too: the next update begins when the last picture is there.
- Some drivers copy the picture when they are told to, such as those of virtual machines, USB and old servers. They would copy all of it for a page flip. So they have one
  buffer, and hear which parts are new (`DIRTYFB`). `COPIES` in `kms/card.rs` has their names. `BYO_KMS_COPIES=1` or `0` tries the other way.
- If nothing changes, nothing is drawn, copied or sent, and the program sleeps.

This is the old interface of KMS, without atomic commits, as all drivers have it. The pointer is a picture of its own (a cursor plane) that moves without waiting for
anything, if the card has one and the pointer isn't too large for it. Otherwise it is drawn into the picture. `BYO_KMS_POINTER=drawn` always does that, as pictures from
outside, such as those of QEMU, don't have the other one.

### Few colors

| | KMS | `/dev/fb0` |
|---|---|---|
| 32, 24, 16 and 15 bits | yes | yes |
| 256 colors with a palette | `C8`, with the colors in the gamma table | `FBIOPUTCMAP` |
| 256 grays | `R8` | yes |
| 1, 2 and 4 bits | no, as we don't ask for these formats, which hardly any driver has | yes, also with each bit in a plane of its own, as on a VGA card (`vga16fb`, only on PCs and as root) |

`depths` has those that the screen can really do. Most drivers of today only have 32 and 16.

Everything is drawn as with the same [`--colors`](SOFTWARE.md#few-colors), such as `565` or `256`, so nobody has to say that. If the depth changes, letters, shadows and so on
change with it. `software/store.rs` says which colors and which [`Layout`](../../libs/raster/RASTER.md) of bits each format has. If screens have different ones, each gets its own
colors from the same picture, but without what depends on all of it: the part of the 256 colors that changes, letters of whole pixels, and photos.

`colors` of the domain `display` says how many everything is drawn with, if that should be less than the screen has. On a screen with a palette, that is
set to these colors. What draws can be [changed while it runs](SOFTWARE.md#while-it-runs), but there is no GPU here.

`C8`, `R8`, `XRGB1555` and grays or 1, 2 and 4 packed bits are only tested without a device, as no card in QEMU has them that works with our kernel. The others, also
palettes and planes through `/dev/fb0`, are tested with one.

## The console

- Ctrl+Alt+F1 to F12 show another console. The screen and the devices are free then, nothing is drawn, and no key that is typed there gets to us. Everything
  is drawn again afterwards.
- While we have it, the console gets no keys, so nobody types into a shell behind the desktop.
- At the end, the console is as it was, also after a crash or `SIGKILL`. Without libseat, a small process of our own, `byo-console`, waits for that. It also puts back what
  `/dev/fb0` showed.
- `BYO_SEAT=direct` doesn't ask libseat. `BYO_INPUT=evdev` doesn't use libinput.

## A small program

Everything that isn't needed for this can be left out:

```sh
./build.sh --only-kms
cargo build -p byo-compositor --bin byo-compositor --profile small --no-default-features --features kms     # only that, in target/small
```

That leaves out winit, Wayland, X11, wgpu and the renderer of Bevy. Measured in a virtual machine with one app:

| | |
|---|---|
| The program | 26 MB |
| Its own memory at 1280 × 800 | 21 MB |
| at 640 × 480 | 15 MB |
| With the parts of the program and fonts that are in use | 46 and 40 MB |
| All of Linux, the orchestrator, the app and this, without files | 70 to 80 MB |
| Work while nothing changes | none |

[`MEMORY.md`](MEMORY.md) has what the rest is for.

## With a GPU

`--kms --gpu` doesn't work yet. This is what we have found out about it:

- wgpu can show pictures on a screen without a desktop: `SurfaceTargetUnsafe::Drm`, which uses `VK_KHR_display` and `VK_EXT_acquire_drm_display`. Bevy only makes
  surfaces for windows, but `hdr/surface.rs` makes its own ones already, and could do that here. OpenGL can't do it in wgpu, so GPUs without Vulkan are left out,
  which are those of most old computers.
- The Vulkan driver owns the screen then. It decides about buffers and page flips, so our clock, switching consoles and changing modes would have to go through it.
  After another console was shown, the surface has to be made again.
- The other way is to have the GPU draw into a picture of ours, and give that to KMS as a dma-buf (`PRIME_FD_TO_HANDLE` and `ADDFB2`). Then all that is here stays as it
  is, with another kind of buffer behind `Output`. `buffer/` has the import of dma-buf with the same extensions, so this would be the export. It is the better one, we think.
- Changing between both while it runs is mostly a matter of Bevy: its renderer is set up once, when the program starts.

Until then, cage is the way to use a GPU, see [`system/boot`](../boot/README.md).

## Tests

What needs no device has unit tests next to it. Everything else is tried in virtual machines:

```sh
system/compositor/kms-test/run.py              # all of them, which takes some minutes
system/compositor/kms-test/run.py cirrus seatd # only these
```

Each starts QEMU with a kernel of the distribution, our programs and busybox, and nothing else. It looks at pictures of the screen, types, moves the mouse, switches
consoles, plugs in screens, and kills the compositor. Pictures and logs are in `target/kms-test`. It needs no KVM, but `qemu-system-x86`, `busybox-static`, `cpio`, `zstd` and `linux-image-generic` of
Debian or Ubuntu.

## Open

- All screens are drawn at the same time, so the slowest one is the clock for all.
- Mice and touchpads have no settings yet. Touchpads scroll like fingers, and a tap is a click.
- There is one layout for all keyboards, and it can't be changed while it runs. All keyboards and mice belong to the same [seat](INPUT.md#seats).
- Touchscreens and tablets are always about the main screen.
- The last picture can't stay for the next compositor, such as after a boot screen. Each of them sets the mode, and the console is put back in between.
- All of this was tried in virtual machines, and not with a real graphics card, touchpad or laptop yet.
