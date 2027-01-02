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
| `within` | A folder or place that nobody gets out of. Only what is in it is at the side. Views and dialogs of apps on [other computers](../remote/REMOTE.md) have it |
| `columns`, `widths` | What lists have besides names: `"size modified kind"`, and how wide that is, as [tables](../controls/LISTS.md#tables) say it |
| `icon-size` | With `view=grid`: 64 px by default, or `file-icon-size` of the theme |
| `info` | There is a panel with a picture of the file that is selected, and what there is to know about it |
| `editable` | Files can be renamed, copied, moved and deleted, see [below](#changing-files) |
| `stacks` | Files that have something in common are together in a [stack](#stacks), until someone opens that. The value says what: `kind` (also without a value), `opened`, `added`, `modified`, `created`, `size`, `name`, `tags`, `app` or `none` |
| `menu` | More items for the menu of the folder, as `name=Label` in each line. Choosing one is `!do` with its `name` |
| `desktop` | It is what is behind all windows: folders give `!open`, and names are `light` or `dark`, whichever can be seen on the picture. It [never scrolls](#where-files-are-on-it) |
| `tabs` | The app has tabs, so folders can be opened in new ones, see `!new-tab` |
| `class`, `width`, `height`, `autofocus` | as on views |

People can change most of these themselves, so a prop counts only when the app gives it
another value. What is selected stays if the view changes.

| Event | Meaning |
|---|---|
| `!select` | `paths`: all files that are selected now, one per line |
| `!open` | `path`: a file was double-clicked, or Enter pressed. Folders open by themselves. If its icon can be seen, `from` says where that is: pass it on with `?open`, and the [window comes from there](../windows/WINDOWS.md#where-windows-come-from) |
| `!navigate` | `path`: another folder is shown, and `name`: what to call it |
| `!new-tab` | `path`, `name`: someone wants a folder in a new tab, one event for each. That is the middle button on a folder, Ctrl or ⌘ on a place at the side or in the bar, Ctrl+Enter, and an item in the menu |
| `!options` | someone shows files in another way: `view`, `sort`, `descending`, `columns`, `widths`, `icon-size`, `info` and `stacks`. An app that wants to keep that gives it to its next view |
| `!do` | `name`: someone has chosen this item of the app's own `menu` |

Messages: `.open path=` (as if it was double-clicked), `.back`, `.forward`, `.up`, `.navigate path=`, `.reveal path=` (shows where a file
is), `.new-folder name=` and `.focus`. `.drop drag=` puts what was dropped on something that stands for the view, such as
its tab, into its folder. It takes the props of `!drop`. `.do name=` is for the menus of an app: it does what the
keys below do, and `name` is one of `cut`, `copy`, `paste`, `duplicate`, `undo`, `redo`,
`folder`, `rename`, `trash`, `hidden`, `peek`, `info`, `larger`, `smaller`, `usual-size`, `icons`, `list`, `tree` and `columns`, `tab` for `!new-tab`, `stack-kind` and so on for stacks, `by-name`, `by-size`, `by-modified` and `by-kind` for sorting, `open`, `share`,
and for [archives](#archives) `contents`, `extract`, `extract-to`, `compress` and `compress-tar`.

Folders are watched, so what changes on the disk changes on the screen. The lists are those of
the [controls daemon](../controls/LISTS.md), so folders can have any number of files.

| Key | |
|---|---|
| Letters | go to the file that begins with them |
| Space | look into the file, in a window of its own, and close that again. It comes out of the icon, and goes back there. The arrow keys still go to the next one |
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
which is saved under that name. `window` is the one that it is in. It also has a button to
[share](../share/SHARE.md) what is selected then.

A `file-browser` has the folders of `user-dirs.dirs` at the side, and those that people put there: by
dragging them to it, or with “Add to Sidebar” in the menu of a folder. They are in
`~/.config/gtk-3.0/bookmarks`, so GTK apps have the same ones. The menu of a place removes it, but never the folder. That goes for
all places, also “Home” and “Trash”. Those of us that were removed are in `~/.config/byo-os/hidden-places`, so new ones of a later
version still appear. “Restore Default Folders” in the menu of the sidebar has them again.

The sidebar is a [`source-list`](../controls/LISTS.md#lists-of-a-sidebar) in a
[`navigation-view`](../controls/CONTROLS.md#navigation), so it can be made wider, and closed with the button in the bar.

Linked [devices](../devices/CONNECTED.md) whose files one may open are there, too, under “Locations”, together with the places of
[sources](#sources) that want to be there: own ones first, dimmed with “Offline” or “Asleep” if they can't be reached (`devices.rs`, `byo_kit::linked`). Without any, there is no
heading. Nothing connects before someone opens one, not even if something is held over it. Then the view shows a place of its own,
`device://<id>`, which no source knows, while `byo-remote` is asked to `?connect`. It says how that goes, such as that someone has to allow it on
the other device, with “Cancel” and “Try Again”, and goes on to the home folder there (`connect.rs`). That isn't in the history. Others can open
`remote://<id of a device>/`, as only `byo-remote` knows what it calls the computer. Dialogs only have devices if they take places.

The menu of a device has what other apps do with it, if it offers that: “Open Terminal”, “Show Screen” and “Device Settings…”.

What is dropped on a device is copied to its home folder. If it isn't online, or one may not open its files, `byo-transfer` sends it, if it takes files.

The name of the folder in the bar at the top stands for it, and can be dragged, too.

## Stacks

What files can have in common, and where that comes from:

| `stacks` | |
|---|---|
| `kind` | Pictures, documents and so on |
| `opened` | When it was read last, as the file system says. Linux often only notes that once a day, or not at all |
| `added` | When it got into the folder. Only the desktop remembers that, from when it first sees a file |
| `modified`, `created` | Not all file systems know when a file was created |
| `size`, `name` | The name by its first letter |
| `tags` | `user.xdg.tags` on Linux, and those of the Finder on macOS. A file with several is in the stack of the first |
| `app` | The app that it was made or downloaded with: `user.xdg.creator`, or what macOS notes about downloads |

The menu has only those that at least one file knows about, in “Stacks”.

A stack shows its first few files, and an open one a sign instead. A click on the desktop, or a double click in a window, opens it, and
files fly from it to their places, one after the other. Doing that again
closes it, also while they still do that. With two fingers, one goes through the files in it without opening it: the one at the
top changes, with its name, and a click opens that file.

In lists and trees, a stack is a row with a sign in front of it, how many files it has, and their size. The sign, a double click or
→ opens it, with its files below, and ← closes it. Folders come first, and in a tree, each has stacks of its own. In columns, the files
of a stack are in the next one. Files are sorted within their stack. If only a stack is selected, that means all files in it, for menus,
keys and dragging. Apps never get to know about stacks: `!select` has the paths of the files.

## On the desktop

`byo-desktop` draws the wallpaper, and the files in `~/Desktop`, or whatever `XDG_DESKTOP_DIR` says, on it.
Its settings are in the [domain](../settings/SETTINGS.md) `desktop`:

| Key | |
|---|---|
| `wallpaper` | The path of a picture. Without one, it draws bubbles. While there is one [from the web](../wallpapers/WALLPAPERS.md), that is shown instead |
| `wallpaper-dark` | Another one for when everything is dark |
| `fit` | `cover` (default), `contain`, `center` or `tile` |
| `color` | What is around the picture, or all there is without one, as `#rrggbb` |
| `icons` | `false` if there should be no files |
| `stacks` | `true` for stacks |
| `stack-by` | What they are by: `kind` (default) and so on, [as above](#stacks) |
| `icon-size` | While there is enough space. 64 by default |
| `sort`, `descending` | As for views |
| `folder` | Another folder |

The menu of the desktop changes those about files, too, and so does its [menu bar](../DESKTOP.md#menu-bars), which is there while
no window is active. A click on the desktop is enough for that.

### Where files are on it

The desktop doesn't scroll, as there is nothing that would say that there is more. Everything fits instead:

1. As long as there is space, icons are as large as people want them.
2. With more files, they get closer together, and then smaller, down to 32 px with names that one can still read.
3. What doesn't fit even then is in a stack in the last place, such as “23 more”. A click shows the whole folder in a window.
   If it is the files of an open stack that don't fit, only those are in one, so opening a stack never moves away others.

Files are in order until someone drags one somewhere else. From then on, all stay where they are, and new ones get the first
free place, or that where they were dropped. “Sort By” in the menu puts them in order again, and “Manual”, which is
there as well, brings the places back. Stacks are always in order.

Places are saved as how far they are from the nearest edges, so files at the right stay there on another screen. What is
shown is always worked out from that. If a screen is too small, files are elsewhere on it, or in the stack at the
end, but their places aren't changed, so they are back there on a large one. The files with places, and when each file was
added, are in `~/.local/share/byo-os/files/desktops`. A file that gets another name keeps its place.

## Changing files

With `editable`, a view does all of this by itself, and the app has nothing to do with it. That goes for the menu
[Edit](../DESKTOP.md#edit-and-window), too, while the view has the focus.
[`apps/explorer`](../../apps/explorer) is just that, in windows with [tabs](#in-windows-with-tabs).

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
puts files back to where they were. “Share…” is a [`share`](../share/SHARE.md) with
what is selected. “Send To” has one's own other [devices](../devices/CONNECTED.md) that are online and take files, and asks [`byo-transfer`](../transfer/TRANSFER.md) to send it there.

Files can be dragged to folders, places at the side, other views and other programs. That moves
them, or copies them if it is to another disk. Ctrl copies and Shift moves in any case. What
comes from other programs is always copied.

Folders open if something is held over them for a moment, also those at the side. If it is let go somewhere else,
the view shows what it did before.

Nothing is ever replaced: a file gets a number if there is one with its name. If something goes
wrong in the middle, what is only half there is removed, and the original stays.

## In windows with tabs

Each tab of `byo-explorer` has a `file-browser` of its own in a [`tab-view`](../controls/TABS.md). It keeps where one was
before, what is selected and how files are shown, also if the tab is dragged to another window.

| Key | |
|---|---|
| Ctrl+T, Ctrl+W | a new tab with the same folder, and close it. The last one closes the window, as Ctrl+Shift+W does |
| Ctrl+Shift+T | the tab that was closed last, with its folder and how it showed files. It doesn't know what was before that any more |
| Ctrl+Tab, Ctrl+Shift+Tab | the next tab, and the one before |
| Ctrl+Shift+\ | all tabs at once |

Files can be dropped on a tab. If they are held over it for a moment, it is shown. The [menu “Window”](../DESKTOP.md#edit-and-window)
can also move a tab to a new window, and those of all windows into one.

## Dialogs

```
+file-dialog open mode=open title="Open Image" parent=editor multiple
  filters="Images:*.png *.jpg;All files:*"
!select 0 open paths="/home/ana/a.png\n/home/ana/b.png" filter=Images
!close 0 open
```

- `mode` is `open`, `save` or `folder`. `name` and `folder` are what to suggest, `filter` the
  name of the filter to begin with, and `accept` what the button says.
- `parent` is the window that waits for it. The dialog is a [sheet](../windows/WINDOWS.md#sheets) of it,
  and nothing else can be done in the window until then. With the flag `modeless`, the dialog is a window of its own above that one, and
  both can be used. The app can leave it open after `!select`, for more files. Without a `parent`, it is never modal.
- `!select` has the paths, one per line, and `!close` means that nothing was chosen. The app
  destroys the object after either.
- For `save`, people were asked already if they want to replace a file.
- With the flag `photos`, phones show the library of pictures and videos instead of files. The paths are then those of copies. Elsewhere, it does
  nothing.

It has to be at the top level, not in a window.

Dialogs only offer files that are on this computer, as apps need a path that they can open.
What is in an archive has to be extracted first. Only if `folder` is a place, such as `remote://office/home/ana`, the answer is one, too, and
other places are at the side. There is no New Folder there, and whether a name is taken is only known from what is shown.

## With little space

A `file-browser` that is narrower than 480 px, also in a dialog, has either the places or the files, as pages (`narrow.rs`): the button for the
sidebar shows the places, and choosing one shows its files. The path has only the present folder then, and the info panel covers the files.

On a phone, a tap opens. A finger from the left edge goes to the folder before, or to the places if there was none. Dialogs for several files are
different: each tap takes one more file, or puts it back, and only folders open. What is at the bottom of a dialog goes into two rows.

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
`modified` can be anything that is different when the file is. With the flag `fill`, the picture fills
the whole square, and what is longer is cut off at both ends, as in a grid of photos.

Thumbnails are shared with other programs, in `~/.cache/thumbnails`. Pictures are read by
`byo-preview` itself, videos and rare kinds of pictures with `ffmpeg`, and PDFs with
`pdftoppm`, if they are installed. On macOS, the system reads what we can't: ImageIO pictures
such as HEIC, CoreGraphics PDFs, and Quick Look videos and documents. Files that are only in the
cloud there aren't downloaded for that. If there is no picture of a file that should have one,
the reason is in the log, once for each file.

One can see through some pictures. In a `file-preview`, there are squares behind those, which are as large as before however large the
picture is made. A `thumbnail` only has them if hardly anything of it could be seen otherwise: it is mostly transparent, or all of it is nearly
white or nearly black. Other icons stay as they are. `checks=false` leaves them out. They have the color `control` of the theme, and aren't part of
the pictures in `~/.cache/thumbnails`, so older ones there needn't be made again.

A `file-preview` of a video or of music has a [`media-view`](../media/MEDIA.md) in it, which
plays it. With `autoplay`, it does so at once, as when someone looks into a file with Space. If
nobody claims that type, the picture stays.

A `file-preview` can show more than the first page, for apps such as `byo-viewer`:

| Prop     |                                                                             |
|----------|-----------------------------------------------------------------------------|
| `page`   | Which one, from 1                                                           |
| `detail` | How many pixels its longer side should have. It fills its space then, even if it is larger than the picture |
| `inset`  | How much space is at the left and right of text, in pixels, so that it is in line with what is around it. Usually 8 |
| `turn`   | 90, 180 or 270 degrees to the right                                         |
| `autoplay` | Videos and music play at once                                       |
| `events` | With `load`, it says what there is: `!load 0 p type=application/pdf pages=2 sizes="794x1123,794x1123"`. The sizes are in pixels, without zoom. Text and so on has no pages |

`byo-viewer` shows the pages of a document below each other, or turns them with `turning.rs` of the kit, one or two at once (`layout` and `turn` in the domain `viewer`).
Those that come next are made ahead of time, in a view that nobody sees, and go from there to where they are turned (`book.rs`).

## Version control

If [`byo-versions`](../versions/VERSIONS.md) runs, views that are `editable` have a letter next to files that aren't as in the last commit of Git,
Jujutsu or Mercurial: M (modified), A (added), U (untracked), R (renamed), ! (conflict), and a dot at folders with something like that in them. After the
path is the branch, which opens the changes in the folder. “Browse Versions” in the menu of a file has what was in it before, and “Show Changes” is in the menu of the
folder. Menus of apps get them with `.do name=versions` and `.do name=changes`. Nothing ever waits for that: badges come when they are known.

## Archives

What opening an archive does is the setting `open-archives` in the [domain](../settings/SETTINGS.md) `files`, which is also
in the settings of `byo-explorer` (Ctrl+,), next to `start-folder`, where its windows start:

- `extract` (default), as on a Mac: everything in it gets next to it. If that is a single file or
  folder, it is that, and otherwise a folder with the name of the archive. If there is one
  already, the new one gets a number.
- `browse`, as on Windows: the same view shows what is in it, like a folder. A bar at the top says
  that this is an archive, how large it is, and whether it can only be read, and has a button that
  extracts all of it. Files can be dragged and copied out of it, and also into it if it can be
  changed.

Both are always in the menu of the right button: “Show Contents”, “Extract Here”, “Extract To…” and
“Compress”, which makes `name.zip`, or `Archive.zip` of several files. Space shows a list of what is in an
archive. In the trash, archives are only looked into.

`byo-files` doesn't know anything about archives. All of this is done by a source,
[`byo-archives`](../archives/ARCHIVES.md), and without that, archives are files like any other.

## Sources

Files don't have to be on a disk. Another program can show them, such as what is in an archive, on a
server, or at a cloud provider. `byo-files` asks it for lists and files, and does the rest: views,
dragging, questions, names that are taken, and `task` objects.

Wherever there is a path in this document, there can also be a place: `scheme:` with a path. The scheme is that of
the source, and what comes after it is the source's own business, except that `/` is between folders, and
names are written as they are, without `%20`. With `scheme://host/…`, it is somewhere else, not on
this computer.

### What a source makes

```
+file-source main scheme=archive mounts="application/zip,application/x-tar"
  makes="application/zip" can="read write make move remove" nested
+file-mount m1 place="archive:/home/ana/a.zip" name=a.zip icon=application/zip
  note="ZIP archive" size=1234 version=17 can=read quick
+file-progress p5 work=5 done=1000 total=5000
```

`file-source` is there for as long as the program runs. The first one that has a scheme gets it.

| Prop | |
|---|---|
| `scheme` | How its places begin. Small letters, digits, `+`, `-` and `.` |
| `mounts` | The types of files that can be looked into. The place of what is in one is `scheme:` with its path |
| `makes` | The types that `?create` can make |
| `can` | What of `read`, `write`, `make`, `move` and `remove` is possible at all. What isn't there isn't offered. Without `move`, files are read, written with another name, and removed |
| `nested` | Files in its own places can be looked into as well |

`file-mount` says what there is to know about one archive, server or account. It is optional, and
only counts for schemes of the same program.

| Prop | |
|---|---|
| `place` | Where it begins. All that is below belongs to it |
| `name`, `icon` | What people see. The icon is that of a type, such as `application/zip` or `inode/directory;role=remote` |
| `note` | What it is, in a few words |
| `size`, `free` | In bytes |
| `can` | as above, but only for this one |
| `version` | Anything. If it is another one, files have changed, and what is shown is listed again |
| `changed` | Only these folders have changed, one per line |
| `quick` | Single files can be read quickly, so there are thumbnails and previews of them |
| `sidebar` | It is shown at the side, also if nobody has opened it |

### What it is asked

All requests go to its `file-source`, and have a number in `work`. Several can come at once, and none should
hold up the others. There is no time limit.

| Request | Answer |
|---|---|
| `?list place=` | what is in a folder, see below |
| `?info places=` | `size` and `files`: how much it is with everything in it, as far as that is known |
| `?read places= to=` | Copies them into an empty folder on this computer, each with its own last name, and all that is in it. `left-out` is how many things there were that can't be copied |
| `?write paths= names= to=` | Copies files and folders of this computer into a folder, with these names. It also has to say `left-out`, as whoever moves something deletes the originals only if all of it was copied |
| `?make place=` | a new folder |
| `?move places= names= to=` | gives them these names in this folder, which can be the one that they are in |
| `?remove places=` | for good, with all that is in them |
| `?create paths= to= type=` | makes a new file of a type that is in `makes`, with these files in it |
| `?login place= password=` | also with `name`, if it asked for one |

Lists of places, paths and names have one per line. If a place itself is a file of `mounts`, `?read`
copies the file, or what is in it if the place ends with `/`. The root of something is always a folder with
its name.

If a name is taken, the answer is `exists`. `byo-files` looks for free names before it asks.

```
?list 0 archives:main work=3 place="archive:/home/ana/a.zip"
.list 0 entries="d - 1766660000 docs\nf 1234 1766660000 a%20picture.png"
```

There is a line for each file: `f`, `d` for folders or `l` for links, its size, when it was changed in seconds since
1970, and its name as in a URI. What isn't known is `-`. Long lists can be in a file or
[shared memory](../../system/compositor/CLIPBOARD.md) at `path` instead. If there is more, the answer
has `next`, with anything in it, and it is asked again with the same `next`. What is there already is shown
meanwhile.

Two messages come without an answer:

- `.shown places=` has all places of the source that are on the screen now. For these, it should have
  `file-mount` objects, and look for changes. An empty one means that nobody looks any more, so connections can be closed.
- `.cancel work=`: nobody wants that any more. The request has to be answered in any case, with
  `cancelled`.

What takes long can say how far it is with a `file-progress`, with `work`, and `done` and `total` in bytes.
It ends with the request.

### Errors

An answer with `error` has one of these words. `message` can say it better, in a sentence for people without a period.

| Word | |
|---|---|
| `login` | It needs a password, or with `asks="name password"`, a name as well. The view asks for them, sends `?login`, and then the same request again. If that gets `login` for an answer, they were wrong |
| `ask` | It could be a bad idea, and `message` says why. If people want it anyway, the request comes again with `sure` |
| `gone` | There is nothing |
| `denied`, `read-only` | It isn't allowed, or not possible for anybody |
| `offline` | There is no connection. Once it is back, another `version` has everything listed again, and so does sending `+file-source` again |
| `exists` | The name is taken |
| `full` | There is no space left |
| `unsupported` | It can't do that |
| `damaged` | What is there makes no sense |
| `cancelled` | after `.cancel` |

If a request fails, nothing of it may be left behind.

### Who may be one

A source sees the paths of files that are opened with it, and can put anything on the screen as a file. So
only programs with the [profile](../../system/orchestrator/FIREWALL.md) `file-source` can make these objects. Nobody but `byo-files`
may ask them, as they could read files for others that those can't read themselves. Passwords are only sent to the source, and
`byo-files` doesn't keep them.

## Limits

- Files are those of the computer that the daemon runs on, and what [sources](#sources) show.
- In places of sources, one can't search, there is no trash, and files that are opened are copies:
  what is changed in them doesn't get back.
- Names that aren't valid UTF-8 are shown, but can't be chosen. Paths with a line break can't be
  told from two.
- Owners of files, and what they have besides their content, such as ACLs, aren't copied. What was
  deleted for good can't be undone.
- On Windows, what is deleted goes to the Recycle Bin, and undoing brings it back, but it isn't shown here. If a
  volume has none, nothing is deleted. Tags and the app that a file is from aren't known there.
