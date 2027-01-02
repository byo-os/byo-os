# Maps

`byo-maps` (`org.byo.Maps`) shows the map that the people of [OpenStreetMap](https://www.openstreetmap.org) make, finds
places on it, and the way from one to another. It draws the map itself, from the data that [OpenFreeMap](https://openfreemap.org) gives away. It opens `geo:` links, such as those of addresses in Contacts.

## What is sent, and to whom

What someone looks at on a map says a lot about them. So nothing is sent before the app is opened, and this is
all that is sent afterwards:

| When | What | To |
|---|---|---|
| A part of the map can be seen that isn't in the cache, or is old there | The numbers of its tiles, so roughly which place it is, and how close | `tiles.openfreemap.org`, or `tile.openstreetmap.org` with the style *Classic* |
| The same, once a day | Where the newest tiles are. Nothing about the place | `tiles.openfreemap.org` |
| Enter in the search field, or a `geo:` link with a text | The text, which languages the names should be in, and what can be seen, rounded to whole degrees | `nominatim.openstreetmap.org` |
| *What’s Here?* | Exactly that point, and the languages | `nominatim.openstreetmap.org` |
| Directions have a start and a destination, or *Reroute from Here* | Exactly these points and the stops in between, and whether it is for a car, a bicycle or on foot | `routing.openstreetmap.de` |

**Who learns which places someone looks at.** That is OpenFreeMap now, a small project of its own, and not the
OpenStreetMap Foundation, whose pictures the app had before. Its tiles come through the network of Cloudflare, which can see
the same. OpenFreeMap says that it needs no account and no key, and sets no cookies. With *Settings… › Map style › Classic*, only the Foundation
is asked, and with `vector-tiles`, any other server. If OpenFreeMap is there but gives nothing, the app
shows the classic map until it is started again or someone chooses a style, and says so. The Foundation is asked then. That doesn't happen if the
computer is offline.

**The last three ask first.** Before the first request to one of these servers, a sheet says what would be sent and to whom, and
nothing is sent before someone presses *Search* or *Get Directions*. *Cancel* sends nothing, and it asks again the next time.

- The answer is for searching (also *What’s Here?*) or for directions, never both.
- It only counts for the computer that was named. If `search` or `routes` in the settings is on another one, the app asks again. It
  doesn't follow a server that sends it to another one either.
- *Settings… › Privacy* takes it back, with *Ask first*.
- The answer for searching also counts for the dialog with which people choose a place in other apps, and the other way round. See
  [`PLACES.md`](../../services/places/PLACES.md), which also says what maps in other apps send.
- Tiles don't ask, as there is no map without them.
- The first time, the app shows all of the world. Later, it shows what it did in the end.
- Nothing is sent while someone types. Coordinates such as `38.7, -9.1` aren't sent to a search at all.
- They all get the address of the computer on the network, as every server does, and the name of the app, `byo-maps/0.1.0 (BYO/OS
  desktop environment)`. There is nothing in it about the person or the computer, no cookies, and no `Referer`.
- Everything is encrypted. The app doesn't use servers without HTTPS, except on this computer.
- The one for directions writes down what it is asked, as its
  [terms](https://www.fossgis.de/arbeitsgruppen/osm-server/nutzungsbedingungen/) say.

Favorites, places that were looked for, and what was shown last are in `~/.local/share/byo-os/maps/places.json`, only on this
computer. The dialog for a place in other apps shows the first two to people, but the app only gets the one that they choose. *File › Clear Recent Places* removes the second. Tiles are in `~/.cache/byo-os/maps` (`~/Library/Caches/byo-os/maps` on a
Mac), which also shows where someone has looked. That folder can be deleted at any time.

## The current location

The app asks the system once if someone presses the button, and again and again while they [follow](#directions) a route, until
that ends. The position stays on this computer, unless someone uses it for directions. It never asks a website that guesses from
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

**Data**, from [OpenFreeMap](https://openfreemap.org): there are no limits, and no key. It asks to say who has made the map, which is always at the
bottom right. Its tiles have an address with the date of their data, which changes each week. So the app never
has it written down, but reads it from the TileJSON file, at most once a day. If that isn't there, an older one is still good. Tiles are kept
for a week, and then it asks whether there is something newer.

**Pictures**, from the [policy of the OpenStreetMap Foundation](https://operations.osmfoundation.org/policies/tiles/):

- `© OpenStreetMap contributors` always is at the bottom right, and opens the page about it, whatever the style.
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

The policy of Nominatim also says that it should be a deliberate and informed decision to use it. Here it is one of each person: the
server is only asked after they have agreed to that. Whoever gives BYO/OS to many people should still ask these projects, or run
servers of their own.

## Directions

They have a start, a destination, and up to 6 stops in between, which can be moved, removed, and added from the map, too. If there are
several ways, one can choose by time, distance and roads, but only without stops, as the server doesn't look for others then. All of it is one request.

Each step has an arrow, the name and number of the road, and how far it goes on. Roundabouts have the number of the exit, motorways
that of theirs and what is on the signs. Ferries, stops and pushing a bicycle are steps, too. A click shows where it is.

*Start* (Ctrl+Shift+R) shows one step after the other, large. The arrow keys, Space, and Page Up and Down go from one to another. If
the system says where the computer is, the next step comes by itself, with how far it still is, and the map goes along as long as one
can see the position (`follow.rs`). *Back* and *Next* stay where they are: a step has two lines, and what is longer is cut off there. More than 50 m away from the route, or twice as far as the position is exact, the app says so. It
never asks for another route by itself, only with *Reroute from Here*. Without a position, all but that works by hand.

## Settings

In the domain `maps`. The app has a window for all but the servers (Ctrl+,). Those are set with
`byo-settings write maps …` or the config editor:

| Key | | Without it |
|---|---|---|
| `style` | `standard`, `quiet` (only gray) or `classic` (pictures from `tiles`), also in the menu *View*, as are the next three | `standard` |
| `points` | Points of interest: `none`, `few` (stations, airports, hospitals, sights) or `all` | `few` |
| `buildings` | Whether they are on the map | `true` |
| `buildings-3d` | Whether they have walls from close | `true` |
| `labels` | The same for names | `true` |
| `vector-tiles` | Where the data of the map is: a TileJSON file, or an address with `{z}`, `{x}` and `{y}` | `https://tiles.openfreemap.org/planet` |
| `vector-tiles-credit` | Who has made it | `OpenFreeMap © OpenMapTiles © OpenStreetMap contributors` |
| `tiles` | Where the pictures of the classic map are, with `{z}`, `{x}` and `{y}` | `https://tile.openstreetmap.org/{z}/{x}/{y}.png` |
| `tiles-credit` | Who has made them. Other servers need something else here | `© OpenStreetMap contributors` |
| `tiles-max-zoom` | The highest level that it has | `19` |
| `search` | A server with Nominatim | `https://nominatim.openstreetmap.org` |
| `routes` | One with OSRM, until before the coordinates. `{mode}` is `car`, `bike` or `foot` | `https://routing.openstreetmap.de/routed-{mode}/route/v1/driving` |
| `dark-map` | `auto` (as windows are), `always` or `never`, also in the menu *View* | `auto` |
| `wheel` | `zoom` for a mouse. With `move`, it needs Ctrl or ⌘ for that, and two fingers on a touchpad move the map | `move` |
| `units` | `metric` or `imperial` | `metric` |
| `cache-size` | How much of the disk tiles may take, in MB | `500` |
| `search-allowed` | The computer that may be asked for places without a question, or `ask` | `ask` |
| `routes-allowed` | The same for directions | `ask` |

Pictures have to be PNG, JPEG or WebP with 256 pixels on each side, in the usual projection. Data has to be in the
[format of Mapbox](https://github.com/mapbox/vector-tile-spec) with the layers of [OpenMapTiles](https://openmaptiles.org/schema/),
up to level 14.

## With the hands and the keyboard

| | |
|---|---|
| Move | Drag, two fingers on a touchpad, or the arrow keys. It goes on for a bit if it was fast |
| Zoom | Two fingers apart, Ctrl or ⌘ with the wheel, a double click, `+` and `-`. What is between the fingers stays there |
| Turn and tilt | Drag with another mouse button, or with Ctrl. Two fingers that turn also turn it. Shift with the arrow keys, or the menu *View*. Only with a GPU |
| The compass, at the right below the toolbar | Drag it around to turn the map. A click brings the north back to the top, seen from above |
| *3D* and *2D* below it | Look from the side, and from above again |
| Another mouse button | *What’s Here?*, directions from, by way of and to there, and its coordinates |
| Ctrl+F, Ctrl+D, Ctrl+R, Ctrl+L | Search, favorite, directions, where I am |
| Ctrl+Shift+R, Ctrl+], Ctrl+[ | Start or end navigation, next step, previous step |
| Ctrl+C, Ctrl+Shift+C | Copy the coordinates of the chosen place, or of the middle, or a `geo:` link |
| Ctrl+B | Hide the sidebar with the list, or show it |
| Escape | Back |

The map goes up to the edges of the window, and also below the toolbar. The buttons, the scale and who made the map are in front of it. What counts as the middle is
that of the part that nothing covers: places, routes and *Current Location* are shown there. If someone hides the sidebar or changes the
size of the window, that stays so until they move the map (`motion.rs` of the library). The sidebar is next to the map, in a `navigation-view`, so people can change
how wide it is. Narrow windows have it at the bottom, in front of the map, with a grip (`panel.rs`): it can be pulled up to the toolbar, or
down to only the field for searching, and stays where it is nearest. A tap on the grip does the same in steps. On a phone, that is how it
begins, and there are no buttons for zooming.

What is between the buttons of the toolbar shows the map, but is for the window: dragging it moves the window, and a double click makes it
larger, as at the top of the sidebar. In the full screen, it moves the map. The bar for fingers and Super with dragging work as everywhere.

The map can be tilted by up to 60°. The names stay upright, further ones are smaller, and the furthest aren't there. Those of streets
go along with them. Zooming, turning and tilting are around the pointer or the middle, and what is there stays there.

## How it is drawn

All of this is in the library `byo-map` ([`libs/map`](../../libs/map/src)), which `byo-places` shows maps in other apps with. This app
is only what is around the map.

There are two ways: with the GPU, or without one. Both use the same data, colors, names and pins.

**With a GPU** (`stage.rs`, `gpu.rs`, `map.wgsl`, `handover.rs`). All but the names and pins is one picture, which a thread draws with `wgpu`.

- The ground is the pictures of tiles that are described below, but as textures, with smaller versions for what is far away. Houses are meshes (`mesh.rs`) with triangles for
  the roofs and a line for each wall. Up to 192 MB of all that are kept. The painters make one for each file with data, and the GPU gets it once. After that, moving the map
  only changes a few numbers for each tile, also while houses grow.
- Walls are lit from the north west of the map. Shadows are drawn into a picture of their own with half as many pixels, and put on the ground a bit blurred. Each pixel is the average of 4 points.
- If the map is tilted, tiles further away are of lower levels (`tiles::seen`), so there are never more than 256. The colors fade towards the horizon, which 60° never show.
- One matrix is behind all of it (`geo.rs`): for the GPU, for names and pins, and back from the pointer to the place there.
- Names, pins and the compass are sent in the same batch as the new picture, for the camera that it was drawn with. So they never move against each
  other. No other picture is started before that and the answer to `?frame`, and then it is for the newest camera. If nothing has changed, nothing is drawn.
- On Linux, the picture stays in the memory of the GPU (`dmabuf`), if the compositor uses the same one and has a modifier in common with it. Otherwise, and on a Mac, it is copied
  into shared memory. If the compositor can't read what it gets, it is copied, too, and if that doesn't help, there is no GPU any more.
- If something fails, now or later, the map goes on without a GPU, from above. The log says why.
- `BYO_MAPS_RENDERER=cpu` never uses the GPU. With `gpu`, it can also be one that is only software, such as lavapipe, which isn't used otherwise, as our own drawing is
  faster.

**Without a GPU** the map is flat, made of views, and houses with walls are drawn by the processor. This is what the rest is about, unless it says something else.

**Tiles** (`mvt.rs`, `shapes.rs`). What comes from the server are shapes: streets, water, parks, houses, and points with names. Only
what is in a row of `style.rs` is kept. A tile of ours has the data of the level above it, as with that of its own level, there would be too much on
it. So 4 of them share a file, and from level 15 on, all are made from those of level 14.

**Pictures** (`paint.rs`, `painters.rs`). Up to 4 threads draw them with `tiny-skia`, in as many pixels as the display has,
and only for whole levels. In between, they are scaled. Houses are in pictures of their own in front of the ground, so they can be hidden or
drawn again by themselves. Only the data is on the disk.
If the colors change, everything is drawn again without asking anyone.

**Style** (`style.rs`). Colors and rows with what there is, from which level on, how wide and how large: whoever wants to change
the map only has to change these. There are four sets of colors: light, dark, and both of them in gray.

**Houses with walls without a GPU** (`solid.rs`, `skyline.rs`). From zoom 15.5 on they grow out of the ground, and have their whole height at 16. One looks down on
the middle of the part of the map that nothing covers, so roofs move away from there.
Very high ones are drawn a bit lower than they are, or they would cover everything. With reduced motion, all roofs are moved up instead,
so they don't move against each other.

- All that can be seen is one picture in a [`buffer`](../../system/compositor/BUFFERS.md), in front of the ground and behind routes, pins and names. A thread draws it,
  and nothing if nothing has changed. The height of each point is kept, and the highest wins, so nothing has to be sorted. That houses at the edge of
  a tile are in both of them doesn't matter either.
- While the map moves, it has half as many pixels in each direction, and even fewer if that takes longer than 10 ms. 120 ms after that, it is drawn with all of them.
- It is 64 pixels larger than the window at each side, and moves along with the ground until the next one is there. Where it isn't enough, the flat houses are
  shown. They are always kept, also for compositors that can't read our memory, as over SSH.
- Outlines of houses that have more exact parts (`hide_3d`) are left out.

**Names** (`labels.rs`) are `text` objects in front of the pictures, so they are sharp, have the font of the desktop, and are cut off
nowhere. They are chosen for all that can be seen: the rows of `style.rs` say what is more important, and what would cover something else
is left out. At most 80 are there. They stay while the map moves, and others fade in at the edges. Streets have theirs along a straight part, if there is one that is
long enough. The names are in the language of the computer if there are any, and otherwise what people there call it.

- If a street goes up or down steeply (by more than 55°), its name has its letters below each other in scripts that can do that, as on maps of Japan and China: 明治通り
  isn't turned by 90° then. While the map is turned, it stays like that down to 40°, so that names don't change back and forth. In Mongolian script, names of places always go down,
  below their dot. In Cyrillic, Latin and so on, nothing of that happens.
- Nobody tells an app how wide a text is before it is drawn, so that is guessed, and a bit more than it needs.
- The line around them in the color of the ground is the `outline` of the view that all of them are in, as `text` has none.
- Points can be clicked, and are chosen like something that was looked for. That asks nobody.

**Views without a GPU.** Each tile is a `view` with an uploaded image, and all of a zoom level are in one view without a size.
While the map moves, the app only changes `translate-x`, `translate-y` and `scale` of that one, once per frame
(`?frame`), and the GPU does the rest.

- Until a tile is there, the next larger or smaller ones are shown in its place (`tiles.rs`). So there are no holes when zooming.
- 160 MB of pictures are kept in memory, those that were seen last. The compositor has them, not the app. The data of 40 tiles is kept in
  the app, besides that of what can be seen.
- A route is drawn as at most 500 thin, turned views (`line.rs`), with only as many corners as one can see. It is below the names.
- For a dark classic map, the pictures are turned from light to dark once when they are loaded, but keep their hue, so water stays blue.

`BYO_MAPS_PICTURES=/tmp/maps cargo test -p byo-map how_fast -- --nocapture` says how long drawing takes, and writes
some pictures there, also of houses with walls, and from the GPU if there is any.

**`curl` instead of a library.** It is on every Mac and Linux computer, has HTTP/2, knows the proxies and certificates of the
system, and gets its own process. All that it is told goes through its stdin, and settings of the user (`~/.curlrc`) don't count.

## Data in the repository

`libs/map/tests/14-7327-4429.pbf.gz` is a tile with the village Vík in Iceland, for the tests. It isn't in the program. It is
© OpenStreetMap contributors, under the [Open Database License](https://opendatacommons.org/licenses/odbl/1-0/), from
OpenFreeMap, with the schema © [OpenMapTiles](https://openmaptiles.org/).

## What there isn't

Roofs that aren't flat, shadows on other houses, trees and hills, house numbers, public transport, traffic, a
voice that says where to go, opening hours, maps without a network, changing the map, and suggestions while typing.
