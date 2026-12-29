# Backups

`byo-backup` makes backups of the home folder with [restic](https://restic.net), a separate program, and shows what is in them. `byo-store` keeps those of
others without being able to read them. The app for both is `byo-backup-browser`, see [`HELP.md`](../../apps/backup/HELP.md).

## Where backups go

| Kind | How it is found again |
|---|---|
| A disk | By the UUID of its file system. The path is only the one on that disk, so a folder where it is usually mounted is never taken for it |
| A folder | By its path |
| A device, one's own or that of someone else | By its ID, over `byo-peers`: service and feature `store` |

Each has a repository of its own, whose ID is remembered. If there is another one, or an empty folder, nothing is written there. Decisions are in
`~/.config/byo-os/backup.toml`, what has happened since in `~/.local/state/byo-os/backup/backup.json`. restic has to be 0.17 or newer for other devices, as older
versions can't use sockets. For disks and folders, 0.16 works, too.

## When

- Every hour, and once a day for devices of others. One backup runs at a time, with the lowest priority.
- On battery only above 50 %, and it stops below 20 %. Not over a metered network, except if someone asks for it.
- After an error, the next try is after an hour, then two, and so on, up to a day. If a device or disk is only away, it is as soon as that is back.
- The first backup has steps: documents and desktop, then pictures, then all. Each is a snapshot, so a break loses little. restic goes on where it was.
- After 7 days without one, there is a notification, and no other one before a backup has worked again. Before that, a device that is away is no problem.

One snapshot is kept for each hour of a day, each day of a month, and each week after that, and never fewer than three. If a disk is full, the oldest ones go. After
a backup, old ones are forgotten (each day), space is freed and the repository checked (each week), a part of the data is read (each 10 backups), and
a few files are restored and compared (each month). Snapshots that disappear without our doing are counted and reported.

## What is in them

The home folder, special folders on other disks, and what people add. `what.rs` has the rules for what is left out: caches, the trash, what builds and packages
make, components, and, if people don't want them, games, containers and virtual machines. Folders with a `CACHEDIR.TAG` are left out, too. Databases are copied
as they are, with their `-wal`, which SQLite can open.

## The password

It is made here (160 random bits), and is the same for all places of a computer. Its file, `~/.local/share/byo-os/backup/password`, can only be read by the
user, like everything that is in the backup. It isn't in the keyring, because that is locked when most backups run. restic gets it over stdin, never as an
argument or in a variable.

- **With an account** (`link-account` is `ready`), it is sealed for the devices of the account and whatever gets someone back in to it. The result is next to
  the backup, as `byo-password.sealed`, or with the device that stores it. A new computer of the account finds and opens it by itself.
- **Without one**, *Save Backup Key…* on the page of the place has it on paper or as a file. Nobody is asked to do that.
- People can choose a password of their own (12 characters or more) before the first backup. It can't be changed later.

`byo-devices` does the sealing:

```
?seal 0 devices:link purpose=backup text=…       → .seal 0 sealed=…
?unseal 0 devices:link purpose=backup sealed=…   → .unseal 0 text=…
```

`sealed` is base64, up to 64 KB. The purpose has to be a part of what is sealed. While there is no answer, all is as without an account.

## Objects

| Object | Props |
|---|---|
| `backup backups` | `version` of restic, or the flag `missing`; `old` (it can't use devices), `running`, `automatic`, `paused-until`, `sealed`, `size` and `files` of what is backed up, `measuring` |
| `backup-place p-<id>` | `place`, `name`, `kind=disk`, `folder` or `device`, `state=ready`, `running`, `waiting`, `paused`, `off`, `failed` or `read-only`, `message`, `last`, `next`, `first`, `count`, `newest` (the name of the last snapshot), `home`, `size`, `progress`, `free`, `total`, `unread`, `lost`, `device`, `person`, `there`, `metered` (it only waits because of that) |
| `backup-rule r-<id>` | what is left out: `name`, `bytes`, `files`, `choice` (it can be included) and `included`. `r-own` has `paths` that people leave out, and `folders` that they have added |
| `backup-offer o-<id>` | storage for others: `to`, `name`, `quota`, `used`, `folder`, `message`, `away`, and with a line for each device `devices`, `names`, `sizes`, `trash`, `seen`. `deleted` has a line for each day with something in the trash: device, number of the day, time and files |

Times are in seconds since 1970. Tasks and notifications are ordinary ones.

Requests to `backup:backups`, with `error` (for programs) and `message` (for people) if they fail:

| Request | |
|---|---|
| `?add path=` or `device=`, `name=` | → `place`. With `read-only`, for a backup of another computer, with its `password`, or without it if it is sealed for the account. For a device, `of` says whose |
| `?disks` | → `paths`, `names`, `free`, `sizes`, a line for each |
| `?space device= name=` | → `quota` (0 if nothing was offered), `used`, `free` on the disk there, and `devices`, `names`, `sizes`, `seen` of what is there |
| `?moments place= path=`, `folder` | when a file, or what is in a folder, was different → `times`, `sizes`, `places` |
| `?restore places= to=` | → `path`, `restored`, `same`, `renamed`, `replaced` (settings), `problems`. Without `to`, everything goes where it was. `all-of=<place>` is for a new computer |
| `?kit` | → `text` and `code` for a QR code |
| `?password text=` | chooses one |
| `?offer to=<person>` or `own`, `bytes=`, `folder=` | → `offer` |

Messages: `.start` (`place`, `on-metered`), `.stop`, `.pause seconds=`, `.resume`, `.remove place=`, `.measure`, `.leave-out` (`rule`, `path` or `folder`, with `on=false` to take
it back), `.quota offer= bytes=`, `.withdraw offer=` (deletes all of it), `.undo offer= device= day=`, `.forget offer= device=`.

**Devices of one's own don't need an offer first.** `store` is always allowed between them, so `?add device=` has the other one make an offer for all own devices by itself, if there is none, with half of what can be used there: a tenth of the disk always stays free, but no more than 20 GB. What was withdrawn is only made
again if someone adds it again. A device with an older version has to offer it itself.

**After an account was recovered,** `byo-devices` has `backup-source` objects for the devices from before. One with `reading=ready` works in `?space` and `?add` with `read-only` like other devices. The new device can only read there: it can't add, delete or
make an offer, and doesn't see what other people store. When that is possible is chosen with `backup-recovery`, see [`CONNECTED.md`](../devices/CONNECTED.md#new-devices-and-the-passphrase).

Settings in the domain `backup`: `automatic`, `on-battery`, `on-metered`, `upload-limit` (KB per second, 0 for none), `include`, `exclude` and `folders`.

## Looking into them

`backup:/<place>/<snapshot>/home/ana` is a place of files, see “Sources” in [`FILES.md`](../files/FILES.md). Lists are kept in `~/.cache/byo-os/backup/lists`, as a
snapshot never changes. Restoring goes to a folder on the same disk first, and is then moved. Nothing is replaced: a file that is different here gets a neighbor
with another name. On a new computer, settings from the backup count, and those here become `….before-restore`.
What is in `~/.local/state/byo-os` stays as it is there, as it is about the computer. The keys of a connected device, which are in it, are never in a backup.

## The store

`byo-store <folder> <socket> <bytes>` runs once for each offer, so people never share a process or a folder. It speaks the REST API (version 2) of restic. Which
device a stream is from is told by `byo-backup` in the first line, which knows it from `byo-devices`, never from the other side.

- Files can be added, but not replaced. Their name has to be the hash of what is in them, or they aren't kept.
- What is deleted is in the trash for 30 days in which the store runs, and counts to the space. So someone who breaks in to a computer can't destroy its
  backups, and `.undo` brings them back. A clock that jumps can count for one day at most.
- It reads everything again bit by bit, and tells the owner which files are damaged. Those are repaired from what is still on the owner's computer.
- Another device of the same person can read, but not change.
- It keeps space free on the disk, and has limits for sizes, numbers and connections.

Whoever stores something sees how much it is and when, but no names, not even that of the computer.

## Tests

Those with a real restic use `BYO_TEST_RESTIC`, or what is installed. Without one, they only say so.
