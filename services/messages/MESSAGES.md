# Messages

`byo-messages` keeps conversations with people and shared groups, and brings what someone writes to all devices of everyone in them. The app is
`byo-chat`, see [`apps/chat`](../../apps/chat/HELP.md). Who people are, which devices they have and how to reach those is up to `byo-devices`, see “Messages” in
[`CONNECTED.md`](../devices/CONNECTED.md). It also has all keys, encrypts everything, and says for sure who has sent something. This has none.

Only programs with the profile `chat` may see conversations or ask for anything, see [`FIREWALL.md`](../../system/orchestrator/FIREWALL.md).

## Objects

```
+messages all version=1735430400000 unread=3
+conversation p-aana… title=Ana kind=person person=aana… members=aana… names=Ana unread=3 version=… time=1735430400 last="Lunch?" last-by=Ana
```

There is a `conversation` for each person and group that one can write with, and for those that have messages from before. `unread` of `messages` is without
those that are muted.

| Prop | Meaning |
|---|---|
| `title`, `kind`, `person` or `group` | `kind` is `person` or `group`. The others are the IDs of `linked-person` and `linked-group` |
| `members`, `names` | All others in it, with one on each line |
| `unread` | How many messages of others nobody has read on any own device |
| `time`, `last`, `last-by`, `last-own` | The last message, in one line, and who has written it |
| `writing` | The names of those who are writing right now |
| `muted`, `pinned` | Only for this device |
| `closed` | One can’t write there any more, as someone has left or is blocked |
| `empty` | It has no messages yet |
| `version` | If this changes, ask for the messages again |

## Requests

All go to `messages:all`. If something doesn’t work, the answer has an `error` for people. Those without an answer can also be messages, such as
`.look messages:all conversation=…`.

| Request | Props | Answer |
|---|---|---|
| `?messages` | `conversation`, and `limit` for the newest ones, `before=<message>` for older ones, or `from=<message>` for all since that one | `messages`, `more` if there are older ones, `unread` and `first-unread` |
| `?find` | `text`, `conversation`, `limit` | `messages`, the newest first. All words have to be in a message, and can be the beginning of a word |
| `?files` | `conversation` | `messages` with files |
| `?write` | `conversation`, `text`, `paths` with one on each line, `reply=<message>` | `message` |
| `?edit`, `?delete` | `message`, `text` | |
| `?react` | `message`, `with`, `on=false` to take it back | |
| `?retry` | `message` | |
| `?save` | `message`, `file=<number>` | Gets a file that was offered |
| `?mark-read` | `conversation`, `message`, or else all | |
| `?mute`, `?pin` | `conversation`, `on` | |
| `?look` | `conversation` that is open in a window with the focus, or nothing | There are no notifications for that one. Say it again every 30 seconds, as it only counts for a minute |
| `?writing` | `conversation` | Tells the others that someone is writing. Say it while they do |

`messages` is JSON, as a message has too much in it for props:

```json
{"id": "dabc…-1735430400000", "conversation": "p-aana…", "time": 1735430400, "text": "Lunch?", "by": "aana…", "name": "Ana",
 "reply": {"id": "…", "name": "Ben", "own": false, "text": "…"}, "edited": true,
 "files": [{"name": "menu.pdf", "size": 12000, "kind": "application/pdf", "path": "…", "state": "active", "done": 5000}],
 "reactions": [{"with": "👍", "names": ["Ben"], "own": true}]}
```

One’s own have `own`, `state`, `read-by`, and `for` with the names of those that it waits for. What isn’t there is left out. Of a message that was
deleted, only `gone` is left. The text is what someone else has written, so programs have to write it with the quoting of the protocol, like any other value.

| `state` | Meaning |
|---|---|
| `waiting` | Somebody’s devices haven’t got it yet, nor their mailbox |
| `sent` | It is in the mailbox for somebody |
| `delivered` | It is on at least one device of everybody |
| `read` | Everybody has read it |
| `failed` | Somebody won’t get it, for the `reason` |

It is missing for messages that were written on another own device, as only that one knows, except once others have read them.

## Settings

In the domain `chat`: `receipts` and `writing` (whether others are told, and one is told), `notify`, and `download` for pictures up to 20 MB, which come by
themselves then.

How many messages are unread, without those of muted conversations, is the [badge](../apps/APPS.md#badges) of `byo-chat`, also while it is
closed. That is in Settings > Notifications, as for all apps.

## How it works

**Events.** Everything is an event that never changes: a text, an edit, a deletion or a reaction. Its ID is the device and a number, which is never lower than
the time in milliseconds, so that a device that was restored from a backup doesn’t use one twice. If that happens anyway, everyone keeps the first one,
and the sender learns of it. What a message looks like follows from all events about it, so it doesn’t matter in which order they arrive. Edits and deletions
only count from the person who wrote the message, reactions from anyone.

**Order** (`order.rs`). Each event names up to 16 of the newest ones that its device knew, and is after all of them. Its time only decides between those that were
written without knowing of each other. If an event says that it is more than 10 minutes older than one that it comes after, one of the two clocks is wrong: that of the
device that contradicts more others, or else the one that is ahead. The times of that device don’t count in this conversation then, and its messages go right after those
that it knew. All of this only depends on which events there are, so all devices that have the same ones show the same order. The time that people see is never later
than when a message arrived.

**Groups.** A message goes to those who are in the group at that moment, and later events about it only to those of them who are still there. So whoever joins sees
only what comes after that. Whoever leaves gets nothing any more, also not what still waited for them. If someone writes in a group that a device doesn’t know them
in yet, it says `later`, and they try again. Letters like this are held for 7 days, up to 200 for each person.

**Sending** (`door.rs`). There is a copy for each device of everyone, and for each other own device, which stays in the outbox until that device has confirmed
it. If the device is there, it goes over a stream of the service `chat`, otherwise as a letter to its mailbox, with `?post` of
`byo-devices`. There it is a `mail-item` until it was read. Whoever gets a letter confirms it, too. When a device comes
back before that, it gets the message again directly, which does no harm, as everyone knows events by their IDs. A device that was reported as lost gets nothing, not even letters, until it is found. After 30 days, a copy has failed.

**Own devices** also ask each other for everything that is new since the last time, 200 events at once, and go on where they were cut off. This is how a new
device gets what was there before. It is only for own devices that someone has confirmed.

What devices say to each other is JSON (`wire.rs`):

```
→ {"events": […], "read": [{"in": {"group": "g…"}, "to": "<message>"}], "got": ["<message>"], "writing": {"with": "a…"}, "history": {"epoch": "…", "after": 200}}
← {"taken": ["<message>"], "refused": [["<message>", "later"]], "highest": 1735430400000, "history": {…}}
```

**Limits.** A text can have 64 KB, a message 20 files, and a packet 200 events. From each device, 5000 events are taken on a day. Of the reactions of one person to a
message, 20 are shown. Characters that nobody sees or that turn the direction of text around are removed.

**Files** go through `byo-transfer`, one transfer for each, with `?send-for … for=<message>/<number>`. Only the device that wrote a message can send files for it. Where they
are is only known on each device itself. A deleted message leaves files that were saved where they are.

**Storage.** `messages.db` (SQLite) is in `~/.local/share/byo-os/messages`, which only this person can read. It isn’t encrypted by itself. What was deleted is
overwritten in it.

## What it doesn’t do

- Nobody can be made to delete something. `?delete` asks the others’ devices to, which ours do.
- Muted and pinned conversations aren’t the same on all devices.
- A whole conversation can’t be deleted yet, as another own device would bring it back.
- Notifications have no field for an answer, as `notification` has none.
