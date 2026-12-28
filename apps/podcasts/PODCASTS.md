# Podcasts

`byo-podcasts` plays podcasts and audiobooks. Both are in one app, as they are the same to someone who listens: a place that is kept, chapters, a speed,
and going on while one does something else. `byo-media` does the playing.

| File | |
|---|---|
| `library.rs` | What someone follows, how far they are, Up Next, which files are here |
| `books.rs`, `tags.rs` | Audiobooks in folders, and what files say about themselves |
| `feeds.rs` | What to do with whatever comes from servers |
| `online.rs`, `downloads.rs` | The only places that ask servers |
| `play.rs` | What plays, the sleep timer, and the `media-player` for others |
| `draw.rs`, `pages.rs`, `menus.rs`, `consent.rs` | What one sees |
| `notes.rs` | The notes of an episode as text with links. None of their HTML is shown |

Feeds, chapters, transcripts and OPML are read by [`libs/feeds`](../../libs/feeds/FEEDS.md).

## Playing

There is one hidden [`media-view`](../../services/media/MEDIA.md) at the top level, so it goes on when the window is closed. The app ends when it has no
window, nothing to play and no download that is running. A `media-player` object lets the panel, the keys of a keyboard and the lock screen control it.
“Next” is the next chapter, or else the next episode of Up Next.

The place is written down every ten seconds, and whenever it is paused. While a file opens, `byo-media` says that it is at 0. That doesn't count, or the
place would be lost.

Chapters are from the file that the feed names, or else the feed itself, the times in the notes, or the audio file, whichever has some first. A
book of several files has one chapter for each.

Silence isn't cut out: the filter of ffmpeg that can do it changes the times, so chapters and the place would be wrong.

## Audiobooks

All in `~/Audiobooks`, or the folder from the settings, and what someone has opened from elsewhere. Files are never changed.

- A file at the top is a book, and so is a folder with files in it. In a folder, each `.m4b` is a book of its own.
- A folder around others is who they are by: `Jane Austen/Emma/01.mp3`.
- The title, author and cover are from the tags of MP3 and MP4 files. A picture in the folder is also a cover.

Files with DRM, such as `.aax`, can't be played.

## What is sent to whom

| Server | When | What it gets |
|---|---|---|
| That of a podcast | Someone follows it, then as often as `check` says while the app runs, and to play or download something | Which feed or file, and that nothing is needed if it hasn't changed |
| Those that the feed names for covers, chapters and transcripts | A cover once, the others when someone opens the episode or its transcript | Which file |
| `api.podcastindex.org` | Someone presses Return for a name, after they have agreed | What they have typed |
| `librivox.org` | The same on the page Free Audiobooks, and when they download a book | What they have typed, or which book |
| `archive.org` | They download such a book | Which files |

All get the IP address and the name of the app, and nothing else about the person. Everything is encrypted: addresses with `http` are asked with `https`.
Following podcasts needs no question, as people name the server themselves. An address that a website opens (`podcast:`) is only put into the field.

The two searches have a question each, and `search-allowed` and `librivox-allowed` are the server that someone has agreed to. They can't send us on to
others.

[Podcast Index](https://podcastindex.org) allows this search without a key, and wants to know which app asks. Results are only shown, not
kept. Apple's directory isn't used, as its terms only allow showing results to promote what is in its store. [LibriVox](https://librivox.org/api/info)
has recordings that are in the public domain in the USA. It finds titles by how they begin, and authors by their last name.

## Settings

In the domain `podcasts`:

| Key | |
|---|---|
| `check` | How often to look for new episodes, in minutes. 60, or 0 for never |
| `play-next` | Go on with Up Next. On |
| `hide-played` | Leave played episodes out of lists |
| `speed`, `book-speed` | For episodes and for books, from 0.5 to 3 |
| `download` | How many of the newest episodes of each podcast are downloaded by themselves. 0 |
| `remove-played` | A download goes once it was played. On |
| `limit` | How many GB downloads may take, or 0. If there are more, those that were played first go first. 5 |
| `books` | The folder for audiobooks |
| `search-allowed`, `librivox-allowed` | `ask`, or the server that may be asked |

## Files

- `~/.local/share/byo-os/podcasts/library.json` has the podcasts, places and Up Next, `feeds` their episodes, `books.json` the places and bookmarks in
  books, and `episodes` the downloads. Files there that belong to nothing are removed at the start.
- `~/.cache/byo-os/podcasts/covers` has covers.

A download is a [`task`](../../services/DESKTOP.md) with `can="pause cancel"`. Until all of a file is there, its name ends with `.part`. A free audiobook is in a hidden
folder until all of its files are there.
