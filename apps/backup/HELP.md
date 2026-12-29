<!-- org.byo.Backups | sf:clock.arrow.circlepath | backup, back up, restore, history, earlier version, deleted file, recovery kit, new computer, storage for others, restic -->
# Backups

Back up your files to a disk, another device of yours, or that of a friend, and restore them as they were.

## Set up backups

1. Connect a disk, or choose *Offer Storage…* on another device.
2. Open Backups, and select the disk or device. Your computers without storage for others can’t be selected yet.

The first backup can take hours. Documents are first. You can shut down the computer meanwhile: it goes on later.

After that, there’s a backup every hour, or every day on devices of other people. Each only copies what is different.

## Restore a file

1. Select the location in the sidebar, and choose *Show Files*.
2. Go to the folder that the file is or was in.
3. Drag the slider to go back in time. It only stops at times when something in this folder was different.
4. Select the file, and choose *Restore*.

Nothing is replaced. If there’s a different file with the same name, the restored one gets a number. To put files somewhere else, choose
*Restore To…*.

## Restore everything on a new computer

1. Open Backups on the new computer, and choose *Add Location*.
2. Below *Restore from another computer*, choose the disk or device with the backup.
3. If you’re asked for the password, enter the one from your recovery kit. If the computer belongs to your account, that isn’t necessary.
4. Choose *Restore All Files…*.

## The password of your backups

Backups are encrypted. With an account in Devices, your other devices can open them, and so can a new one once you’re back in to your account. There’s nothing
to write down.

Without an account, only this computer has the password. If it’s lost, nobody can open the backups. Save or print the **recovery kit** (File > Recovery Kit…), and keep
it somewhere else. Before the first backup, you can also choose your own password (File > Choose Password…).

## Choose what is backed up

Select *Backed-Up Files* in the sidebar. Your home folder is backed up, without caches, the trash, and what can be downloaded or built again. You can include games,
containers and virtual machines, leave out more folders, or add some from other disks.

## Store backups of other people

1. Select *Storage for Others*, and choose *Offer Storage…*.
2. Choose who can use it, and how much.

You can see how much they store, but not what. If someone deletes their backups by mistake, or malware does it, choose *Restore Deleted…* within 30 days.

## Why there’s no backup right now

Backups wait for a disk that isn’t connected or a device that isn’t online. They also wait if the battery is below 50 %, and on networks that may cost something. You can
change this in the settings. *Back Up Now* doesn’t wait for the schedule.

## If a backup is damaged

This usually means that the disk is failing. Set up backups to another disk, and use First Aid in Disk Utility.
