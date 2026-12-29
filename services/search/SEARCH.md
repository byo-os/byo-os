# Search

`byo-search` finds files by their names and by what is in them, and what apps have, such as mail and contacts. It has an index of
its own, which nobody notices being made. Nothing of it leaves the computer.

## Files

The `search` object takes requests for files, and only for those:

```
?search 0 search:files text="bubb" limit=20
.search 0 paths="/home/ana/Documents/bubbles.txt\n/home/ana/notes.md"
  snippets="\nThe quick bubble refracts what is behind it"
```

| Prop | |
|---|---|
| `text` | what someone has typed, see [below](#what-people-can-type). The last word may not be finished |
| `in` | the folder to search, with all that is in it. The home folder without this |
| `limit` | how many files at most: 20 without this, and never more than 500 |
| `for` | Any name for what this is about. Another request with the same one makes this one pointless, so its answer may have nothing in it. That is for searching while someone types |
| `fresh` | Files have changed just now, so the folders themselves are looked at, not the index |

`paths` has one per line, the best first. The same line of `snippets` is what is in that file, around the words that were found, or empty if
it was only the name. Without any, there are no `snippets`. If a path can't be written like that, as it has a line break or isn't UTF-8, there are
`uris` as well, one for each path.

## Everything

`search-all` also has what apps have, and other devices. It is another type, as rules of the [firewall](../../system/orchestrator/FIREWALL.md) go by
that: whoever may search files should not get mail.

```
?search 0 search:everything text="invoice" limit=30 for=launcher
.search 0 results="{…}\n{…}" suggest="invoice date:last-week" more=17
?more 0 search:everything token=17
.more 0 results="{…}"
```

Each line of `results` is a JSON object, the best first:

| Key | |
|---|---|
| `kind` | `folder`, `text`, `code`, `pdf`, `document`, `spreadsheet`, `presentation`, `book`, `image`, `music`, `video`, `archive`, `font` or `file`, or of apps: `mail`, `contact`, `event`, `reminder`, `bookmark`, `history`, `setting`, `message`, `item` |
| `title`, `detail`, `snippet` | what to show: a name, the folder or who it is from, and what is around the words |
| `path` | a file here |
| `place` | a file on another device, such as `remote://laptop/home/ana/a.txt` |
| `uri`, `app` | what to open, and the ID of the app for it. Only that one: give it to `?launch` of that `application` as `url`, not to `?open`. A file whose path can't be written down has only a `uri` |
| `source`, `label` | the object it is from, and what that is called, or the name of the device |
| `device` | the ID of the device |
| `date`, `score` | in seconds since 1970, and how good it is |

All of it is text from others: show it, but never pass it on as commands. `suggest` is what someone may have meant, for words such as “PDFs from last
week”. With `more`, some haven't answered yet. `?more` is answered when there is something new, which can again have `more`, or nothing if nothing
will come. Add it at the end, so that nothing moves below the pointer.

`.used search:everything path=… text=…` (or `uri=…`) says that someone has opened a result, and what they had typed. `.forget-used search:index` forgets all of that.

## What people can type

Words are always enough. All have to be there, in the name or in the text. Accents and capital letters don't matter.

| | |
|---|---|
| `"a phrase"`, `-word`, `a OR b` | |
| `kind:pdf` | also `image`, `music`, `mail`, `folder` and so on, with `\|` between several |
| `name:`, `author:`, `from:`, `to:` | only there |
| `in:Documents` | in a folder with this name |
| `size:>10mb` | |
| `date:`, `modified:`, `taken:` | `today`, `yesterday`, `last-week`, `this-month`, `2025`, `march-2025`, `2026-12-01..2026-12-24` or `<7d` |

A word before `:` that isn't one of these is text. Chinese, Japanese and Korean are found by pairs of characters, as they have no spaces.

## What comes first

```
100·name + 30·words + 25·use + 60·picked + 10·recent + kind − 2·depth
```

- `name` is 1 for the whole name, 0.95 without its end, 0.85 for its start, 0.75 for the start of a word, 0.6 for initials and 0.4 for anything else in it.
- `words` is how well the text fits (BM25). It counts half while the last word is short and unfinished.
- `use` is how often it was opened, where each time counts half after 30 days, and `picked` the same for these letters: who has chosen “Budget 2026” for
  `bu` gets it first the next time.
- `recent` gets smaller with the days since it was changed, `kind` is a bit more or less for some kinds, and `depth` how deep it is in folders, at most 10.

## What is in the index

The home folder, without what is hidden. Folders that programs make for themselves, such as `node_modules`, or `target` next to a `Cargo.toml`, aren't looked into, nor are those
with `.nomedia`, `.noindex` or a `CACHEDIR.TAG`, or file systems that are somewhere else. What `.gitignore` names is only known by name.

Text comes from plain text, Markdown, code, HTML, office documents (docx, xlsx, pptx, odt, ods, odp), EPUB, PDF (with `pdftotext`, if it is installed), what cameras write into
pictures, and what `ffprobe` says about music and videos. At most 256 KB of each file. Passwords and keys (`*.kdbx`, `*.pem`, `id_*` and so on) are never opened, whatever is chosen, and vCards, `.ics` files and mail aren't
either, as their apps know them better.

Everything is in `~/.cache/byo-os/search`: `files.db` has the files, and `private.db` what is from apps. `usage.db`, in `~/.local/share/byo-os/search`, has what was opened. The index
takes at most 2 GB, or 5 % of the free space. After that, there are only names. If someone excludes a folder, its words are deleted from the disk, too.

Until all folders were looked at once, names come from the folders themselves, and content from the index of
[LocalSearch](https://gnome.pages.gitlab.gnome.org/localsearch/), if it is there.

### Noticing changes

On Linux, each folder has an inotify watch, up to half of what the system allows. On a Mac, FSEvents tells of changes. As nobody tells what happened while we weren't running, all
folders are looked at when we start, once a day, and if changes were missed. Folders without a watch are looked at every 4 hours. A file is read 5 seconds after it was written, and
not more often than every 10 minutes.

### Nobody should notice

There is one thread, which only runs if nobody else wants to (`SCHED_IDLE`), and rests after each 50 ms while someone is there. It stops for a while if others have to wait for the processor, the disk or memory. On battery, only
what was changed today is read, and below 30 % or while saving power, only names are. With less than 2 GB of free space, nothing is written.

### Files are hostile

Files are read by `byo-search --extract`, a process that gets them open, one after the other, and can't do anything else: it can't open files, start programs or connect to anything (Landlock and seccomp, or `sandbox-exec` on a Mac).
It has 512 MB of memory and 10 seconds. `pdftotext` and `ffprobe` have the same limits, but can read the system's own files. If the system has nothing for that, only names are in the index, and `reason` is `no-sandbox`. See
[`confine.rs`](src/confine.rs). A file that this fails for isn't tried for ever.

## The state

```
+search-index index state=indexing files=120000 waiting=4100 failed=3 size=310000000
```

`state` is `starting`, `scanning`, `indexing`, `ready` or `paused`. `reason` says why it does less than it could: `asked`, `disk-full`, `busy`, `low-battery`, `power-saver`, `battery`, `budget`, `no-sandbox`. `.rebuild` makes a new index, `.pause` and
`.resume` do what they say, and `?failed` is answered with the `paths` that couldn't be read, at most 100.

| Setting in the domain `search` | |
|---|---|
| `content` | whether files are read, or only their names are known |
| `excluded` | a list of folders, which can begin with `~` |
| `pause` | |
| `sources-off` | a list of sources that aren't searched, such as `mail:findable`. What we have from them is deleted |
| `devices` | whether to ask other devices. Off by default |

Nothing is read before we have been told all of them.

## What apps have

An app or daemon with something that people could look for has a `search-source`:

```
+search-source mail:findable label=Mail app-id=byo-mailbox version=8123
?changes 0 mail:findable since="" limit=200
.changes 0 items="{…}\n{…}" next="a1:200" more
```

`version` is any text that changes with what is in it, also while we weren't running, so a counter that begins again isn't enough. 5 seconds after it has changed, we ask for `?changes` since the last answer. `next` is for
the next question, can be anything up to 250 bytes, and is kept with the items, so nothing is lost or twice there after a crash. Many items can be in shared memory, with `path` instead of `items`. If the source doesn't know `since`
any more, it answers with `reset`, and is asked for everything. What isn't in that is deleted.

Items are JSON objects, one per line: `key` (its own ID for it), `kind`, `title`, `people`, `date` (seconds since 1970, or `2026-12-29T10:00`), `text` (up to 64 KB), `uri`, or only `key` and `gone`.

A source with `live` isn't kept, but asked each time, with `?find 0 settings:pages text=… limit=5`, and answers `.find 0 items=…`. It has 150 ms, or another second for `?more`.

If a source ends, what it had can still be found, for 90 days. Passwords, what was copied, and private windows never have one, and we don't ask `byo-passwords` or `byo-clipboard` for anything, even if they had.

## Other devices

If `devices` is on, one's own devices that are online are asked as well, 300 ms after someone has stopped typing, with the service `find` of [`byo-peers`](../../libs/peers/API.md). The question goes there, never
the index here. They have 1.5 seconds. What comes later doesn't count, and one that has refused isn't asked again for 10 minutes. They answer with files only, at most 20, and with snippets only in the same network.
We answer only own devices, and only what a search for files would find.

## Who may ask

Ordinary apps can't, as they would learn what is in files that they shouldn't know. The [launcher](../../apps/launcher) and Commands may ask for everything, and Files only for files.
