# Reader

`byo-reader` shows articles from feeds (RSS, Atom, RDF, JSON Feed) and books (EPUB 2 and 3). Podcasts are in `byo-podcasts`; both use
[`libs/feeds`](../../libs/feeds/FEEDS.md).

## How text is shown

Articles and pages of books are read into blocks (`content.rs`): text with styles and links, headings, lists, quotes, code, pictures and rows of tables.
`paper.rs` shows them with our own `text` objects. We don't use `web-view`, as that needs the engine, which is a separate download, has no pages, and can't
say what is selected or mark something.

So **nothing of a website or book is ever run or laid out by its own rules**: there are no scripts, forms, frames or fonts of others. Of style sheets, only
bold, italic, monospaced, struck out, hidden and how text is aligned counts.

The compositor lays out the blocks, and says with `!resize` how high each is. All lines of a block are equally high, so we know where each is, and a page can end
between any two. A page is a view that is as high as its lines, with the column in it moved up (`reading.rs`). Long files are cut into parts of at most
40,000 characters, before a heading if there is one.

Which character is below the pointer is asked with `?text-hit`, one question after the other. Places are kept as page file, block and character, so
they stay right with another font or size.

## What is sent to whom

| What | To whom | When |
|---|---|---|
| Nothing but that someone wants the feed | the server of each feed | when it is added, then as often as the settings say (every hour), not before the feed or a `Retry-After` allows it, and only while Reader is open |
| The same for the icon | the website of the feed | once |
| Which article someone reads | the server of its images, if it belongs to the same site as the feed, its website or the article | when it is opened, once for each image |
| The same | all other servers of images | only after *Load Images*, or for feeds with *Load All Images* |
| The same | the website of the article | after *Show Full Text* |

- Adding a feed is the permission to ask its server. The sheet says so. Suggestions there are only names until someone adds one, and an address from another
  program (`feed:`) is only put into the field.
- Pictures that only count readers are left out, by their size and by known addresses.
- After an error, a feed is left alone for 5 minutes, and twice as long each time, up to a day. One that is gone for good (410) isn't asked again.
- All see `byo-reader/1` as the name of the program.

## Files

| | |
|---|---|
| `~/.local/share/byo-os/reader/feeds.json` | the feeds, their folders and state |
| `~/.local/share/byo-os/reader/feeds/<id>.json` | the articles of one: all that are in the feed, those that were saved, and 500 older ones |
| `~/.local/share/byo-os/reader/books/<key>.json` | place, bookmarks and highlights of a book. The key is made from what the book says about itself, so it stays if the file is moved |
| `~/.cache/byo-os/reader` | icons, covers, the list of books, and images, which go after 60 days |

Books are ordinary files in `Books` in the folder for documents, or another one that someone has chosen.

## Settings

In the domain `reader`: `font`, `font-size`, `spacing` (`tight`, `normal`, `wide`), `theme` (`system`, `light`, `sepia`, `dark`), `justify`, `refresh` (minutes,
or 0), `mark-scrolled`, `images`, `closed` (folders at the side), `layout` (`pages`, `scroll`), `writing` (`auto` as the book says, `horizontal`, `vertical-rl`, `vertical-lr`) and `folder`.

Books in Japanese, Chinese and Mongolian can go from top to bottom, see [`VERTICAL.md`](../../system/compositor/VERTICAL.md#books-and-documents). People can have any book and article in any direction. With `vertical-rl`, pages go to the left.

## What it opens

`!open` with `paths` of `.epub` and `.opml` files, or a `url`, also with `feed:`. A book has a window of its own. Reader ends with its last window, unless a feed has
notifications: then it goes on asking without one.

## Limits

- **No DRM.** A book with `encryption.xml` for anything but fonts, or a license of LCP, isn't opened, and we say why.
- How characters are read (ruby) is in brackets after them, not next to them.
- Formulas (MathML), drawings (SVG) in a page, and fixed layouts aren't shown as they are meant. Such books are read as text.
- Two pages next to each other, and notes in several lines, aren't there yet.
