# Calendars

`byo-calendar` knows what is in calendars, for everyone who shows them, such as the
[Calendar app](../../apps/agenda) and the panel. It shows reminders as
[notifications](../DESKTOP.md#notifications).

```
+calendar in-work label="Work" color="#3478f6" order=0 path="/home/ana/.calendars/work"
+calendars all version=12
```

There is a `calendar` for each, with `hidden` if it isn't to be seen, and `read-only`. The `version` of
`calendars` changes whenever something in them does. Whoever shows events asks for them again then:

```
?events 0 calendar:all from="2026-12-01" to="2027-01-01"
.events 0 count=2 ids="a1\nb2" at="\n20261224T180000" calendars="in-work\nin-work"
  titles="Trip\nDinner" places="\nAt Ana’s"
  starts="2026-12-20\n2026-12-24T18:00" ends="2026-12-23\n2026-12-24T21:00"
```

Each value has a line per event, sorted by when they start. Times are those of the clock here, without
seconds. Whole days have no time, and `ends` is the day after the last one. What repeats is there as often
as it is in that range, and `at` says which one it is. With `text`, only those that have it in their title,
place or notes are there, and `from` and `to` are a year ago and in a year without being said. `limit` is for
how many there are at most.

| Request | |
|---|---|
| `?event` | all about the one with an `id` and `at`: also `notes`, `url`, `repeat` (as an `RRULE`), `zone`, and `remind`, which are minutes before it starts, with spaces between them |
| `?put` | Without an `id`, a new one with `title`, `start`, `end`, `calendar`, and the same others. With one, it changes only what is mentioned. The answer has the `id` |
| `?remove` | Delete the one with an `id` |
| `?import` | Copy what is in the file `path` into a `calendar`. Events that are there already are replaced |
| `?create` | A new calendar, with a `label` |
| `?undo`, `?redo` | The last change to events, whoever has made it |

`scope` says which are meant if it repeats: `one`, `following` for this and all after it, or `all`. If it fails, the answer
has an `error` for people.

`.set calendar:in-work label="Office" color="#34a853" hidden=true` changes a calendar.

Ordinary apps can't do any of that, as it says where someone is and with whom. The
[profile](../../system/orchestrator/FIREWALL.md) `calendar` allows it.

## Files

Calendars are in `~/.calendars` if that exists, and otherwise in `~/.local/share/calendars`. Each is a folder with
an iCalendar file per event, its name in `displayname`, and its color in `color`. That is what
[vdirsyncer](https://vdirsyncer.pimutils.org) and khal use as well, so vdirsyncer can synchronize them with CalDAV
servers such as Nextcloud, Fastmail or iCloud, and we have to know nothing about that. Folders can be in another one
for each account. An `.ics` file next to them is a calendar, too, with all of its events in it.

Files are written so that everything that we don't know stays as it was. What doesn't work:
rules that repeat every hour or more often are taken as if it was only once, and nobody is
invited: `ATTENDEE` is kept, but no mails are sent.
