# Photos

`byo-photos` shows the pictures and videos in folders that someone has chosen, first the folder “Pictures”. The files stay where they
are and are never changed. It needs no other program, but with `ffmpeg` there are pictures of videos, and on Linux more kinds of
pictures can be edited (on macOS, `sips` reads them).

## What there is

- The library by years, months, days or as one grid (Ctrl+1 to Ctrl+4), favorites, videos, places, edited pictures and albums
- One picture in the whole window (double click, Enter or Space), with its camera, lens and place (Ctrl+I)
- A slideshow in full screen (Ctrl+Shift+P): Space pauses, arrows go on and back. Videos play until their end
- Editing (Ctrl+E): light and color, filters, crop, straighten, rotate and flip
- Importing from cards and cameras that appear as a disk with a folder `DCIM`, or from any other folder
- Undo for all of this, also for the Trash

There is no recognition of faces or things, and nothing is sent anywhere. Places are only coordinates until someone gives them a
name, as finding names would tell a server where the pictures were taken. “Show in Maps” opens a map there, which then
asks its server for that part.

## Files

| Where | What |
|---|---|
| `~/.local/share/byo-os/photos/favorites.txt` | one file per line |
| `…/albums/<id>.txt` | the name of the album, then its files |
| `…/edits.txt` | the file, a version, and what was changed: `turns=1 filter=noir exposure=20` |
| `…/edited/<hash>/<name>.jpg` | the picture with these changes, which can be made again |
| `…/places.txt` | latitude, longitude and name |
| `~/.cache/byo-os/photos/index` | when and where each file was taken, so that only new ones have to be read |

Paths are written as in addresses, with `%20` for a space. If a file is moved within the folders, it keeps all of this, as long as
only one other file has the same size and time.

Sharing, dragging and exporting give the changed version, if there is one, with the date, place and camera of the original.

## How it works

- `scan.rs` looks for files in a thread of its own, at the start, after 30 seconds when the window becomes active, and with F5. `exif.rs` and
  `movie.rs` read dates and places. Without a date in it, the name counts, such as `IMG_20240612_140322.jpg`, and then the time of the file.
  Folders with `.nomedia`, hidden ones, and libraries of other apps are left out.
- The grid is a `grid-view`, which says with `!range` what can be seen, so only that is made, also with 50,000 pictures.
- Small pictures are `thumbnail` objects with `fill`, large ones `file-preview`, and videos in a slideshow `media-view`.
- `look.rs` is what a recipe does to pixels. While someone edits, `painter.rs` draws into a `buffer` that way. `render.rs` makes the file
  after that.
- `import.rs` copies under a hidden name first. It never replaces or removes anything, also not on the card. What the library
  has already, with the same size and time, isn't imported again.

## Settings

In the domain `photos`:

| Key | |
|---|---|
| `folders` | one per line, or empty for “Pictures”. New pictures are imported into the first one |
| `order` | `new` or `old` first |
| `slideshow` | seconds for each picture |
| `import-folders` | `day` (`2024/2024-06-12`), `month` (`2024/2024-06`) or `none` |

## Limits

- Phones that only talk PTP or MTP don't appear.
- Albums are in the order of time. Raw files and the videos of Live Photos are items of their own.
- Videos and GIFs can't be edited.
- Files with names that aren't UTF-8 are left out.

## With little space

Windows narrower than 480 px have three square pictures next to each other, with almost nothing between them, and info and tools below a picture
instead of next to it. On a phone, the first places of the sidebar are tabs at the bottom, and one picture follows the finger (`finger.rs`): to the
side for the next one, down to close it. A tap hides the toolbar.
