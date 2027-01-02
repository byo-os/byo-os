<!-- org.byo.Installer | sf:externaldrive.badge.plus | install, setup, live, disk, encrypt, dual boot, partition, try -->
# Install the System

Try the system from a disc or USB drive, and install it on this computer.

## Try it first

Nothing on the computer changes while you try the system. All that you do is lost when you restart. To install it later, choose *Install…* in the system menu.

## Install it

1. Back up the files on the computer that you need.
2. Connect the computer to power, and to the internet if the system is based on NixOS, which downloads most of itself.
3. Choose your language, keyboard layout and time zone. If you choose another layout, the desktop starts again with it, so that you type your password with the right keys.
4. Choose a disk. **Erasing deletes everything on it, and can’t be undone.**
5. Enter your name and a password.
6. Set up an account for your devices, or sign in to one that you have. You can also add other devices and your family. All of that can be skipped, and is in *Settings* later.
7. Check the summary, and choose *Install…*. Until then, nothing has been written to the disk.

## Keep another system

If a disk has at least 26 GB that no partition uses, you can install into that space. Everything else on the disk stays. To make space:

1. Choose *Open Disk Utility* where you choose a disk.
2. Make a partition smaller there, and apply the changes.
3. Go back to the installer, and choose the free space.

If a partition of Windows can’t be made smaller, shut Windows down completely first, or shrink it there, in *Disk Management*.

## The file system

*btrfs* is a good choice for nearly everyone: it notices files that were damaged, needs less space, and can have snapshots. *ext4* is simpler, and may be faster with large databases.

## Encrypt the disk

You enter the password each time the computer starts. Without it, nobody can read your files. **Nobody can recover it for you.**

## The disk isn’t in the list

- It is smaller than 26 GB.
- The system uses something on it, such as an encrypted volume that is unlocked. Eject it in Files, and choose *Refresh*.
- It is the disc or drive that the computer was started from.

## It doesn’t start from the USB drive

Open the boot menu while the computer starts, usually with F12, F10 or Esc. If the screen stays black, choose *Basic Graphics* in the first menu.

## An update broke something

With the file system btrfs, the system is kept as it was before each update. Your files in your home folder aren't part of it, and stay as they are.

1. Restart the computer, and press F4 a few times as soon as the maker’s logo is gone.
2. Choose *Before Updates*, and the time that you want to go back to.
3. If everything works, open Terminal, and enter `sudo /usr/lib/byo-os/snapshots restore`. From then on, the computer always starts this one.

On NixOS, the menu has all earlier versions of the system, also with ext4.
