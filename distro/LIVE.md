# The live system

A disc or USB drive starts the same system that gets installed. What makes it a live one is done while it starts, and only in memory. So what the installer
copies has nothing of it, and there is only one image.

1. GRUB starts the kernel with `root=live:CDLABEL=… rd.live.image`. This works with BIOS and UEFI.
2. The initramfs has the module `dmsquash-live` of dracut. It finds the disc by its name, and puts `LiveOS/squashfs.img` below an
   overlay in memory. Every distribution that has dracut can do this, so it is the same for all.
3. [`byo-os-live.service`](common/live/usr/lib/systemd/system/byo-os-live.service) runs `live-setup` before anyone can log in. It only runs if the kernel was
   started with `rd.live.image`.
4. greetd logs the user `live` in.

## What is different in it

| | |
|---|---|
| The user `live` | has no password, and `sudo` and polkit ask for none |
| `/run/byo-os/live` | is there. `byo-session` sets `BYO_LIVE=1` then, which is `byo_kit::live::is_live()` |
| `/run/byo-os/system.d/50-live.toml` | leaves out `byo-lock`, as nobody could unlock the screen, and starts `byo-installer` |
| The system menu | has “Install …”, and neither Lock Screen, Sleep nor Log Out |
| The apps | have “Install System” |
| Sleep | is off, as a computer may not find its disc again afterwards |

A program should ask `is_live()` only if something makes no sense without a disk or password. Everything else should be the same, as people try it to see what
they get.

The package `byo-os-live` has all files for this. The installer removes it from the new system.
