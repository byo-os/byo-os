---
title: Try It
description: Start BYO/OS from a USB drive, in a virtual machine, or in a window.
---
There are three ways to look at BYO/OS before you install anything.

## From a USB drive

Each [edition](/download/) is a disc image that starts a complete system. What you do there is only kept in memory, so the computer is as it was after a restart.

1. Get an image for your processor. Until the first images are published, [build one](/developers/distribution/).
2. Write it to a USB drive of 8 GB or more. This erases the drive. In BYO/OS or on a Mac, use Disk Utility. On Linux, find the drive with `lsblk`, then:

```sh
sudo dd if=byo-os-0.1-ubuntu-amd64.iso of=/dev/sdX bs=4M status=progress oflag=sync
```

3. Restart the computer, and choose the drive in its boot menu. That is often F12, F2 or Esc.

On Arch and NixOS editions, turn off Secure Boot first. The Ubuntu edition starts with it on.

## In a virtual machine

From a checkout of the source, this starts the newest image that you have built in QEMU:

```sh
distro/try.sh
```

## In a window

BYO/OS also runs in a window on Linux and macOS. You need [Rust](https://rustup.rs), and on Linux a few [libraries](/developers/building/).

```sh
git clone https://github.com/byo-os/byo-os
cd byo-os
./update.sh && ./build.sh
./run.sh
```

To see it as on a phone, use `./run.sh --phone`. For `./run.sh --eink` and other screens, see [Displays](/docs/displays/).
