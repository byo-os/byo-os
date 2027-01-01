# Going back to the system before an update

On btrfs, Ubuntu and Arch keep the system as it was before each update. NixOS has its generations for that.

`/usr/lib/byo-os/snapshots before-update` runs before apt or pacman change anything (`80-snapshots`, `05-byo-os-snapshots.hook`). It makes a snapshot of the
volume `@` as `@snapshots/<date>`, unless there is one from the last 30 minutes, as an update can be several steps. The newest five stay, or fewer
if there is little space. If it fails, the update goes on.

| | |
|---|---|
| In it | the system, its programs and its settings in `/etc`, and what is in `/var` |
| Not in it | `/home`, so files of people are always the current ones |

They are in the menu of the boot loader, in “Before Updates”. Esc opens that menu while the computer starts. What one starts there is the snapshot itself, and
what changes in it stays. With `sudo /usr/lib/byo-os/snapshots restore`, the computer starts this one from now on. The system that was replaced
is then a snapshot, too, in case that was a mistake. `restore <name>` does the same from the current system, and `list` says which there are.

With encryption, `/boot` is a partition of its own, where snapshots don't reach. So the kernel and initramfs that belong to a snapshot are copied to
`/boot/snapshots`, only once for all that have the same ones.

`snapshots` writes the entries for the menu to `grub/snapshots.cfg`. They are copies of the one that the computer was started with, for another volume, and `42_snapshots` has
the menu read that file, so nothing else has to be made again.

`distro/snapshots-test.sh` tries all of this with a real file system in a file.
