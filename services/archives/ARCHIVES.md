# Archives

`byo-archives` shows what is in archives as if they were folders, takes files out of them, puts files
into them, and makes new ones. It is a [source](../files/FILES.md#sources) of `byo-files`, with the scheme `archive`:
`archive:/home/ana/a.zip/docs/b.txt` is a file in `a.zip`. What people see of it, and what opening an
archive does, is up to `byo-files`, see [Archives](../files/FILES.md#archives).

## Which ones

| | Look into, extract | Make | Change |
|---|---|---|---|
| ZIP | ✓ | ✓ | ✓ |
| tar, also with gzip | ✓ | with gzip | |
| tar with bzip2, xz or Zstandard | ✓ | | |
| 7z | ✓ | | |
| A single file with gzip, bzip2, xz or Zstandard | ✓ | | |
| RAR, CAB | with libarchive | | |

- What a file is comes from what is in it, and not from its name. A program that extracts itself is a ZIP, too.
- RAR and CAB need `libarchive`, which macOS and most Linux systems have. It is loaded when somebody opens
  one, and people are told if it is missing.
- ZIP and 7z can have a password. It is asked for when it is needed, and kept in memory until
  `byo-archives` ends. RAR with a password can't be opened.
- An archive in an archive can be opened like any other, but not changed.
- Names in old ZIP files don't say which encoding they have. It is guessed from all of them together,
  which works for Japanese, Chinese, Korean and Russian, for example. Otherwise it is that of DOS.
- `docx`, `epub`, `jar` and so on are ZIP files, but belong to other apps, so they aren't opened as archives.

Changing a ZIP writes a new one next to it, which takes its place at the end. What stays the same is
copied as it is. So the archive is always whole, but there has to be space for another one. Those with a
password, or with something before them, such as a program, can't be changed.

## What archives can't do

An archive can come from anybody. So:

- Nothing is written outside of the folder that it is extracted to. What has `..` in its name is left out. An
  absolute path is taken as one in the archive.
- Links are made after everything else, so nothing can be written through them. Only relative ones that
  stay in the folder are made.
- Devices, pipes and so on are left out. So are the owner, and rights such as setuid. Programs can still be run.
- If there is a name twice, the last one counts. If a disk takes `A` and `a` for the same, one gets a number.
- If what is in it is more than 1 GB, and more than 200 times as large as the archive, people are asked first. The same goes for what
  turns out to be more than the archive says. The disk is never filled up to the end.
- An archive with more than a million things in it can't be opened, nor more than 200 folders in each other.
- On Linux, `byo-archives` can't have more than 4 GB of memory. If an archive needs more, it ends, and the
  orchestrator starts it again.
- On a Mac, the mark that a file is from the Internet (`com.apple.quarantine`) goes to all that comes out
  of it.

If it says that something was left out, that was one of these. If something goes wrong, or is stopped, nothing
stays behind.

## Limits

- What is in a tar can only be read from the start, so a single file from the end of a large one takes as long as all of it.
- Changing a file that was opened from an archive changes only a copy.
- Archives in several parts can't be read.
- Extended attributes and ACLs in archives are ignored.
