# Version control

`byo-versions` knows what Git, Jujutsu and Mercurial know about files, for everyone: which are different from the last commit, on which
branch they are, and what was in them before. It has the window with the versions of a file, too. It never commits, fetches or changes
anything in a repository. The only things that it writes are files that someone wants back.

[Files](../files/FILES.md#version-control) shows badges and the branch. Editors and others can use the same objects, if they have the
[profile](../../system/orchestrator/FIREWALL.md) `versions`: they say which projects someone has.

## Objects

```
+versions all
+repository r1 path="/home/ana/project" name=project kind=git state=ok branch=main changes=3 ahead=1 behind=0 version=7
```

There is a `repository` for each that someone looks at. It goes five minutes after nobody does any more.

| Prop | |
|---|---|
| `path`, `name` | Its folder, without links in the path |
| `kind` | `git`, `jj` or `hg` |
| `state` | `ok`, `missing` (its program isn't installed), `old` (it is too old), `untrusted` (it belongs to another user), `slow` or `failed`. `message` says that for people |
| `branch` | Or the bookmark, or the start of the commit if there is neither |
| `changes` | How many files are different |
| `ahead`, `behind` | How many commits there are that the server didn't have when someone fetched last, and the other way around. Only Git |
| `version` | Another one whenever something is different, so whoever knows more about it asks again |

Whoever shows a folder says so, and it is looked at again as long as that object is there:

```
+version-viewer v path="/home/ana/project/src"
```

That happens soon after something in the folder, the top of the repository or its branches has changed, and else once a minute. The longer it takes, the less often it happens.

## Requests

All go to `versions:all`, with the `path` of a file or folder. Lists have one per line.

| Request | Answer |
|---|---|
| `?file-states path=` | `names` and `states` of what is directly in a folder and different, and its `repository`. All of that is missing if it isn't in one |
| `?changes path=` | all that is different in a folder: `count`, `paths`, `states`, and `from` for those with another name. At most 5000 are listed |
| `?branches path=` | `names` |
| `?history path=` | the versions of a file, the last one first: `count`, `ids`, `authors`, `times` in seconds since 1970, `titles`, and `paths`, as it may have been called something else. At most 500 |
| `?version path= id=` | `file`: a copy of the file as it was then, only to be read. Without an `id`, it is the last version |
| `?diff path= id=` | `text`: what that version has changed, as `diff -u` writes it, `added` and `removed`. Without an `id`, it is what isn't committed. With `cut`, it was too long |

States are `modified`, `added`, `deleted`, `renamed`, `untracked`, `conflict`, and `changed` for folders with something in them.

If something is wrong, there is an `error`, with one of the words of `state` above, or `nowhere`, and a `message`.

`.show versions:all path=` opens the window: for a file with its versions, and for a folder with what isn't committed.

## The window

The list has the versions, and next to it is what is chosen, as a [`file-preview`](../files/FILES.md#previews) or with what has changed. “Restore” has the file be as it
was, after a question, which also says if something would be lost that isn't in any commit. “Restore a Copy” puts it next to the file, with the day in its
name. Neither is a commit.

It belongs to Files, in the dock and so on. The width of its sidebar and its toolbar are remembered as `org.byo.Versions`.

## What repositories can't do

A repository has its own config, and that can name programs. An archive from someone else can have one in it, and Files would only have to show the folder. So nothing of
that is ever started, see the top of `git.rs`, `jj.rs` and `hg.rs`:

- **Git**: `core.fsmonitor`, hooks, all filters, `textconv`, external diffs, signatures, the pager, submodules, and everything that could connect to a server.
  2.31 or later is needed, as older versions can't switch off a filter with an odd name. Folders of other users are only read if they are in `safe.directory`.
- **Mercurial**: the `hgrc` of a repository isn't read at all, with `HGRCSKIPREPO`, which is there from 5.3 on.
- **Jujutsu**: it never looks at the files or makes a commit of them (`--ignore-working-copy`). 0.25 or later is needed.

They get no input, have to be done after 30 seconds, and there are at most four at once. What they say is only data. On a Mac, `/usr/bin/git` isn't started
if the developer tools aren't there, as it would only ask to install them.

On disks of other computers, nothing happens by itself. The window works there, as someone has asked for it.

## Limits

- With filters off, a file that Git LFS has can look different after it was touched, although nothing is. Its older versions are only on the server, which the window says.
- Jujutsu repositories without a `.git` show what was different when `jj` ran last. Most have one, and Git reads those.
- In Mercurial and in Jujutsu without a `.git`, the history ends where a file had another name.
- If the home folder itself is a repository, new files in it aren't shown.
- What Git ignores has no badge.
