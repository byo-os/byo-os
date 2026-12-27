# Disk Utility

`byo-disk-utility` shows disks, their partitions and volumes, and checks, erases, partitions and copies them. It is started
with the paths of disk images, or without anything.

It does nothing by itself that needs more rights than the person has. On Linux, UDisks does the work, and asks for a password
with [our agent](../../services/permissions/POLKIT.md). On macOS, `diskutil`, `hdiutil` and `authopen` do.

## What it can do

| | Linux | macOS |
|---|---|---|
| Mount, unmount, unlock, eject, rename | UDisks | `diskutil` |
| First Aid | unmounts the volume first. Not for that of the system | also while it is mounted |
| Erase a disk or volume | with the file systems that UDisks has programs for | APFS, Mac OS Extended, exFAT, FAT32 |
| Add, delete and resize partitions | if they aren't mounted, or can be unmounted | not on the disk of the system |
| Create an image, restore from one | raw images, such as `.img` and `.iso` | the same |
| Open an image | as a read-only disk | the same, and `.dmg` |

It can't change LVM, RAID, or partitions in an extended partition. It can't encrypt, or overwrite what was
deleted. Only raw images can be restored: compressed ones have to be extracted first.

## So that nothing is lost by mistake

- `guard::may` says what may be done with a disk. Buttons are disabled if it says no, and the thread that does the work asks it
  again, with what the system says then. The disk that the system runs from can't be erased, restored, copied or ejected, nor can the
  volumes that the system needs. If nobody knows what the system runs from, that is so for all internal disks.
- Whatever deletes something is an alert with the model, size, device and serial number of the disk, and with all volumes that would be
  gone. Only people can answer it.
- `guard::find` looks for the disk again right before something is done, and once more after unmounting. The device,
  serial number, size, partition map, and the place, size and UUIDs of all volumes have to be the same as when the question was asked.
  Otherwise nothing happens.
- What is mounted is unmounted first, but never by force. If an app has files open there, it ends there.
- Changes to partitions are a `Plan`. It is only a list until someone clicks Apply. Then all of it is checked with the disk as it is
  now, and each change again right before it is done. If one fails, those after it aren't done.

## Files

| File | What is in it |
|---|---|
| `model.rs` | Disks, volumes and file systems, the same for all systems |
| `guard.rs`, `plan.rs` | What may be done, and what will be |
| `work.rs` | Threads that do it, and `System`, which each system has its own of |
| `linux.rs`, `around.rs` | UDisks over D-Bus, and what `/proc` and `/sys` say about what is in use |
| `mac.rs`, `plist.rs` | `diskutil`, and the lists that it writes |
| `image.rs` | Copying whole disks |
| `words.rs` | Questions, sizes and errors |
| `main.rs`, `draw.rs` | The window |

The modules of both systems are compiled and tested on both, with invented answers. No test touches a disk.

What takes long is a [`task`](../../services/DESKTOP.md), which goes on if the window is closed. Only copying can be canceled.
