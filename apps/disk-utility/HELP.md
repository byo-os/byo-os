<!-- org.byo.DiskUtility | sf:internaldrive | drive, format, erase, partition, mount, eject, USB, image, iso, repair -->
# Disk Utility

Mount, check, erase and partition disks, and create images of them.

## Erase a USB drive

1. Copy the files that you need to another disk.
2. Select the drive in the sidebar.
3. Press ⇧⌘E, and enter a name and a format. exFAT works with Windows, macOS and Linux.
4. Check the name and size of the disk before you confirm. **Erasing can’t be undone.**

## Change partitions

1. Back up the files on the disk.
2. Select the disk, and choose *Partition*.
3. Select a partition to resize or delete it, or free space to add one.
4. Check the list of planned changes, and choose *Apply*. Nothing is changed before that.

Deleting a partition deletes everything on it.

## Repair a disk

Select the disk, and choose First Aid.

## Write an image to a USB drive

Select the drive, and choose *Restore From Image…* to write an `.iso` or `.img` file to it. Everything on the drive is deleted.

## Why a button is disabled

The disk that the system runs from can’t be erased or restored here.
