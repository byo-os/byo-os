# Files

`byo-files` shows files for everyone, so that they look and work the same everywhere. It has
the names, sizes and icons. What is in files is shown by `byo-preview`. Both are ordinary
programs, and others can take their place by claiming the same types.

| Type | Claimed by | What it is |
|---|---|---|
| `file-view` | files | the files in a folder, as icons, list, tree or columns |
| `file-browser` | files | the same, with places at the side and a bar at the top |
| `file-dialog` | files | a window for choosing files |
| `file-icon` | files | the icon of a file or a kind of files |
| `thumbnail` | preview | a small picture of what is in a file |
| `file-preview` | preview | a large one, or its text |

[`examples/47-files.py`](../../examples/47-files.py) uses most of them.

## Views

```
+file-view files path="/home/ana/Pictures" view=grid multiple class="w-full h-full"
```

| Prop | Meaning |
|---|---|
| `path` | The folder. `~` is the home folder, which it also is without this |
| `view` | `grid`, `list` (default), `tree` or `columns` |
| `sort`, `descending` | `name` (default), `size`, `modified` or `kind` |
| `multiple` | Several files can be selected |
| `filter` | Patterns such as `"*.png *.jpg"`. Folders are always shown |
| `only-folders`, `show-hidden` | |
| `columns`, `widths` | What lists have besides names: `"size modified kind"`, and how wide that is, as [tables](../controls/LISTS.md#tables) say it |
| `icon-size` | With `view=grid`: 64 px by default |
| `info` | There is a panel with a picture of the file that is selected, and what there is to know about it |
| `editable` | Files can be renamed, copied, moved and deleted, see [below](#changing-files) |
| `stacks` | With `view=grid`: files of a kind are together in a stack, until someone opens that |
| `desktop` | It is what is behind all windows: folders give `!open`, and names are `light` or `dark`, whichever can be seen on the picture |
| `class`, `width`, `height`, `autofocus` | as on views |

People can change most of these themselves, so a prop counts only when the app gives it
another value. What is selected stays if the view changes.

| Event | Meaning |
|---|---|
| `!select` | `paths`: all files that are selected now, one per line |
| `!open` | `path`: a file was double-clicked, or Enter pressed. Folders open by themselves |
| `!navigate` | `path`: another folder is shown, and `name`: what to call it |

| `!options` | someone shows files in another way: `view`, `sort`, `descending`, `columns`, `widths`, `icon-size` and `info`. An app that wants to keep that gives it to its next view |

Messages: `.back`, `.forward`, `.up`, `.navigate path=`, `.reveal path=` (shows where a file
is), `.new-folder name=` and `.focus`. `.do name=` is for the menus of an app: it does what the
keys below do, and `name` is one of `cut`, `copy`, `paste`, `duplicate`, `undo`, `redo`,
`folder`, `rename`, `trash`, `hidden`, `peek`, `info`, `larger`, `smaller`, `usual-size`, `icons`, `list`, `tree` and `columns`.

Folders are watched, so what changes on the disk changes on the screen. The lists are those of
the [controls daemon](../controls/LISTS.md), so folders can have any number of files.

| Key | |
|---|---|
| Letters | go to the file that begins with them |
| Space | look into the file, in a window of its own, and close that again. The arrow keys still go to the next one |
| Backspace, Alt+Up | the folder that this one is in |
| Alt+Left, Alt+Right | back and forward |
| Left, Right | in trees, close and open folders. In columns, go to the next |
| Ctrl+1 to Ctrl+4 | icons, list, tree, columns |
| Ctrl+H | show hidden files |
| Ctrl++, Ctrl+-, Ctrl+0 | larger and smaller icons |
| Ctrl+I | the panel with information |
| Ctrl+F | search in the folder, by name and by what is in files, as [`byo-search`](../search/SEARCH.md) finds them |

## At the side

With `toolbar=org.byo.Explorer`, people can change what is in the [toolbar](../controls/TOOLBARS.md) of a `file-browser`,
which is saved under that name. `window` is the one that it is in.

A `file-browser` has the folders of `user-dirs.dirs` at the side, and those that people put there: by
dragging them to it, or with the menu of a folder. That of a place removes it. They are in
`~/.config/gtk-3.0/bookmarks`, so GTK apps have the same ones.

The name of the folder in the bar at the top stands for it, and can be dragged, too.

## On the desktop

`byo-desktop` draws the wallpaper, and the files in `~/Desktop`, or whatever `XDG_DESKTOP_DIR` says, on it.
Its settings are in the [domain](../settings/SETTINGS.md) `desktop`:

| Key | |
|---|---|
| `wallpaper` | The path of a picture. Without one, it draws bubbles |
| `wallpaper-dark` | Another one for when everything is dark |
| `fit` | `cover` (default), `contain`, `center` or `tile` |
| `color` | What is around the picture, or all there is without one, as `#rrggbb` |
| `icons` | `false` if there should be no files |
| `stacks` | `true` for stacks |
| `folder` | Another folder |

## Changing files

With `editable`, a view does all of this by itself, and the app has nothing to do with it.
[`apps/explorer`](../../apps/explorer) is just that, in a window.

| Key | |
|---|---|
| F2 | another name |
| Ctrl+C, Ctrl+X, Ctrl+V | copy, cut and paste, also to and from other programs. A picture or text that was copied becomes a file |
| Ctrl+D | a copy next to it |
| Ctrl+Shift+N | new folder |
| Delete | move to the trash, which is the one that other desktops have, too |
| Shift+Delete | delete for good, after a question |
| Ctrl+Z, Ctrl+Shift+Z | undo and redo, except for that |

The right button has a menu with these, and with the apps that can open a file. In the trash, it
puts files back to where they were.

Files can be dragged to folders, places at the side, other views and other programs. That moves
them, or copies them if it is to another disk. Ctrl copies and Shift moves in any case. What
comes from other programs is always copied.

Folders open if something is held over them for a moment, also those at the side. If it is let go somewhere else,
the view shows what it did before.

Nothing is ever replaced: a file gets a number if there is one with its name. If something goes
wrong in the middle, what is only half there is removed, and the original stays.

## Dialogs

```
+file-dialog open mode=open title="Open a picture" parent=editor multiple
  filters="Pictures:*.png *.jpg;All:*"
!select 0 open paths="/home/ana/a.png\n/home/ana/b.png" filter=Pictures
!close 0 open
```

- `mode` is `open`, `save` or `folder`. `name` and `folder` are what to suggest, `filter` the
  name of the filter to begin with, and `accept` what the button says.
- `parent` is the window that waits for it. The dialog is a [sheet](../windows/WINDOWS.md#sheets) of it.
- `!select` has the paths, one per line, and `!close` means that nothing was chosen. The app
  destroys the object after either.
- For `save`, people were asked already if they want to replace a file.

It has to be at the top level, not in a window.

## Icons

`+file-icon i path="/home/ana/a.png" size=32` or `+file-icon i type=image/png`.

Kinds of files come from the shared MIME database, and from how a file begins if its name says
nothing. `byo-icons` draws them (see [`ICONS.md`](../icons/ICONS.md)), so without it there are none.

## Previews

```
+thumbnail t path="/home/ana/a.png" size=64 modified=1766660000 { +icon i … }
+file-preview p path="/home/ana/a.png" class="w-full h-full"
```

What is in a `thumbnail` is shown until there is a picture, and stays if there is none. Without
a program that claims the type, it is all there is. `type` can be given if it is known.
`modified` can be anything that is different when the file is.

Thumbnails are shared with other programs, in `~/.cache/thumbnails`. Pictures are read by
`byo-preview` itself, videos and rare kinds of pictures with `ffmpeg`, and PDFs with
`pdftoppm`, if they are installed. On macOS, the system reads what we can't: ImageIO pictures
such as HEIC, CoreGraphics PDFs, and Quick Look videos and documents. Files that are only in the
cloud there aren't downloaded for that. If there is no picture of a file that should have one,
the reason is in the log, once for each file.

A `file-preview` of a video or of music has a [`media-view`](../media/MEDIA.md) in it, which
plays it. With `autoplay`, it does so at once, as when someone looks into a file with Space. If
nobody claims that type, the picture stays.

A `file-preview` can show more than the first page, for apps such as `byo-viewer`:

| Prop     |                                                                             |
|----------|-----------------------------------------------------------------------------|
| `page`   | Which one, from 1                                                           |
| `detail` | How many pixels its longer side should have. It fills its space then, even if it is larger than the picture |
| `turn`   | 90, 180 or 270 degrees to the right                                         |
| `autoplay` | Videos and music play at once                                       |
| `events` | With `load`, it says what there is: `!load 0 p type=application/pdf pages=2 sizes="794x1123,794x1123"`. The sizes are in pixels, without zoom. Text and so on has no pages |

## Limits

- These are the files of the computer that the daemon runs on.
- Names that aren't valid UTF-8 are shown, but can't be chosen. Paths with a line break can't be
  told from two.
- Owners of files, and what they have besides their content, such as ACLs, aren't copied. What was
  deleted for good can't be undone.
