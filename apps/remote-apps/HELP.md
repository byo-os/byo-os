<!-- org.byo.RemoteApps | org.byo.RemoteApps | SSH, server, other computer, remote, files -->
# Remote Apps

Use the apps and files of other computers over SSH.

## Add a computer

Press ⌘N, and enter the address, such as `ana@office.example.com`. Computers in your SSH configuration are in the list already.

## Use your own devices

Devices that you’ve linked in Devices are in the list by themselves, without an address or password. Choose *Connect*. The first time, you may have to confirm this device there, or enter the passphrase for remote access. The other device also needs an SSH server: install *OpenSSH Server* in Settings > Components there.

To use a device of someone else who has allowed it, press ⌘N, and choose *Add* next to it.

To use commands such as `ssh laptop` in any terminal, choose *Computer > Use Linked Devices in Terminals*. This adds one line to `~/.ssh/config`. Choose it again to remove that line.

## Open files and apps

- Press ⇧⌘F to show the files of the computer in Files.
- To open apps, install the helper on the other computer: choose *Install Helper…*. The app then has a window here, but runs there.
- Press ⇧⌘R to run a single command.

## Install the helper

The helper is copied to `~/.local/bin` on the other computer. If there is none for its system yet, it is built first, which needs [Rust](https://rustup.rs) on one of the two computers. You are asked before anything is downloaded, or built on the other computer. To stop it, choose *Stop*.

If it can’t be installed, *More Info* shows what went wrong. After an update of BYO/OS, the helper may have to be updated, too: choose *Update…*.

## If the connection is lost

Short losses change nothing. If a computer doesn’t respond for longer, Remote Apps says so, and connects again by itself. A linked device that sleeps is connected again when it wakes up. With the helper, apps keep running in the meantime.
