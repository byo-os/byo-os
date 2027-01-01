# Calendars

`byo-calendar` knows what is in calendars, for everyone who shows them, such as the
[Calendar app](../../apps/agenda) and the panel. It shows reminders as
[notifications](../DESKTOP.md#notifications). It also has lists of [what is to be done](#what-is-to-be-done), for the
[Reminders app](../../apps/reminders).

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
| `?remove` | Delete the one with an `id`. If the same one is in several calendars, `from` says which of them is meant, also for `?event` and `?put` |
| `?import` | Copy what is in the file `path` into a `calendar`. Events that are there already are replaced |
| `?create` | A new calendar, with a `label` |
| `?undo`, `?redo` | The last change to events, whoever has made it |

`scope` says which are meant if it repeats: `one`, `following` for this and all after it, or `all`. If it fails, the answer
has an `error` for people.

`.set calendar:in-work label="Office" color="#34a853" hidden=true` changes a calendar.

Ordinary apps can't do any of that, as it says where someone is and with whom. The
[profile](../../system/orchestrator/FIREWALL.md) `calendar` allows it.

## What is to be done

```
+reminder-list todo-shop label="Shop" color="#34a853" icon="sf:cart" order=1 path="/home/ana/.calendars/shop"
?reminders 0 calendar:all
.reminders 0 count=2 ids="m1\nm2" lists="todo-shop\ntodo-shop" titles="Milk\nOats" notes="\n" dues="2026-12-24T17:00\n"
  priorities="high\n" flags="yes\n" tags="kitchen,cheap\n" parents="\nm1" repeats="FREQ=WEEKLY\n" done="\n"
```

There is a `reminder-list` for each. The `version` of `calendars` changes for these, too. The answer has a line for each
reminder, in the order that people have put them in. `dues` are days or times, as in events, and empty if it doesn't matter
when. `parents` say which one it is a part of. `priorities` are `high`, `medium`, `low` or nothing. With the flag
`completed`, those that are done are there as well, and `done` says when that was, or `yes` if nobody knows. `list` and `text`
are for fewer of them.

| Request | |
|---|---|
| `?reminder` | all about the one with an `id`: also all of its `notes`, `url`, and `remind`, in minutes before it is due |
| `?put-reminder` | Without an `id`, a new one with `title`, `notes`, `url`, `due`, `repeat`, `remind`, `priority`, `flagged` (`true` or `false`), `tags` (with commas), `parent` and `list`. With one, it changes only what is mentioned. The answer has the `id` |
| `?complete` | The one with this `id`, or several `ids`, one per line, is done, or with `done=false` it isn't |
| `?remove-reminder` | Delete one, or several `ids` |
| `?arrange` | Have these `ids` be in this order. Only as many as necessary are changed |
| `?create-list`, `?remove-list` | One with a `label`, and `list` with everything in it |
| `?import-reminders` | Copy what is in the file `path` into a `list` |
| `?undo of=reminders`, `?redo of=reminders` | The last change to reminders. Those to events are separate |

`.set calendar:todo-shop label="Food" color="#e5484d" icon="sf:leaf" order=2` changes a list.

- Without a `list`, a new one is in that of its `parent`, or else in the first one. If there is none, there is one afterwards.
- What is a part of something is completed, deleted and moved with it.
- If one that repeats is completed, it goes on to its next time that isn't over yet, and a copy that is done stays behind. Its
  parts are to be done again.
- On a whole day, `remind=-540` is at 9 in the morning.

At the time of `remind`, there is a notification with "Complete" and "Snooze 1 Hour". A click on it opens `byo-reminders:<id>`.
Those that nobody has answered, and those from up to a week ago while the computer was off, are shown after a restart. Which
ones that are is in `~/.local/share/byo-os/calendar/reminded`.

How many are due, or were due before, is the [badge](../apps/APPS.md#badges) of `byo-reminders`, also while it is closed. Those for a whole
day count from its beginning.

The profile `calendar` is for this, too.

## Settings

Those of the domain `calendar`, which `byo-agenda` shows with Ctrl+,:

| Key | Default | |
|---|---|---|
| `view` | `month` | what it begins with, also `week` or `day` |
| `week-starts-on` | `auto` | `monday`, `saturday` or `sunday`, also for the calendar of the menu bar. `auto` is what is usual in the language |
| `length` | `60` | how many minutes new events take |
| `remind` | `10` | how many minutes before new events there is a reminder, or `none` |
| `last-used` | | the calendar that was chosen last, for new events |

And `reminders`, of `byo-reminders`:

| Key | Default | |
|---|---|---|
| `start` | `today` | what it begins with, also `scheduled`, `all` or `flagged` |
| `completed` | `false` | whether what is done is shown |
| `sort` | `manual` | also `due`, `priority` or `title` |
| `list` | | the list for new ones if none is open, by its ID. Without one, it is the first |
| `remind-at` | `-540` | when there is a reminder of what has a day but no time, in minutes before that day begins, or `none` |

## Files

Calendars are in `~/.calendars` if that exists, and otherwise in `~/.local/share/calendars`. Each is a folder with
an iCalendar file per event, its name in `displayname`, and its color in `color`. That is what
[vdirsyncer](https://vdirsyncer.pimutils.org) and khal use as well, so vdirsyncer can synchronize them with CalDAV
servers such as Nextcloud, Fastmail or iCloud, and we have to know nothing about that. Folders can be in another one
for each account. An `.ics` file next to them is a calendar, too, with all of its events in it.

A list of reminders is a folder of the same kind, with a `VTODO` in each file, as Nextcloud, Tasks.org and Apple have
them. One that has events and reminders is a calendar and a list. What others don't know is in `symbol`, the icon, and in
`.reminders`, which says that an empty folder isn't a calendar. `order` is where it is among the lists. In the reminders
themselves, the order is `X-APPLE-SORT-ORDER`, which most know, and `X-BYO-FLAGGED` is only for us, as there is no name for
that which others use. `RELATED-TO` says what something is a part of. Deleting a list only deletes its folder: if it is
synchronized with a server, it has to be deleted there as well.

Files are written so that everything that we don't know stays as it was. What doesn't work:
rules that repeat every hour or more often are taken as if it was only once, and nobody is
invited: `ATTENDEE` is kept, but no mails are sent.
