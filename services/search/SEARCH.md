# Search

`byo-search` finds files for everyone. It has a `search` object that takes requests:

```
?search 0 search:files text="bubb" limit=20
.search 0 paths="/home/ana/Documents/bubbles.txt\n/home/ana/notes.md"
  snippets="\nThe quick bubble refracts what is behind it"
```

| Prop | |
|---|---|
| `text` | what someone has typed. The last word may not be finished |
| `in` | the folder to search, with all that is in it. The home folder without this |
| `limit` | how many files at most: 20 without this, and never more than 500 |
| `for` | Any name for what this is about. Another request with the same one makes this one pointless, so its answer may have nothing in it. That is for searching while someone types |
| `fresh` | Files have changed just now. Otherwise, names can be from up to 30 seconds ago |

`paths` has one per line, the best first. The same line of `snippets` is what is in that file, around
the words that were found, or empty if it was only the name. Without any, there are no `snippets`.

## Where it is from

Names come from the folders themselves, without what is hidden or made by programs, such as
`node_modules`. That needs no index, always works, and is up to date.

What is in files comes from the index of
[LocalSearch](https://gnome.pages.gitlab.gnome.org/localsearch/), formerly Tracker, which many computers have
already. D-Bus starts it when someone asks for the first time. It reads documents, music, pictures and
text in the usual folders, and its own settings say which. We ask it in SPARQL, over D-Bus, without any
library. Without it, there are only names. `byo-settings write search content false` turns it off.

We looked at others as well: Baloo can only be asked with the libraries of KDE, `plocate` only knows names, and
needs root to learn new ones, and Recoll is an app with an index of its own.

The [launcher](../../apps/launcher) shows files below apps and windows, and Files searches in the folder that is
shown with ⌘F. Ordinary apps can't ask, as they would learn what is in files that they shouldn't know.
