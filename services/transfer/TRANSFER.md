# Sending files

`byo-transfer` sends files, texts and links to [connected devices](../devices/CONNECTED.md) and receives them, over connections of
`byo-devices`. For everyone else, there are [links](#with-a-link) for any browser, [devices nearby](#anyone-nearby) and [LocalSend](#localsend). Folders that stay shared or synchronized are something else, see
[`FOLDERS.md`](../folders/FOLDERS.md).

## Objects

`transfer <id>` for each one, from the moment that someone sends it until a week after it is over:

| Prop | Meaning |
|---|---|
| `direction` | `out` or `in` |
| `name` | What it is, for people: `“Plan.pdf”`, `3 items`, `a link` |
| `peer`, `device`, `person` | The name of the other side, and the IDs of its `linked-device` and `linked-person` |
| `state` | `preparing`, `asks` (someone here has to accept it), `active`, `waiting`, `paused`, `done`, `refused`, `cancelled`, `failed` |
| `text` | What it waits for or why it has failed, in a sentence |
| `items`, `done`, `total`, `left-out` | How many files and folders, how many bytes, and how many files couldn't be read |
| `digits` | With a stranger nearby: what both sides have to show |
| `for` | What it belongs to, if a program has sent it with `?send-for` |
| `path` | With `for`: where it is once it has arrived, one in each line |

Whatever takes longer than a second also has a `task` that can be paused and cancelled. What has arrived has a `notification`.

`web-link link-<id>` for each link: `name`, `kind` (`send` or `ask`), `state` (`preparing`, `waiting`, `ready`, `failed`), `text`, `until`, `got` (how many files have come) and the flag `near`, if it
only works in this network. The address isn't in there, as whoever has it has the files.

`localsend-device localsend-<id>` for each device with LocalSend that was found: `name`, `kind` (`phone`, `computer`, `server`) and the flag `unencrypted`.

## Requests

To `transfer:files`:

- `?send to= paths= text= url= note=` → `transfer=<id>`, or `error=` with a `text` for people. `to` is `device:<id>`, `person:<id>` or the name of a
  `linked-device` or `linked-person`. `paths` are absolute, one in each line. For a person, it goes to whichever of their devices is online first.
  There can be up to 500 in `to`, one in each line. The answer has a transfer for each then, in lines as well. A stranger nearby is `nearby-device near-<key>`,
  and a device with LocalSend is `transfer:localsend-<id>`, which has no `transfer`, only a `task`.
- `.send` with the same props, if nobody waits for the answer
- `.pause`, `.resume` and `.cancel` with `transfer=<id>`
- `?web-link paths= text=` makes a link, and `?web-link ask` one for files to be sent here. `.web-link` is the same without an answer. A window shows how far it is, and then the link and its
  QR code. `.show-link`, `.copy-link` and `.stop-link` have `link=transfer:link-<id>`.
- `.find-nearby` looks for devices with LocalSend, for 2 minutes
- `?send-for` is `?send` for a program that shows transfers itself, such as Messages. `for` (up to 200 of `A-Z a-z 0-9 - _ . / :`) goes along to the other device. With `quiet`, there is no task or
  notification here. On the other side, there is never a question for one with `for`, nor a task or notification, and it is never accepted by itself: it waits until the same
  program there says `.accept transfer=<id>` (or asks `?accept`, to hear whether that was possible), which isn't possible for any other transfer. Limits, names and folders are the same.

Nobody tells a program who has asked it for something, so only the [firewall](../../system/orchestrator/FIREWALL.md) can say who may do `send-for` and `accept`: Messages, and nobody else.
A plain `?send` ignores `for` and `quiet`.

Besides that, nothing accepts a transfer but the question that people see, which has `only-people`. Whoever may `?send` can get any file of this person to
others, so only programs that people choose files in may (`share`, `files`).

## Settings

In the domain `transfer`: `folder` is where files go (Downloads by default). Who can send without being asked for is in Devices, as the grant
`send`. “Always accept from Ana” in the question sets it. `link-days` (7) and `link-uses` (20) are how long links last and how often they work, and `localsend` (off) is whether devices with LocalSend
can send something here.

## How it works

Each transfer is an environment of its own, and nothing is shared between them. There is an ID, the right to send exactly these items from exactly this
device, a folder `.byo-incoming-<key>` where they will be, and a journal. When it is done, the files are moved out of that folder and the rest
is deleted. If it is cancelled, refused or older than 7 days, all of it is.

- An **offer** says what comes, with a list of names and sizes. It is a stream of the feature `send`, and stays open until all is over. The files
  are in up to four other streams, so that the offer is never stuck behind them.
- Files are sent in **chunks** of 1 MiB, each with its BLAKE3 hash. The receiver writes in the journal which it has, but only after they are on the disk, so after
  a crash of either side it only asks for the rest. Small files come one after the other in the same stream, without waiting for each other.
- The receiver answers each chunk, and only those that have arrived count as done. No more is sent ahead than arrives in a second or two (`flight.rs`), as whatever is
  on its way is lost if the connection is cut. The other streams are only used if one isn't enough for that.
- If a file changes while it is sent, only the chunks that are different come again. After three times, it is left out, and both sides hear of that.
- Nothing gets its name before it is complete. Nothing is replaced: `Plan.pdf` becomes `Plan 2.pdf`.
- It is tried again after 0, 1, 2, 5, 15 and 60 seconds, and at once if the device comes back. More than 50 MB don't go over a metered network
  before someone agrees to it.

## With a link

*Send with a Link…* and *Ask for Files…* are for people who only have a browser. `byo-drops` (`drops/`) has what both need: the encryption, a store for the pieces, and the page.

- Everything is encrypted here with AES-256-GCM, also names, before it goes anywhere. The key is only in the part of the link after `#`, which browsers don't send. The page decrypts with
  WebCrypto, or with a cipher of its own over plain `http`, where browsers don't have that.
- With a [server of one's own](../devices/server/SERVER.md), the pieces are there until the link ends, also while this device is off. It knows how large they are and when someone gets them, and nothing else.
  Without one, this device serves them itself, only in the local network and only while it is on (`near`).
- A link ends after `link-days` or `link-uses`, or with *Stop Sharing*. What was asked for is decrypted here, and goes through the same checks as all that others send.

What this can't do: whoever has the link has the files. The page itself comes from the server, so whoever controls that could give out another page that also sends the key. In the local network it is
plain `http`: this protects against those who only listen, not against someone who changes what is sent. A firewall on this computer may block the port.

## Anyone nearby

Someone who isn't a contact can send something while *Receive from Anyone Nearby* is on in Devices, for 10 minutes. `byo-devices` makes the connection, and says which key the other side has, but nobody knows
whose that is. So both show the same six digits, and the question says to accept only if they are the same. Both sides first commit to a random number and then tell it (`send/near.rs`), so
someone in between can't try until the digits fit. It is asked every time, is never accepted by itself, and there are never more than 5 waiting. Nobody becomes a contact by this.

A **guest**, who has scanned a pass, has the group `guest` instead. `byo-devices` knows its key from that, so there are no digits. It is still asked each time, there is no “Always accept”, and the question
says “Guest”, as the name is only what that device says. A guest can't send anything with `for`, and 20 offers of all guests can wait.

## LocalSend

[LocalSend](https://localsend.org) is an app for phones and other systems. We speak version 2 of its protocol, without any of its code (`localsend/`).

- Sending is always possible: the share sheet looks for devices while it is open. Receiving is off until someone turns it on, and each time is asked.
- It is encrypted with TLS, but the names of devices are only what they say about themselves, and nobody can compare anything. If the other side has turned encryption off, that is said, and has to be confirmed
  with *Send Anyway*.
- As long as receiving is off, others only see “BYO/OS” as the name.
- Only addresses of the local network (IPv4) are used, and only that of the main connection. There are no addresses to enter, and what was interrupted begins again.

## What others send isn't trusted

- The receiver decides about all names (`names.rs`): no separators or control characters, nothing that means something elsewhere, not
  two that only differ in case or in how accents are written. Links and special files aren't sent.
- All writing happens below a handle of the staging folder (`cap-std`), so no name can lead out of it.
- Neither more bytes nor more files come than were offered, apart from a small margin for files that grow. 1 GB always stays free on the disk.
- Files are marked as from others (`com.apple.quarantine`, or `user.byo.received`), and are only programs still if they come from one's own devices.
- Nothing is opened by itself. Links can only be opened from the notification if they are `http`, `https` or `mailto`.
- A device can have 10 offers waiting and 100 open. After two refusals in an hour, nobody is asked again for that person.

A stranger's offer can't have `for`. Of a message with more files than a device can have waiting, the rest is refused, and can be sent again later.

All of it runs in one process, with a handle for each folder instead of a process for each transfer.
