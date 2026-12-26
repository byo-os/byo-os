# Maps

`byo-maps` (`org.byo.Maps`) shows the map that the people of [OpenStreetMap](https://www.openstreetmap.org) make, finds
places on it, and the way from one to another. It opens `geo:` links, such as those of addresses in Contacts.

## What is sent, and to whom

What someone looks at on a map says a lot about them. So nothing is sent before the app is opened, and this is
all that is sent afterwards:

| When | What | To |
|---|---|---|
| A part of the map can be seen that isn't in the cache, or is old there | The numbers of its tiles, so roughly which place it is, and how close | `tile.openstreetmap.org` |
| Enter in the search field, or a `geo:` link with a text | The text, which languages the names should be in, and what can be seen, rounded to whole degrees | `nominatim.openstreetmap.org` |
| *What is here?* | Exactly that point, and the languages | `nominatim.openstreetmap.org` |
| Directions have a start and a destination | Exactly these two points, and whether it is for a car, a bicycle or on foot | `routing.openstreetmap.de` |

- The first time, the app shows all of the world. Later, it shows what it did in the end.
- Nothing is sent while someone types. Coordinates such as `38.7, -9.1` aren't sent to a search at all.
- They all get the address of the computer on the network, as every server does, and the name of the app, `byo-maps/0.1.0 (BYO/OS
  desktop environment)`. There is nothing in it about the person or the computer, no cookies, and no `Referer`.
- Everything is encrypted. The app doesn't use servers without HTTPS, except on this computer.
- The one for directions writes down what it is asked, as its
  [terms](https://www.fossgis.de/arbeitsgruppen/osm-server/nutzungsbedingungen/) say.

Favorites, places that were looked for, and what was shown last are in `~/.local/share/byo-os/maps/places.json`, only on this
computer. *File › Forget recent places* removes the second. Tiles are in `~/.cache/byo-os/maps` (`~/Library/Caches/byo-os/maps` on a
Mac), which also shows where someone has looked. That folder can be deleted at any time.

## Where I am

Only if someone presses the button, and only once each time, the app asks the system. It never asks a website that guesses from
the address on the network.

- **Linux:** GeoClue, over D-Bus. It decides whether we may know: it asks an *agent*, a program of the desktop, or its settings
  (`/etc/geoclue/geoclue.conf`) have a section `[org.byo.Maps]` with `allowed=true`. BYO/OS has no agent yet, so
  without that, the app says that it isn't allowed. What GeoClue sends to others itself, such as
  which Wi-Fi networks there are, is in that file, too.
- **macOS:** Core Location only tells apps in a bundle with an `NSLocationWhenInUseUsageDescription` and a signature, after
  asking the person. Our apps are programs without a bundle, so it doesn't work there, and the app says so.

## What the servers ask for

They are run by volunteers with donated money, and everyone can use them within these rules, which were read in December 2026.
They can change, and access can end at any time, so all addresses are [settings](#settings).

**Tiles**, from the [policy of the OpenStreetMap Foundation](https://operations.osmfoundation.org/policies/tiles/):

- `© OpenStreetMap contributors` always is at the bottom right, and opens the page about it.
- The name of the app is in every request.
- Tiles are kept for as long as the server says, or 7 days if it doesn't, and then it is only asked whether there is something
  newer (`If-None-Match`).
- Only what can be seen is loaded, the middle first. What is gone from the screen before its turn isn't asked for. There is
  no way to download an area.
- If the server says that it is busy, it isn't asked again for a minute, and for an hour if it refuses.

**Search**, from the [policy of Nominatim](https://operations.osmfoundation.org/policies/nominatim/): at most one request
per second, from one thread, only for what someone wants to know at that moment. So there are no
suggestions while typing. Answers are kept until the app ends.

**Directions**, from the terms of FOSSGIS, the association that runs that server: at most one request per
second, and a link to [report mistakes on the map](https://www.openstreetmap.org/fixthemap). The one of
OSRM itself is only a demo, so it isn't used.

The policy of Nominatim also says that a tool that writes programs for others shouldn't build it in as a matter of course: it should
be a deliberate and informed decision of the developer. So whoever ships BYO/OS has to read the policy and decide whether
`search` stays as it is. Whoever gives BYO/OS to many people should ask these projects, or run servers of their own.

## Settings

In the domain `maps`. The app has a sheet for the last four (Ctrl+,). The servers are set with
`byo-settings write maps …` or the config editor:

| Key | | Without it |
|---|---|---|
| `tiles` | Where tiles are, with `{z}`, `{x}` and `{y}` | `https://tile.openstreetmap.org/{z}/{x}/{y}.png` |
| `tiles-credit` | Who has made them. Other servers need something else here | `© OpenStreetMap contributors` |
| `tiles-max-zoom` | The highest level that it has | `19` |
| `search` | A server with Nominatim | `https://nominatim.openstreetmap.org` |
| `routes` | One with OSRM, until before the coordinates. `{mode}` is `car`, `bike` or `foot` | `https://routing.openstreetmap.de/routed-{mode}/route/v1/driving` |
| `dark-map` | `auto` (as windows are), `always` or `never`, also in the menu *View* | `auto` |
| `wheel` | `zoom` for a mouse. With `move`, it needs Ctrl or ⌘ for that, and two fingers on a touchpad move the map | `move` |
| `units` | `metric` or `imperial` | `metric` |
| `cache-size` | How much of the disk tiles may take, in MB | `500` |

Tiles have to be pictures (PNG, JPEG or WebP) with 256 pixels on each side, in the usual projection.

## With the hands and the keyboard

| | |
|---|---|
| Move | Drag, two fingers on a touchpad, or the arrow keys. It goes on for a bit if it was fast |
| Zoom | Two fingers apart, Ctrl or ⌘ with the wheel, a double click, `+` and `-`. What is between the fingers stays there |
| Another mouse button | *What is here?*, directions from and to there, and its coordinates |
| Ctrl+F, Ctrl+D, Ctrl+R, Ctrl+L | Search, favorite, directions, where I am |
| Ctrl+C, Ctrl+Shift+C | Copy the coordinates of the chosen place, or of the middle, or a `geo:` link |
| Escape | Back |

The map can't be turned, as the names on it would be upside down.

## How it is drawn

**Pictures instead of shapes.** There also are *vector* tiles, with the shapes and names of what is on the map. With
those, names are sharp at every size and could have the font of the desktop. But to draw them, one needs a renderer with
styles, labels that don't cover each other, and all scripts of the world, which is far more than this app. Free ones
are from [OpenFreeMap](https://openfreemap.org) and `vector.openstreetmap.org`. Pictures are good enough for a map to look
something up on, but they are a bit blurred between two zoom levels, and on displays with a high density.

**Views instead of a buffer.** Each tile is a `view` with an uploaded image, and all of a zoom level are in one view without a size.
While the map moves, the app only changes `translate-x`, `translate-y` and `scale` of that one, once per frame
(`?frame`), and the GPU does the rest. With a [`buffer`](../../system/compositor/BUFFERS.md), the app would have to scale and draw all
pixels itself each time. That is right for videos and games, but here everything stays the same except for its place.

- Until a tile is there, the next larger or smaller ones are shown in its place (`tiles.rs`). So there are no holes when zooming.
- 320 tiles are kept in memory, which is 80 MB, those that were seen last. The compositor has them, not the app.
- A route is drawn as at most 500 thin, turned views (`line.rs`), with only as many corners as one can see.
- For a dark map, the pictures are turned from light to dark once when they are loaded, but keep their hue, so water stays blue.

**`curl` instead of a library.** It is on every Mac and Linux computer, has HTTP/2, knows the proxies and certificates of the
system, and gets its own process. All that it is told goes through its stdin, and settings of the user (`~/.curlrc`) don't count.

## What there isn't

Public transport, traffic, a voice that says where to go, more than one stop, opening hours, maps without
a network, changing the map, and suggestions while typing.
