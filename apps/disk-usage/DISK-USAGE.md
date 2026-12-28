# Disk Usage

`byo-disk-usage` shows what takes how much space: folders in a list, files on a map, and sums by kind. The three show the
same thing: what is chosen in one is shown in the others.

```sh
byo-disk-usage ~/Movies     # scans a folder
byo-disk-usage --home       # scans the home folder
byo-disk-usage --scan       # shows the volumes
```

## How it counts

- **Size on disk** is what is allocated (`st_blocks`), so files with holes and compressed ones count as much as they really
  take. With the setting `size` as `file`, it is their length.
- A file with several names (hard links) is counted once, where it was found first. The other names say “Counted elsewhere”. If the
  one with the size is moved to the Trash, another one gets it.
- Links aren't followed. Folders themselves have no size, only what is in them.
- Other volumes are listed, but not looked into, unless `other-volumes` is set. What isn't really a disk, such as `/proc`, never is.
  Each subvolume of btrfs is another volume.
- On a Mac, `/System/Volumes/Data` isn't counted if one begins at `/`, as all of it can be found through firmlinks. Files that are only in
  the cloud aren't downloaded.
- Folders that can't be read say so, and so does a line above the list.
- Files that share their data (clones on APFS, reflinks) count fully for each of them, as systems don't say what is shared. So sums
  can be larger than the volume.

What is below the pointer is only an outline on the map, and a text in a line that is as high without one: if the map got another size,
all files would get another place, and something else would be below the pointer.

What was scanned isn't watched. “Scan Selected Folder Again” (`refresh`) reads only that folder.

## How it works

| File | |
|---|---|
| `scan.rs` | up to 8 threads that read folders. A new scan has another number, and those of the old one end by themselves. |
| `tree.rs` | all files in one list, with 40 bytes for each and its name, without paths. Moving a folder changes only a few numbers. |
| `layout.rs` | where each file is on the map (“squarified treemaps”), and what is at a place |
| `paint.rs`, `painter.rs` | the picture, with cushions, in a thread of its own, into shared memory that a [`buffer`](../../system/compositor/BUFFERS.md) shows |
| `rows.rs`, `draw.rs` | the list, and all else that one sees |
| `system.rs` | which volumes there are, and what is different on Linux and a Mac |
| `history.rs` | moving to the Trash, and undoing that, with `byo_kit::trash` |

`tree.rs` has the numbers of files (`Id`). They mean something else after a new scan, so each picture has an `epoch`, and those of an
older one aren't used.

The trash is that of the volume that a file is on, as in `services/files`. Something is never copied for that. As it still takes space
there, the app says that the Trash has to be emptied.
