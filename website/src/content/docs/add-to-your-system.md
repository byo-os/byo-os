---
title: Add It to Your System
description: Use BYO/OS as a session next to the desktop that you have.
---
BYO/OS is a set of ordinary programs, so you can install it next to GNOME, KDE Plasma or anything else, and choose it on the login screen.

## Ubuntu and Debian

Make the packages with `distro/build.sh --packages`, then:

```sh
cd distro/out/packages-ubuntu
sudo apt install ./byo-os_*.deb ./byo-os-data_*.deb
```

Add `./byo-os-desktop_*.deb` for everything that a whole desktop needs, including our login screen.

## Arch Linux

```sh
distro/build.sh arch --packages
sudo pacman -U distro/out/packages-arch/byo-os-*.pkg.tar.zst
```

## NixOS

```nix
{
  inputs.byo-os.url = "github:byo-os/byo-os";

  # in the modules of your system
  imports = [ byo-os.nixosModules.default ];
  services.byo-os.enable = true;
}
```

## Without packages

```sh
sudo system/boot/install.sh
byo-session
```

The second command starts it from a text console. [Starting BYO/OS](/developers/distribution/boot/) has more about login screens and what runs.
