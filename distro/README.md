# A distribution with BYO/OS

A system that starts from a USB drive, can be tried without changing anything, and has an installer. It has BYO/OS as its only desktop, and all programs of
others that our apps can use.

```sh
distro/build.sh                 # Ubuntu 26.04 LTS, for the processor of this computer
distro/build.sh arch            # Arch Linux
distro/build.sh nix             # NixOS
distro/build.sh --packages      # only packages for a system that is there already
distro/try.sh                   # start the newest disc in QEMU
```

It only needs Docker or Podman, and about 60 GB of space, so it is the same on Linux and macOS. On a Mac with Apple silicon, the disc is for ARM computers,
and virtual machines on that Mac. `--arch amd64` makes one for PCs there, too, but as all of it is emulated, better leave it running overnight, or use a PC.

What comes out is in `distro/out`. Copy the disc to a USB drive with Disk Utility (Restore From Image…), or `dd`.

## How it is made

| Step | Where |
|---|---|
| A container with the compiler, of the same distribution and version, so that programs fit its libraries | `<flavor>/Dockerfile` |
| Compile, and install into a folder with [`system/boot/install.sh`](../system/boot/install.sh) | `lib/steps.sh` |
| Get what has no package, with `byo-components --download` | `COMPONENTS` in `brand.conf` |
| Names, logo, boot screen and boot menu | `lib/brand.sh`, `common/plymouth`, `common/grub` |
| Packages | `<flavor>` |
| A new system with these packages, and a disc of it | `<flavor>/make.sh`, `image` in `lib/steps.sh` |

What was compiled and downloaded stays in volumes of the container program, so the second time is much faster. `--clean` removes them.

## Packages of Ubuntu

| Package | |
|---|---|
| `byo-os` | our programs. Without the others, it is a session among others |
| `byo-os-data` | fonts, icons and themes |
| `byo-os-components` | what has no package, in `/usr/lib/byo`: the engine of the browser, voices, dictionaries |
| `byo-os-desktop` | depends on all that is needed for a whole desktop, recommends all that [components](../services/COMPONENTS.md) can use, and turns on the login screen |
| `byo-os-branding` | the name of the system, and what it looks like while it starts. The files of Ubuntu are kept with `dpkg-divert`, and come back if it is removed |
| `byo-os-live` | only for discs, see [`LIVE.md`](LIVE.md) |

Which packages of components there are comes from `services/components/list`, with `byo-components --packages apt`, so there is no second list. Not in the image
are OpenSnitch, which asks about every connection, and the large models for speech. Settings > Components gets these with apt, or downloads them.

To add only the desktop to Ubuntu: `apt install ./byo-os_*.deb ./byo-os-data_*.deb ./byo-os-desktop_*.deb`.

## Arch Linux

The packages have the same names, except for `byo-os-data`, which is in `byo-os`. Two things are different from what Arch does by itself: the initramfs is made by
dracut instead of mkinitcpio, which a hook of pacman does for each kernel, and another hook puts our name into `/etc/os-release` again when `filesystem` is updated.
It is always as new as the day it was made on, and only for `x86_64`.

## Before an update

On btrfs, Ubuntu and Arch keep the system as it was before each update, and have it in the menu of the boot loader. See [`SNAPSHOTS.md`](SNAPSHOTS.md).

## NixOS

[`flake.nix`](../flake.nix) has all of it, so nothing but Nix is needed:

```sh
nix build .#byo-os        # the programs
nix build .#iso           # the disc, which distro/build.sh nix makes in a container
```

On a computer with NixOS:

```nix
inputs.byo-os.url = "github:byo-os/byo-os";
# in the modules of the system
byo-os.nixosModules.default
{ services.byo-os.enable = true; }
```

`withoutComponents` leaves out programs of others, `settings` makes files for `/etc/byo-os/system.d`, and `user` logs someone in at the start. The installer writes
an ordinary configuration into `/etc/nixos` and runs `nixos-install`, which needs the internet. It uses GRUB, and not systemd-boot, as that replaces the
fallback boot loader of another system on the same disk. What has no package, such as the engine of the browser, is
downloaded in Settings > Components. The names and the logo are also from `brand.conf`, except for the version, which is that of NixOS.

## Your own

Everything that has a name is in [`brand.conf`](brand.conf): the name, version, logo, color and where updates come from. `BYO_NAME="My OS" distro/build.sh` does the
same for one build. The computers of Ubuntu keep `EFI/ubuntu` as the folder of their boot loader, as the one that is signed for Secure Boot only looks there, and
`ID_LIKE` says what the system is based on, for scripts that ask, and `BYO_BASE` for people: the installer shows “Version 0.1, based on Ubuntu 26.04 LTS”.

`/etc/byo-os/system.d/*.toml` changes what runs, without a copy of `system.toml`, see [`system/boot`](../system/boot/README.md).

## Another distribution

It needs a folder with

1. a `Dockerfile` with a compiler, our libraries, and `rsync`, `squashfs-tools`, `xorriso`, `mtools`, GRUB, ImageMagick and librsvg,
2. a `make.sh` that sources `lib/steps.sh`, makes packages and a folder with a system, and calls `squash` and `image`,
3. a `flavor.toml` and a `finish` for the [installer](../apps/installer/INSTALLER.md),
4. a place in the `case` of `build.sh`.

Where things go is up to `install.sh`: `PREFIX`, `SYSCONFDIR`, `UNITDIR` and `QT_PLUGINS`. Our programs find each other and their data from where they are
themselves, so any prefix works.

## What has been tried

Only in virtual machines so far, never on a real computer. “Works” means: installed from the disc, started from the disk, and logged in.
“Earlier disc” means that it worked before btrfs became the default, and hasn’t been tried since.

| | Ubuntu | Arch | NixOS |
|---|---|---|---|
| UEFI, free space, btrfs | works | not yet | works |
| UEFI, free space, encrypted btrfs | works | works | works |
| UEFI, whole disk, encrypted btrfs | works | not yet | works |
| UEFI, whole disk, encrypted ext4 | earlier disc | earlier disc | earlier disc |
| BIOS, free space, btrfs | works | not yet | not yet |
| BIOS, free space, ext4 | works | not yet | not yet |
| BIOS, whole disk, encrypted ext4 | earlier disc | not yet | not yet |
| BIOS, whole disk, btrfs | not yet | works | works |
| Going back to before an update | works | works | works |
| Secure Boot | not yet | can’t | can’t |

## Secure Boot

On Ubuntu, the disc and the installed system have the signed shim and GRUB, and the signed kernel, so it can stay on. On Arch Linux and NixOS, it has to be off.

## The boot screen

It is a theme for Plymouth, which is there early enough to ask for the password of an encrypted disk, and leaves its last picture on the screen until the
login screen or the desktop has one of its own. Without a graphics card that draws, such as in many virtual machines, these are shown by our compositor itself
(`--kms`, see [`KMS.md`](../system/compositor/KMS.md)), and otherwise through cage. `BYO_KMS=1` or `0` in the environment of `byo-session` decides that instead.
