# The installer

Puts the system that someone tries from a disc or USB drive on a disk of the computer. It is only useful there, see
[`distro/LIVE.md`](../../distro/LIVE.md).

| Program | |
|---|---|
| `byo-installer` | the window. It has no special rights, and only asks |
| `byo-install-system` | does it, as root. The window starts it with `pkexec`, and gives it a plan in JSON as its input |

The plan is checked again by the second one, as it runs as root. The disk is a part of it, with its model, serial number and partitions as they were when
someone agreed. If anything is different by then, nothing is written. It also refuses to do anything if `/run/byo-os/live` isn't there, so an installed
system can't be erased with it. Passwords are never arguments, and never in the log, `/var/log/byo-install.log`.

## What happens

1. Partitions. A whole disk gets a GPT with a place for both kinds of boot loaders, so that it starts in any computer, and 1 GB for EFI. In free space,
   there are only those that are missing, and an EFI partition of another system is used, too, without formatting it.
2. File systems: btrfs, or ext4 if someone chooses that, in LUKS2 if it is encrypted. `/boot` is a partition of its own then, with ext4. btrfs has the subvolumes `@` for `/`, `@home`
   and `@swap`, with `compress=zstd:1`. So either of the first two can go back to a snapshot without the other, and tools such as Timeshift know these names.
3. The image that the live system runs from is unpacked. All that was changed while trying is only in memory, and doesn't come along.
4. `fstab`, `crypttab`, a swap file, names, the keyboard, the time zone and the account.
5. The program `finish` of the distribution, in the new system: locales, the initramfs and the boot loader.

Everything is unmounted afterwards, also after an error.

Free space only counts in a disk with GPT, and if it has at least 24 GiB in one piece. Partitions aren't made smaller here, but “Open Disk Utility” opens the app that can. The disks are looked for again when the window is active again. What someone has opened, in `/run/media` or `/media`, is unmounted before the installation (`is_open`). Nothing on a disk that the system uses can
be chosen, such as that of the live system.

## Distributions

What is different between them is in `share/byo-os/installer/flavor.toml`, next to our programs:

| Key | |
|---|---|
| `image` | the squashfs to unpack |
| `finish` | a program in the new system that makes it start |
| `groups` | those of the account, if they exist. One of them should be for `sudo` |
| `install` | instead of `image` and `finish`: a program that installs everything into `$TARGET`, as NixOS does. It gets `account:password` as its input |
| `downloads-from` | an address that has to answer before the disk is changed, as the system is downloaded from there |

`finish` and `install` have these variables:

| Variable | |
|---|---|
| `TARGET` | the folder of the new system, as seen from outside |
| `DISK` | such as `/dev/sda` |
| `UEFI`, `WHOLE_DISK`, `LOGS_IN` | `1` or `0` |
| `ENCRYPTED` | the partition with LUKS, or nothing. It is open as `byo-root` |
| `LANGUAGE`, `TIME_ZONE` | such as `pt_PT` and `Europe/Lisbon` |
| `FILES`, `SWAP` | `btrfs` or `ext4`, and the swap file, or nothing if there is none |
| `KEYBOARD_LAYOUT`, `KEYBOARD_VARIANT` | names of XKB |
| `COMPUTER`, `ACCOUNT`, `FULL_NAME` | |

What it mounts is only there for itself (`unshare --mount`). Otherwise, services that start in the meantime would see it, too, and hold on to an encrypted
disk that should be closed at the end.

## The window

The steps are at the side, or only as “Step 2 of 6” if there is no space for that. `window/look.rs` has these, and the pages about the system that are shown while it is copied. They only
promise what is there without setting up anything. The logo is that of `LOGO` in `os-release`, so a distribution of someone else has its own.

## The account for connected devices

“Your Devices” is there if `byo-devices` runs, and can be skipped. `byo-devices-pages` draws it as in Settings, with the account, recovery, other devices and the family. The account is
made in the live system, and comes along: right before the installation, the window asks `byo-devices` for `?hand-over`, which ends it there
(see [`DAEMON.md`](../../services/devices/DAEMON.md)). `byo-install-system` then copies `taken` of the plan into the new home folder, which can only be the folder with the keys and
`devices.toml`. If the installation fails, the live system goes on with the account.

## The keyboard

Whoever shows our compositor only reads the layout when it starts. So another layout is used by starting the session again, before anyone types a
password. The installer remembers the language in the meantime, and goes on from there.

The language that someone chooses is also that of the session from then on, and so of the installer itself.

## Tests

`cargo test -p byo-installer` runs the engine with an invented computer, and looks at what it would do. `distro/try.sh` starts a disc in a
virtual machine, with an empty disk to install on.
