# Virtual machines

`byo-machines` is a window for virtual machines, which run in [QEMU](https://www.qemu.org). QEMU is a program of its own that this app
starts and talks to. Without it, the app offers to install it, see [`COMPONENTS.md`](../../services/COMPONENTS.md).

## Folders

Each machine is a folder in `~/.local/share/byo-os/machines`, or wherever the setting `folder` says:

| | |
|---|---|
| `machine.toml` | what it has. Changes in an editor are seen at once, and comments stay |
| `disk.qcow2` | its disk, with all snapshots |
| `firmware.fd` | what its UEFI firmware remembers. It is made when it starts for the first time |

A copy of the folder is a copy of the machine.

```toml
name = "Debian"
system = "linux"              # or windows, other
architecture = "x86_64"       # or aarch64
cpus = 4
memory = 4096                 # in megabytes
firmware = "uefi"             # or bios
disk = "disk.qcow2"           # always in the same folder
cd = "/home/ana/debian.iso"
start-from-cd = false
network = true
ports = ["2222:22", "5353:53/udp"]
shared-folder = "/home/ana/Shared"
shared-folder-writable = false
sound = true
clipboard = true
full-resolution = false
```

Everything can be left out. `system` decides which devices there are, as Windows has no drivers for the fast ones of Linux.

## How fast it is

With KVM on Linux and the Hypervisor framework on macOS, but only for machines with the same architecture as the computer. Everything
else is emulated, which is slow, and the app says so, with what helps. ARM machines always need the UEFI firmware, which comes with
QEMU or as a package.

## How it works

- QEMU is controlled with QMP over a socket (`qmp.rs`). `system_powerdown` is what the power button of a computer does. Systems
  can ignore it, so there is also Force Stop.
- Its sockets are in `$XDG_RUNTIME_DIR/byo-machines`, or in the folder for temporary files, in a folder for each machine that is named after a hash of
  its path. If this app crashes, QEMU goes on, and the next one finds it there.
- When the window closes, the setting `when-closed` decides whether machines go on. If not, the app waits for them to shut down.
- Disks are made, copied and enlarged by `qemu-img`.
- Snapshots are in the disk, and have only what is on it. While the machine runs, that is what is written so far, as after a power
  failure. They can only be restored while it is off.

## The screen

It comes over VNC through a Unix socket, with [`libs/rfb`](../../libs/rfb/RFB.md), without any compression, and goes into a `buffer`. The app
itself only knows the trait `Display`. QEMU 9.2 and later can also share the memory of the screen over D-Bus (`-display dbus,p2p=yes`), which
would save two copies. That could be another `Display`, but isn't there yet.

- The machine gets the size of the window, if its system has drivers for that (`virtio-vga` or `virtio-gpu`). Otherwise the picture is made to fit.
- The pointer is a tablet, so it can go in and out. Systems without a driver for tablets get how far it moves, and the pointer stays in the
  screen.
- All keys go to the machine while its screen has the focus. Control and Option (or Alt), pressed and released without anything else, take
  them back.
- Pictures in the list are new every 10 seconds. Machines that nobody sees draw nothing otherwise.

## Sharing

- **Text**: with `spice-vdagent` in the machine, and only while someone works in it. Neither side gets text before someone pastes it, and
  what password managers copy is never offered.
- **A folder**: only for Linux, with 9P: `sudo mount -t 9p -o trans=virtio,version=9p2000.L shared /mnt`.
- **Ports**: only this computer itself can use them.

## Security

- Nothing listens on the network, except for forwarded ports, on 127.0.0.1. The sockets are in a folder that only the user can open.
- Someone else may have made a machine, so nothing in `machine.toml` can become another option for QEMU: files are given to it in JSON or with their
  commas doubled, and have to be whole paths. Disks that need other files aren't started, as they could show any file to the machine.
- On Linux, QEMU gets its own sandbox (`-sandbox`), so it can't start programs or get more rights.
- Machines can use the network of this computer, including what only listens on 127.0.0.1, which they reach as 10.0.2.2. Turn off the network for
  those that shouldn't.
- What someone shares, a machine can read. It can only write there if that is allowed.

## What it doesn't do

TPM, which Windows 11 wants, USB devices of this computer, 3D graphics, snapshots with memory, virtiofs, and machines that others on the
network can reach.
