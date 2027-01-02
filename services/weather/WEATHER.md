# The weather

`byo-weather` knows what the weather will be like at the places that people have added, for everyone who shows it: the
[app Weather](../../apps/forecast) and the panel. It is the only one that asks others about that.

## What is sent to whom

| What | To whom | When |
|---|---|---|
| Where a place is, cut off to two decimals (about a kilometer) | `api.met.no`, of the Norwegian Meteorological Institute | while someone looks at it, in the app or the menu bar, and never before the last answer has expired |
| What someone looks for, and the languages they read | `nominatim.openstreetmap.org`, of the OpenStreetMap Foundation, or the `search` server in the settings | once they press Enter, never while they type |

Both also see the address of the computer on the network, as every server does, and `byo-weather/<version>
github.com/byo-os/byo-os`, as both want programs to say what they are. There is nothing about the person or the computer in it.

- **Nothing is sent before someone has agreed**, to each of the two by itself. The app asks, and `byo-weather` checks it. The
  answer is only for the server that was named in the question: with another one in the settings, it is asked again. Settings can
  undo it.
- **Nobody looks up where the user is.** There are only places that they have added.
- The names of places aren't sent with a forecast.
- `At` in `place.rs` is the only type for coordinates, and can't have more than two decimals.
- A server can only send us on to itself, or to others of `met.no`. Everything goes over HTTPS.

Requests are made with the program `curl`, which gets the address over stdin, so others don't see it in the list of processes.

## The terms of MET Norway

Forecasts are from [Locationforecast 2.0](https://api.met.no/weatherapi/locationforecast/2.0/documentation) (`complete`). This is
how its [terms](https://api.met.no/doc/TermsOfService) are met. Whoever ships BYO/OS has to read them, and agree:

| They want | Here |
|---|---|
| a `User-Agent` that says who it is, with a way to get in touch | the address of our code, in `web.rs`. That has to exist |
| coordinates with at most 4 decimals | 2 |
| nothing is asked again before `Expires`, and then with `If-Modified-Since` | `cache.rs`, also after a restart, or if this ends before the answer is there |
| not every time it could be, but as often as there is something new | at least 30 minutes in the north, and 3 hours elsewhere |
| no `HEAD` before `GET` | there is only `GET` |
| not all at the same time | up to 10 minutes later, by chance |
| nothing without anybody who looks | only for places of `weather-viewer` objects, and not with a `lock` |
| slower after `429` and errors | 30 minutes after `429` and 10 after errors, twice as long each time, up to 6 hours, or what `Retry-After` says |
| `203` is noticed, as the version will end | it is in the log |
| gzip, and redirects | yes |
| credit, a link to the license ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), and that it was changed | below each forecast in the app. The card of the panel has the credit |
| not the name or the logo of Yr | they are nowhere |

What can't be met by a program alone:

- Not more than 20 requests per second, *for all users together*, without an agreement. With very many users, somebody has to ask
  them, or run a server in between, which would also hide the addresses of people. They recommend one for apps.
- We don't know how high places are, so `altitude` isn't sent. Temperatures in the mountains can be off by some degrees.

Another service would be another `Provider` in `provider.rs`. Whoever adds one has to say here how its terms are met.

## Who shows it

```
+weather weather:all version=7 state=ok place=place-1 label="Lisboa" temperature=18 temperature-unit="°C"
  icon="sf:cloud.sun.fill fd:weather-few-clouds" text="Partly cloudy" credit="Weather data from MET Norway" …
+weather-place weather:place-1 label="Lisboa" detail="Portugal" order=0 chosen temperature=18 icon=… text=…
```

`weather` is about the place that is `chosen`, which the menu bar shows. The `version` changes whenever an answer to `?forecast`
would, also when another hour begins. It also has `provider`, `credit`, `credit-url`, `license` and `license-url`, which have to be
shown with the weather, `forecast-host` and `search-host`, and the flags `forecast-allowed` and `search-allowed`.

Whoever shows the weather says so. Forecasts are only kept up to date for these places, or for the one that is chosen:

```
+weather-viewer viewer place=place-1
+weather-viewer other lat=59.91 lon=10.75 label=Oslo
```

The second is for a place that isn't among those that people have added, such as the one of a widget. `?forecast` takes the same. Its forecast is forgotten when
nobody has asked for it for two days.

| Request to `weather:all` | |
|---|---|
| `?forecast` | all about a `place`, one with `lat`, `lon` and `label`, or the one that is chosen, see below |
| `?refresh` | the same. If nobody could be reached before, it is tried again now. Otherwise the server has said when it can be asked |
| `?find-place` | places for a `text`: `count`, and `labels`, `details`, `lats`, `lons` and `countries` with a line for each. `error=not-allowed` if nobody has agreed |
| `?add-place` | with `label`, `detail`, `lat`, `lon` and `country` from there. The answer has the `id` |
| `?remove-place` | the one with an `id` |
| `?arrange` | have them in the order of `ids`, one per line |
| `?undo`, `?redo` | the last change to places |
| `?allow` | someone has agreed: `what` is `forecast` or `search`, and `host` the server that was named |

`.set weather:place-1` changes the `label` or the `zone` of a place, or with `chosen`, has the menu bar show it.

The answer to `?forecast` has all in the units that people want. `byo_kit::weather` reads it.

| Prop | Meaning |
|---|---|
| `state` | `ok`, `old` (there was `trouble`, and this is what is left), `loading`, `trouble` (there is nothing) or `not-allowed` |
| `trouble` | `offline`, `busy`, `refused` or `broken` |
| `checked`, `next` | when the server has said this, and when it can be asked again, on the clock here |
| `zone`, `other-time` | the time zone of the place, if it is known, and whether clocks there show something else than here |
| `temperature`, `feels`, `icon`, `text` | now |
| `wind`, `gust`, `wind-from`, `humidity`, `pressure`, `uv`, `rain`, `chance` | now, if known. Rain is for the next hour, or the next six |
| `hours`, and `hour-` with `temperatures`, `icons`, `texts`, `rains` | from now on, with a line for each. After two or three days, there are only every six hours |
| `days`, and `day-` with `lows`, `highs`, `icons`, `texts`, `rains`, `winds`, then `sunrises` and `sunsets` | the same for days. Of today, only what is left counts. `up` or `down` if the sun doesn't set or rise |
| `temperature-unit`, `wind-unit`, `rain-unit` | |

When the sun rises is computed here. Only programs with the [profile](../../system/orchestrator/FIREWALL.md) `weather` get any of this, as
it says which places matter to someone.

## Time zones

Times are those of the place. Nobody is asked which zone that is: `zones.rs` looks at `zone.tab`, a list with one point for each zone. If
there is one of the same country nearby, and all others of it with another time are at least four times as far away, that is
it. Without a country, as for a place of a widget, those of all countries count. Otherwise times are those of this computer, and the app says so. `.set` can say which one it is.

## Settings

In the domain `weather`:

| Key | Default | Meaning |
|---|---|---|
| `temperature` | `auto` | `c`, `f`, or what is usual in the country of `LC_MEASUREMENT` |
| `wind` | `auto` | `kmh`, `mph`, `ms`, `kn`, or what is usual there |
| `provider` | `met-norway` | who the forecasts are from |
| `search` | `https://nominatim.openstreetmap.org` | the Nominatim server that finds places |
| `forecast-allowed`, `search-allowed` | `ask` | the name of the server that may be asked |

The menu bar shows it once there is a place, unless `tray-icons` in the domain `panel` has `weather=hide`. Then nobody is asked for it.

## Files

- `~/.local/share/byo-os/weather/places.json`: the places
- `~/.cache/byo-os/weather/`: the last forecast for each, and when it can be asked for again. If a place is removed, its file goes once
  that time is over, as adding it again would ask too early otherwise.
