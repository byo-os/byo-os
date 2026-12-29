<!-- org.byo.Backups | sf:clock.arrow.circlepath | backup, back up, restore, history, earlier version, deleted file, backup key, account recovery, new computer, storage for others, restic -->
# Backups

Back up your files to a disk, another device of yours, or that of a friend, and restore them as they were.

## Set up backups

1. Open Backups, and choose *Add Location*.
2. Choose a disk, a folder or one of your other computers. It has to be online.

On another computer of yours, backups can use half of the free space. You can change that there, in *Backups From Others*.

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
3. If you’re asked for the password, enter your Backup Key. If the computer belongs to your account, that isn’t necessary.
4. Choose *Restore All Files…*.
5. Log out, and log in again, to use the restored settings.

## After you lose all your devices

Once you’ve recovered your account on a new computer, it can’t open anything on your other devices until someone confirms it there. If your backups are on a device where nobody is, you can allow restoring in advance:

1. Select the location in the sidebar.
2. Next to *After account recovery*, choose how long it takes, such as *Allow After 3 Days*.

All your devices are told when someone wants to read the backups, and each can refuse until then. The shorter the time, the less you can do if someone else has recovered your account. Nobody can change or delete backups like this.

To restore, open Backups on the new computer, choose *Add Location*, and then the device below *Restore from another computer*.

## The password of your backups

Backups are encrypted. With an account, your other devices can open them, and so can a new one once you’re back in to your account. There’s nothing
to write down.

Without an account, only this computer has the password. If it’s lost, nobody can open the backups. Save or print your **Backup Key** (File > Save Backup Key…), and keep
it somewhere else. Before the first backup, you can also choose your own password (File > Choose Password…).

## Choose what is backed up

Select *Backed-Up Files* in the sidebar. Your home folder is backed up, without caches, the trash, and what can be downloaded or built again. You can include games,
containers and virtual machines, leave out more folders, or add some from other disks.

## Store backups of other people

1. Choose File > Offer Storage…. It’s there once you’re connected with a person or have another device.
2. Choose who can use it, and how much.

You can see how much they store, but not what. If someone deletes their backups by mistake, or malware does it, choose *Restore Deleted…* within 30 days.

## Why there’s no backup right now

Backups wait for a disk that isn’t connected or a device that isn’t online. They also wait if the battery is below 50 %, and on networks that may cost something. You can
change this in the settings. *Back Up Now* doesn’t wait for the schedule.

## If a backup is damaged

This usually means that the disk is failing. Set up backups to another disk, and use First Aid in Disk Utility.
