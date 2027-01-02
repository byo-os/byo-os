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
between any two (`reading.rs`). With pages, that column is only there to be measured, and nobody sees it. Long files are cut into parts of at most
40,000 characters, before a heading if there is one.

A page is a sheet of its own, with its background and a copy of only those blocks that are on it, which are moved up by what is on the page before. So two can be next
to each other, and the old one stays as it was while it is turned, also if the next chapter has taken its place already. Two pages need enough space for 16 times the size of the
text on each, or else there is one.

`turning.rs` of the kit turns them, which `byo-viewer` uses, too. Most of it is done by the compositor: a page that bends is a view twice as wide, with a page on each half, and
[`curl`](../../system/compositor/LAYERS.md#pages). Pages also slide, fade, or change at once. On a touchpad or with a finger, they follow it, except
from one part of a book to the next, which isn't read before someone goes there.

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
| What someone searches for, and which books they download | Project Gutenberg, Wikisource or the Internet Archive | after agreeing to that one, and then only when they press Enter or *Download* |

- Adding a feed is the permission to ask its server. The sheet says so. Suggestions there are only names until someone adds one, and an address from another
  program (`feed:`) is only put into the field.
- Each website with free books has a question of its own, and a switch in the settings. *Popular Books* there are only names, and covers are only shown once a book was
  downloaded. Nothing else of a website is shown or opened.
- Pictures that only count readers are left out, by their size and by known addresses.
- After an error, a feed is left alone for 5 minutes, and twice as long each time, up to a day. One that is gone for good (410) isn't asked again.
- All see `byo-reader/1` as the name of the program.

## Free books

`catalog.rs` asks the websites, and `free.rs` is the page. Books go into the folder for books, as if someone had put them there.

| | Search | Book |
|---|---|---|
| Project Gutenberg | its OPDS catalog | EPUB 3 with images, or else the older one |
| Wikisource | the API of the one in the language of the person, or the Japanese and Chinese ones if the text has such characters | what `ws-export.wmcloud.org` makes of it |
| Internet Archive | `advancedsearch.php` | the EPUB file in the list of its files |

- From the Internet Archive, there are only books up to 1930 that libraries have scanned, and none that are lent. Anyone can put other things there, whether
  they may or not.
- Standard Ebooks and Aozora Bunko are only links for the browser. The first wants to be sure that a person is there before it gives a book, which we don't get around.

## Files

| | |
|---|---|
| `~/.local/share/byo-os/reader/feeds.json` | the feeds, their folders and state |
| `~/.local/share/byo-os/reader/feeds/<id>.json` | the articles of one: all that are in the feed, those that were saved, and 500 older ones |
| `~/.local/share/byo-os/reader/books/<key>.json` | place, bookmarks and highlights of a book. The key is made from what the book says about itself, so it stays if the file is moved |
| `~/.cache/byo-os/reader` | icons, covers, the list of books, and images, which go after 60 days |

Books are ordinary files in `Books` in the folder for documents, or another one that someone has chosen.

The first page of a book is at the right if there are two, or at the left if it goes from right to left, with nothing next to it. `Spreads` of `turning.rs` counts that. If
there is only a picture on it, it is the cover, and fills the page without margins. What doesn't fit is cut off and stretched a bit. If it has quite another shape, one sees all of it.

## Pages of a fixed size

With a `page-size`, pages are as large as those of a paperback, A5 and so on, and the text is laid out for that, whatever the window does. What one sees is the same
page, made larger or smaller, as a PDF is. `desk.rs` of the kit knows how large that is and which part of it one sees: `fit` always shows all of it, and any other
`zoom` stays as it is if the window gets another size. Two fingers, or a wheel with ⌘, change it. Pages that are larger than the window are moved first, and turned at their end.
Only how the view with the pages is scaled and moved changes then, and the compositor draws [sharp letters](../../system/compositor/TEXT.md#larger-and-smaller). Articles don't have that.

## Settings

In the domain `reader`: `font`, `font-size`, `spacing` (`tight`, `normal`, `wide`), `theme` (`system`, `light`, `sepia`, `gray`, `dark`), `justify`, `refresh` (minutes,
or 0), `mark-scrolled`, `images`, `closed` (folders and sections at the side), `layout` (`pages`, `spread` for two of them, `scroll`), `turn` (`curl`, `slide`, `fade`, `none`),
`page-size` (`auto` for as much as fits into the window, `pocket`, `paperback`, `hardcover`, `a5`, `a4`, `letter`), `zoom` (`fit`, or how many times as large),
`gutenberg-allowed`, `wikisource-allowed`, `archive-allowed`, `writing` (`auto`, `horizontal`, `vertical-rl`, `vertical-lr`) and `folder`.

With `auto`, a book is as it says. If it doesn't, Japanese and Mongolian go from top to bottom, if most letters in its longest files are (`Writing::usual_for` in the kit), but
not if the book says that its pages go from left to right, for Japanese. Articles never say anything, so that is always so for them.

Books in Japanese, Chinese and Mongolian can go from top to bottom, see [`VERTICAL.md`](../../system/compositor/VERTICAL.md#books-and-documents). People can have any book and article in any direction. With `vertical-rl`, pages go to the left.

## What it opens

`!open` with `paths` of `.epub` and `.opml` files, or a `url`, also with `feed:`. A book has a window of its own. Reader ends with its last window, unless a feed has
notifications: then it goes on asking without one.

## Limits

- **No DRM.** A book with `encryption.xml` for anything but fonts, or a license of LCP, isn't opened, and we say why.
- How characters are read (ruby) is in brackets after them, not next to them.
- Formulas (MathML), drawings (SVG) in a page, and fixed layouts aren't shown as they are meant. Such books are read as text.
- Notes in several lines aren't there yet.
