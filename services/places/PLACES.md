# Maps and places

`byo-places` has maps for the windows of apps, and a panel with which people choose a place. The map is the one of
[Maps](../../apps/maps/MAPS.md), from the library [`byo-map`](../../libs/map), with the same cache and the same settings.

## A map

```
+view body class="w-full h-full flex-col" {
  +map-view map latitude=38.71 longitude=-9.14 zoom=12 controls="zoom compass locate" class="w-full h-80" {
    +map-pin home latitude=38.71 longitude=-9.14 label=Home icon="sf:house fd:user-home" color=red
    +map-line way points="38.71,-9.14 38.72,-9.15" dashed
    +map-area near latitude=38.71 longitude=-9.14 radius=500
    +map-item card latitude=38.72 longitude=-9.15 anchor=bottom { +view … }
  }
}
!move 0 map latitude=38.712000 longitude=-9.139000 zoom=12.400 heading=0.0 tilt=0.0
```

| Prop | |
|---|---|
| `latitude`, `longitude`, `zoom` | What is in the middle, in degrees, and how close. All of the world is 0, a town 12 and a street 16 |
| `heading`, `tilt` | The direction at the top, where 90 is the east, and how far the map leans back, from 0 to 60. Both need a GPU |
| `default-latitude` and so on | The same, but only at first |
| `class`, `label` | How large it is and so on, and what screen readers call it |
| `controls` | Which there are, of `zoom`, `compass`, `tilt`, `locate` and `scale`. Without it, none |
| `can-scroll`, `can-zoom`, `can-rotate`, `can-tilt` | `false` turns that off for fingers, mouse and keys. What is around the map gets those events then, so a page with a map in it scrolls |
| `look` | `standard`, `quiet` or `classic`. The last one has pictures of the OpenStreetMap Foundation, which nothing below changes |
| `scheme` | `light` or `dark`. Without it, as everything else |
| `buildings` | `flat`, `3d` or `none`. `3d` shows how high they are from close up |
| `points` | Stations, museums and so on: `none`, `few` or `all`. `few` without it |
| `labels` | `false` for a map without names of places, streets and waters. What `points` shows keeps its own |
| `hide` | What isn't drawn, of `place-names`, `street-names`, `water-names`, `park-names`, `road-numbers`, `roads`, `paths`, `rails`, `ferries`, `airports`, `borders`, `water` and `green` |
| `colors` | Other colors, such as `"water=#aaccee land=#ffffff"`, for `land`, `water`, `green`, `streets`, `roads`, `buildings`, `borders` and `text` |

If nothing says what should be seen, it is all that is on the map. An app that says `latitude` again with the same number doesn't move a
map that people have moved. Only what is different from the last time counts.

Who made the map is always written in its corner, as the licenses want it, and can be pressed. Apps must not put anything on top of
that.

Colors are `accent`, `red`, `orange`, `yellow`, `green`, `teal`, `blue`, `purple`, `pink`, `brown`, `gray`, `black` or a number such as `#ff8800`.
Those with a name are a bit different on a dark map.

| Event, message | |
|---|---|
| `!move` | The map rests somewhere else, with `latitude`, `longitude`, `zoom`, `heading` and `tilt`. With `private`, the first two are missing, see [below](#what-is-sent-to-whom) |
| `!click` | with `latitude`, `longitude`, where that is in the map (`x`, `y`) and on the screen (`client-x`, `client-y`), the `button` (2 for the right one, or a finger that stays), and a `name` if the map has a station or so there |
| `.show-place map latitude= longitude=` | Goes there, also with `zoom`, `heading` and `tilt` |
| `.fit map points="…" padding=40` | Shows all of these, with so much space around them. Without `points`, all that is on the map |
| `.focus map` | |

It glides there, unless people want less motion.

Arrow keys move the map, `+` and `-` zoom, and with ⇧ the arrow keys turn it. Enter is a click in the middle.

### What is on it

These only count directly in a `map-view`.

| Type | |
|---|---|
| `map-pin` | with `latitude`, `longitude`, `label`, `icon` ([a name](../icons/ICONS.md)), `color`, and the flags `selected`, `draggable` and `disabled` |
| `map-line` | with `points`, pairs of latitude and longitude with spaces between them, `color`, `width` (4 without it) and `dashed` |
| `map-area` | with `points`, or a circle around `latitude` and `longitude` with a `radius` in meters. `opacity` is that of what is in it (0.2 without it), and `color`, `width` and `dashed` are about its edge |
| `map-item` | Any views at `latitude` and `longitude`. `anchor` says which part of them is there: `center`, `top`, `bottom`, `left`, `right`, or two of those, such as `bottom-left` |

A pin that someone presses is selected, and the others aren't any more: `!select 0 home`. If one is moved, there is
`!change 0 home latitude= longitude=`. With the focus, Enter selects it, and arrow keys move it if it is `draggable`.

What is in a `map-item` gets its events as always. What it doesn't handle is for the map, so one can also take hold of the map there.

## Choosing a place

```
+location-well where label="Location" latitude=38.7077 longitude=-9.1366 name="Lisboa" radius=500
!change 0 where latitude=38.707800 longitude=-9.136600 name=Lisboa address=Portugal radius=500

+location-dialog pick parent=w title="Where was this?" modal
!select 0 pick latitude=… longitude=… name=… address=…
!close 0 pick
```

| Type | |
|---|---|
| `location-well` | A control with the name of a place. A click on it opens the panel. With `variant=bubble`, it is for toolbars, and with `solid` for those on top of pictures |
| `location-dialog` | The panel, for apps that open it from a menu or a button of their own |

Both have a field to search, a list of places, a map with a pin that one can move, and what was chosen. The list has the current location,
favorites of Maps, and what was chosen or looked for last. Coordinates and `geo:` links can be typed, too.

Each app has one panel, as with [colors](../pickers/PICKERS.md#the-panel). It stays open while people work in the app. Another well that is
clicked takes it over, and another click on the same one closes it. If a `location-dialog` loses it, or someone closes it, there is `!close`,
and the app destroys the object.

| Prop | |
|---|---|
| `latitude`, `longitude`, `name`, `address` | What is chosen. If the app says nothing new, what people choose stays |
| `radius` | in meters. Only with it, people can also choose how far around the place something counts |
| `label`, `placeholder`, `disabled`, `class` | of a `location-well`. `label` is the title of the panel, too |
| `title`, `parent` | of a `location-dialog`. Without a `parent`, it is the window of the app that was used last |
| `modal` | A flag for a `location-dialog`: it is a sheet of the `parent` with the buttons “Choose” and “Cancel”. Only `!select` counts then. It has to be there from the beginning |

`!input` comes while someone moves the slider for the radius, `!change` with everything else. They have `latitude` and `longitude`, `name` and
`address`, which are empty if nobody knows them, and `radius` if there is one.

`.open` and `.focus` are for a `location-well`.

## What is sent to whom

| What | To whom | When |
|---|---|---|
| Which parts of the map are looked at, and how close | OpenFreeMap, or the OpenStreetMap Foundation with `classic` | While a map can be seen, and if they aren't in the cache |
| What was typed, and in whole degrees what the map shows | the server for searching (Nominatim) | After Enter, if someone has agreed to this server |
| The exact place that was chosen | the same server | After “Find Address”, in the same way |
| Where the computer is | nobody | GeoClue is asked if someone presses “Current Location” |

- A map that can't be seen gets and draws nothing: all begins with the answer to `?frame`, which doesn't come before that.
- People agree here or in Maps, for both. It is the key `search-allowed` in the domain `maps`, with the name of the server. Another server is asked about again.
- Apps don't get to know where the computer is from a map. The dot is drawn here, and while it can be seen, `!move` has `private` instead of a place. Where
  someone clicks is told, as that is their choice. In the panel, the button on the map only shows the dot. An app hears of it if someone takes “Current
  Location” in the list.
- Apps also don't hear what was typed, what was found, or what is in the list. They only get what was chosen.
- What was chosen is in `$XDG_DATA_HOME/byo-os/places`, the last 30 places. The favorites of Maps are only read.

## How it is made

Each map has an `Ids` of its own, such as `m3-`, and a `View` (`view.rs`) with the engine, the gestures and the buttons. Pins are called `k`, and wells, sheets
and panels `l`, all with a number. The map of a panel is among those of apps (`maps.rs`), with the key `@` and the number of the panel, and its pin is one
like those of apps, so there is only one way for everything.

All maps share the threads that load and draw, one GPU, and the memory that Maps has for one. Without a GPU, maps are flat and can't be turned, as in Maps.
`BYO_MAPS_RENDERER` counts here, too.
