# Feeds

`byo-feeds` reads feeds of websites and podcasts, for [`byo-reader`](../../apps/reader/READER.md) and `byo-podcasts`. It has no window and keeps
nothing.

| Module       | What it does                                                                                          |
|--------------|-------------------------------------------------------------------------------------------------------|
| `parse`      | RSS 0.9x and 2.0, RDF, Atom and JSON Feed, with what iTunes, Podcasting 2.0, Podlove and Media RSS add |
| `fetch`      | `get` asks a server only for what is new (`ETag`, `Last-Modified`), `find` takes what someone has typed, `file` gets pictures, chapters and transcripts |
| `find`       | The feeds that a page names, and its icon                                                             |
| `chapters`   | Chapters of episodes: `podcast:chapters`, or times in the notes                                       |
| `transcript` | WebVTT, SRT, JSON, HTML and plain text                                                                |
| `opml`       | Lists of feeds, which all readers have                                                                |
| `markup`     | XML and HTML as a tree, also if it is broken                                                          |
| `address`    | Parts of addresses, and what people type                                                              |

- **Many feeds are broken.** Nothing is an error but what isn't a feed at all. Tags are closed where they have to end, a lone `&` is text, wrong letters are
  recognized, and prefixes that nobody has declared mean what they usually do.
- **It is only data of others.** Titles and names are plain text in one line. `content` and `summary` are HTML as it was, with scripts and all, so whoever shows them has
  to take only what they know, as the reader does. Addresses are only `http` and `https`.
- **Limits**: 32 MB for a feed, 10 000 items, 2 MB for the text of one, 200 tags in each other. Entities that a file defines itself aren't expanded.
- `http` becomes `https`, as `byo_kit::web` asks nobody else. Websites that don't have it can't be read.
- An `id` is never empty and only once in a feed, also if the feed says something else.

Whoever uses this should ask as seldom as `Feed::wait` says, at most every 15 minutes, and not again before the time in `Problem::Wait` is over.
