# Wallpapers from the web

`byo-wallpapers` gets pictures for the desktop from others, and another one every hour, day or week. It is off until someone chooses a
source, in Settings > Desktop and Dock > Desktop. It is the only one that asks these servers.

## What is sent to whom

| Source | Computers that are asked | What is sent |
|---|---|---|
| Wikimedia Commons | `commons.wikimedia.org`, and `upload.wikimedia.org` and `thumb.wikimedia.org` for the files | the topic or the day, and the size that a picture needs, which is that of the largest screen |
| BYO/OS Collection | the same as for Wikimedia Commons, as the files are there | the numbers of some of the files in our list, and the size |
| Art Institute of Chicago | `api.artic.edu`, and `www.artic.edu` for the files | the topic |
| The Met | `collectionapi.metmuseum.org`, and `images.metmuseum.org` and `images2.metmuseum.org` for the files | the topic, and numbers of paintings |

All of them also see the address of the computer on the network, as every server does, and `byo-wallpapers/<version>
(https://github.com/byo-os/byo-os)`, as they want programs to say what they are. There is nothing about the person or the computer in it.

- **Nothing is asked before someone has chosen a source.** That is what they agree with, and the setting says what it means. “Your Choice”
  ends it, and deletes all pictures and lists.
- Looking at what a source has (`?browse`) asks it, too. Settings has a button for that, and downloads nothing before it is pressed.
- A server can only send us on to computers of its own family, such as `*.metmuseum.org`, over HTTPS.
- Nothing is downloaded by itself while the screen is locked, while the computer runs on its battery, or while a `network` that is
  connected has the flag `metered`. `byo-hardware` has to know that. If it doesn't, such as on macOS, it doesn't count. “Next Picture”
  always works.

Requests are made with the program `curl`, which gets the address over stdin.

## The rules of the sources

Whoever adds a source has to read its terms and write down here how they are met. One was left out if its terms don't fit: Pexels and
Unsplash don't want apps that are about wallpapers, and those of Pixabay aren't clear.

**Wikimedia** ([rate limits](https://www.mediawiki.org/wiki/Wikimedia_APIs/Rate_limits),
[user agents](https://foundation.wikimedia.org/wiki/Policy:Wikimedia_Foundation_User-Agent_Policy),
[`maxlag`](https://www.mediawiki.org/wiki/Manual:Maxlag_parameter), [sizes](https://www.mediawiki.org/wiki/Common_thumbnail_sizes)):

- The name of the program, with the address of our public repository
- One request at a time, and at least 1.5 seconds between two. At most 200 in a minute are allowed. There are about three for a new picture,
  and one if a list is there
- `maxlag=5`: if it has too much to do, it says so, and we wait
- After 429 with a `Retry-After` of up to 15 seconds, we wait that long and try again, eight times at most. Otherwise, after 429 and 503, `Retry-After` counts, and otherwise 10 minutes, and longer each time. Nobody can skip that, also not with “Next Picture”
- A list has 50 pictures, and is kept for up to 14 days. The next 50 are only asked for once all were shown
- Files are only asked for with addresses that the server has given to us, with a width of 1920 or 3840, or 500 for small pictures, which it has
  already. Between small ones there are at least 0.4 seconds

**Art Institute of Chicago** ([documentation](https://api.artic.edu/docs/)): up to 60 requests per minute, the header `AIC-User-Agent`, one image at a
time with a second between two, and at most 1686 pixels wide for works in the public domain.

**The Met** ([documentation](https://metmuseum.github.io/)): up to 80 requests per second. The old search has ended in October 2026, so it has to be
`v1.1/search`. If it gets many requests in a short time, it answers with a website instead, which counts as “invalid response”.

## Which pictures

- Only with a license that lets everyone use them if they say who made them: public domain, CC0, CC BY and CC BY-SA. Of the museums, only what they
  say is in the public domain.
- Photos are at least as large as the screen, and 1.2 to 2.6 times as wide as high. They fill the screen. For screens that are wider than 3840 pixels,
  the original is at least as large, but the file is 3840 wide.
- Paintings can be smaller. They have a calm border with a bit of their colors (`fit=frame`), unless they have almost the shape of the screen.
- The topics of Commons are [featured pictures](https://commons.wikimedia.org/wiki/Commons:Featured_pictures), the best ones there, in a category and all
  that are below it. The picture of the day is that of the date here. If it doesn't fit, it is the one of the day before.
- The BYO/OS Collection is a list of files on Commons that we have chosen, in [`collection.txt`](src/collection.txt): a topic in brackets, and the number of a page
  in each line, with its title so that people can read it. Some look like the famous wallpapers of other systems, but none is one of those. Who made them and the
  license come from Commons each time. If a file isn’t there any more, it is left out.
- None comes again before all others were shown.

A file can have 40 MB and 60 million pixels at most, and has to be a JPEG or PNG by its content. It is read once with the same code as wallpapers and
thumbnails, and only then gets its name. If three in a row are of no use, it stops for a while.

## Objects

```
+wallpapers all state=ok source=commons label="Wikimedia Commons" host=commons.wikimedia.org topic=birds topics=… sources=…
+wallpaper now path=/home/ana/.cache/byo-os/wallpapers/commons-123.jpg fit=cover picture=commons-123 title="A lake" by=Ana
  license="CC BY-SA 4.0" license-url=… url=… source="Wikimedia Commons"
```

`state` is `off`, `loading`, `ok`, `waiting` (there is none yet, and it can't get one now) or `trouble`, with a sentence in `trouble`. `sources` and `topics`
have a `name=Label` in each line.

There is a `wallpaper` for each `screen`, or a single one without that prop for all of them. `byo-desktop` and `byo-lock` show it instead of the one in the
settings of the desktop. `fit` is as in `byo_kit::wallpaper::Fit`. Paintings can have a `date`. **Whoever shows who made it has to show `title`, `by`, `license` and links to
`url` and `license-url`**, as the licenses want that.

| Request to `wallpapers:all` | |
|---|---|
| `?next` | another picture, on one `screen` or on all. The answer comes once it is there, or with an `error` that can be shown |
| `?hide` | never show this `picture` again, and get another one |
| `?browse` | show what a `source` has for a `topic`: twelve `wallpaper-choice` objects, and twelve more with the flag `more`. Without anything, it ends, and they go away |
| `?choose` | use this `picture` of those, until someone wants another one. `change` is `manual` then |
| `?keep` | copy this `picture` to `Wallpapers` in the folder for pictures. Who made it goes into `Credits.txt` next to it |

```
+wallpaper-choice commons-123 n=0 path=/home/ana/.cache/byo-os/wallpapers/small/… title="A lake" by=Ana license="CC BY-SA 4.0" url=…
```

Meanwhile, `wallpapers` has `browse-source`, `browse-topic` and `browse-topics`, `browse-state` (`loading`, `ok` or `trouble`, with a sentence in `browse-trouble`) and
the flag `browse-more`. The credits of these have to be shown as well.

Only programs with the [profile](../../system/orchestrator/FIREWALL.md) `wallpapers` can ask. All others can see the objects, but not make some.

The desktop has these in its own menu in the menu bar, and in the one of the second button.

## Settings

In the domain `wallpapers`:

| Key | Default | Meaning |
|---|---|---|
| `source` | `off` | `collection`, `commons`, `artic` or `met` |
| `topic` | | one of the source's `topics`, or else its first |
| `change` | `day` | `hour`, `day` (at midnight), `week` or `manual` |
| `dark` | `false` | in dark mode, there is another picture, which is dark. Up to three are downloaded for that, and if none is, the darkest one is used |
| `per-screen` | `false` | another picture on each screen |

If someone chooses a picture of their own as `wallpaper` in the domain `desktop`, wherever that is, `source` becomes `off`.

## Files

- `~/.local/share/byo-os/wallpapers/state.json`: what is shown, what was, what nobody wants to see again, and when a server can be asked again
- `~/.cache/byo-os/wallpapers/` (`~/Library/Caches/byo-os/wallpapers` on macOS): lists and pictures. Of those that aren't shown any more, 100 MB are kept

## Another source

It is a file with a `Source`, which only knows addresses and answers, and a line in `ALL` in [`source.rs`](src/source.rs). Settings, menus and
everything else know it from there. `source` in `apps/config-editor/src/known.rs` has a list of names, too.
