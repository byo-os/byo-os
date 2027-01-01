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
2. File systems: ext4, in LUKS2 if it is encrypted. `/boot` is a partition of its own then.
3. The image that the live system runs from is unpacked. All that was changed while trying is only in memory, and doesn't come along.
4. `fstab`, `crypttab`, a swap file, names, the keyboard, the time zone and the account.
5. The program `finish` of the distribution, in the new system: locales, the initramfs and the boot loader.

Everything is unmounted afterwards, also after an error.

Free space only counts in a disk with GPT, and if it has at least 24 GiB in one piece. Partitions aren't made smaller here, but “Open Disk Utility” opens the app that can. The disks are looked for again when the window is active again. Nothing on a disk that is in use can
be chosen, such as that of the live system.

## Distributions

What is different between them is in `share/byo-os/installer/flavor.toml`, next to our programs:

| Key | |
|---|---|
| `image` | the squashfs to unpack |
| `finish` | a program in the new system that makes it start |
| `groups` | those of the account, if they exist. One of them should be for `sudo` |
| `install` | instead of `image` and `finish`: a program that installs everything into `$TARGET`, as NixOS does. It gets `account:password` as its input |
| `needs-network` | something has to be downloaded for that |

`finish` and `install` have these variables:

| Variable | |
|---|---|
| `TARGET` | the folder of the new system, as seen from outside |
| `DISK` | such as `/dev/sda` |
| `UEFI`, `WHOLE_DISK`, `LOGS_IN` | `1` or `0` |
| `ENCRYPTED` | the partition with LUKS, or nothing. It is open as `byo-root` |
| `LANGUAGE`, `TIME_ZONE` | such as `pt_PT` and `Europe/Lisbon` |
| `KEYBOARD_LAYOUT`, `KEYBOARD_VARIANT` | names of XKB |
| `COMPUTER`, `ACCOUNT`, `FULL_NAME` | |

What it mounts is only there for itself (`unshare --mount`). Otherwise, services that start in the meantime would see it, too, and hold on to an encrypted
disk that should be closed at the end.

## The keyboard

Whoever shows our compositor only reads the layout when it starts. So another layout is used by starting the session again, before anyone types a
password. The installer remembers the language in the meantime, and goes on from there.

The language that someone chooses is also that of the session from then on, and so of the installer itself.

## Tests

`cargo test -p byo-installer` runs the engine with an invented computer, and looks at what it would do. `distro/try.sh` starts a disc in a
virtual machine, with an empty disk to install on.
