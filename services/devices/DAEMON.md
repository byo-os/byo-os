# byo-devices

The daemon that connects devices. What it is for, and what all of this means, is in [`CONNECTED.md`](CONNECTED.md). This is how it works inside, and exactly what it takes.

## How it works

One thread knows and decides everything (`src/service`). It hears commands of the orchestrator, events of the network, and what threads that take longer have found, and
nothing there waits. The network (`src/net`, iroh on a tokio runtime) only knows keys and streams: each new connection and stream waits for a verdict of that thread.

| Module | |
|---|---|
| `net/endpoint` | The endpoint: relay, mDNS, sleep, changes of the network. Everything is made anew if it is stuck |
| `net/tags` | Saying to those that we know where we are in the local network, and calling them when they appear |
| `net/door` | Connections: one for each pair of devices, who is proven, streams that come in |
| `net/slots`, `outgoing`, `incoming`, `pump` | Trying again, streams of ours and of others, datagrams |
| `net/mail` | Asking servers. `server/src/api.rs` is a part of both programs |
| `service/pair`, `questions`, `grants`, `streams` | Pairing, what people are asked, answers for each feature, who gets a stream |
| `service/talk`, `letters` | What devices tell each other, directly and through the mailbox |
| `service/back`, `networks`, `remote` | Getting back in, the server, changes of the network, and the passphrase |
| `service/waits` | How long getting back in takes |
| `service/backups`, `reading` | Reading backups after an account was recovered. `reading` counts the time, without a clock of its own |
| `service/help`, `manage` | Help with administrator access, and management. `tasks` has what others can have this computer do |
| `service/objects`, `requests` | What the orchestrator sees |
| `filter`, `bin/pipe` | `byo-devices-pipe`, which is between a stream and our orchestrator. It leaves out secrets and paths, and limits sizes |

- A connection offers only X25519MLKEM768. Then both sides show who they are with `byo_link::channel` in the first stream, bound to this connection. Before that,
  nothing else is read, and after 10 s it ends. **A relay or server has to support X25519MLKEM768, too**, also one that isn't ours.
- The UDP port stays the same, and is in `rest.json`. If it isn't free at the start, there is another one from then on. A device with new keys gets a new one.
- **Known devices find each other again** in the local network, also without a server and if the addresses of both have changed: each says its addresses and port
  as `_byo-devices-known._udp` with mDNS, always, unless sharing is paused or it knows nobody. The name in it is no key, but a tag (`byo_link::nearby`) from its key and the time,
  which is new every 15 minutes. Everyone computes the tags of all devices that they know. If one appears, that device is called at once, without waiting for the next
  attempt. A faked tag gains nothing, as the handshake shows who it is, and only addresses in the local network are taken. Others see that a computer with BYO/OS is there, and its address and port.
- Finding devices takes mDNS (UDP port 5353, multicast to 224.0.0.251 and ff02::fb). **A firewall may block it**, as may a Wi-Fi network for guests. Devices then
  only find each other at their last addresses or with a server. Connections need the UDP port from above, but it is enough if one of both can be reached.
- Strangers nearby have a protocol of their own (`byo-near/1`), with one stream for each connection. It is only accepted while someone receives from anyone, if the connection is within the local network, and only for `send`. `byo-transfer` has people compare the digits.
- A device that was removed can still connect, for 10 s, and gets the operation of the log that removed it, with what came before that, and nothing else. So it learns nothing about newer devices, but hears that it was removed, also if it was off then.
- The relay is reached through the proxy of the environment, unless `NO_PROXY` has its host (names, addresses, nets such as `10.0.0.0/8`, or `*`).
- Only one instance runs for each person. In a second session, it waits, answers `error=not-ready`, and takes over once the first one has ended.
- Files are in the state folder of BYO/OS (`devices`), all only for the user. What each may do is in `~/.config/byo-os/devices.toml`, which people can edit.
- For the password of this computer, it runs `byo-lock --check`. If passwords can't be checked, a button is enough, which only people in front of the computer can press.
- `byo-devices confirm <device>` confirms a device where there is no screen. It has to be run in a local session: a login over SSH or a stream of ours doesn't count.

## What it takes

To `devices:link`, which has the type `link`. `<device>`, `<person>` and `<invite>` are IDs of objects, with or without `devices:`. Every answer can have `error=`.

### For daemons (profile `peers`)

| | |
|---|---|
| `?pass device= feature= service=` | `socket`, `token` for one stream, for a minute. `unconfirmed` if the other device doesn't trust us yet |
| `?serve service= features="a b"` | `socket`, `token` for all streams of this service with one of these features |
| `?grants to=device:<id>` | `grants`: JSON, `[{"feature","answer","until"?,"default"?,"from"?}]` |
| `?seal purpose= text=`, `?unseal purpose= sealed=` | `sealed` (base64) and `text`, for all devices of the account, also with keys it had before. The text has up to 32 KB |
| `?post device= service= data=` | Sends base64 (up to 700 KB) directly or through the mailbox. It arrives there as a `mail-item` with `device` and `service` |
| `?mail id=`, `.mail-done id=` | `data` of one, and forget it. It stays until then, also after a restart |

`linked-device` has `may`, the features that we may use there, perhaps after someone was asked, and `granted`, those of them that nobody would be asked about now. Whoever opens streams by itself
only does so for `granted`. While `notifications` in the domain `together` is off, as it is at first, nobody gets the feature `notifications`, whatever the grants say.

Streams have `ask` in what the service hears about the peer if the grant is Ask, and the feature is `send` or `store`: those ask by themselves.

### For the app (profile `devices`)

| | |
|---|---|
| `?create-account name=`, `?rename-account name=`, `?server address= name= invitation=` | `error=invitation` if there is none and new accounts need one there. Someone who has one there already can send an empty one |
| `?server-info address=` | `host`, and the flag `invitation` if new accounts need one there. `no-server` if there is none |
| `?receive-nearby seconds=` → `until` | For 10 minutes at most, 0 ends it. `link-account` has `receiving` then, and others see that flag at our `nearby-device`. `?pass device=near-<key> feature=send` leads there |
| `?visible seconds=`, `?pause on=` | |
| `?invite purpose=device\|person\|child way=text\|code\|near\|compare person= groups= shared` | `invite` |
| `?join text=\|code=\|device=\|address= purpose= origin=scanned\|typed\|link` | `invite`. A text from a link can't add a device |
| `?confirm invite=\|person= manage allow=`, `?cancel invite=\|person=` | See “Who asks”. `manage`: whoever sets up the device of a child wants to manage it, too. `allow`: see “Allowed from the beginning” |
| `?remove device=\|person=`, `?replace-device old=`, `?rename device= name=`, `?confirm-device device= allow=` | |
| `?create-group kind=family\|household\|team name=` | `group` |
| `?invite-member group= person= role=`, `?join-group group=`, `?refuse-role group=`, `?leave-group group=` | The last one also declines an invitation. `last-organizer` |
| `?role group= person= role=`, `?remove-member group= person=`, `?open-group group= on=`, `?rename group= name=` | `on`: adults may invite adults |
| `?group-devices group= devices=` | Which own devices the group knows, but not in a family, which knows all |
| `?answer-child question= allow=`, `?limit child= what= answer=always\|ask\|never` | `what`: `people`, `groups`, `leave`, `screen`, `control`, `send` |
| `?block person= on=`, `?put person= groups= contact= name=`, `?group id= name=` | Without a name, the group is removed |
| `?grant to= feature= answer= until=`, `?forget-refusal refusal=`, `?ring device=` | `answer=default` removes it |
| `?lost device= do=ring\|lock\|sign-out\|found message=` | See below |
| `?wake device=` | `offline` if no own device is in its network now |
| `?delete-account` | See below |
| `?hand-over`, `?hand-over back` | Only in a live system: see “To the system that is being installed” |
| `?trust person=`, `.distrust person=`, `?recovery-kit` | `text` (for a QR code, with the server after a `/`, which `?recover words=` takes, too), `words`, `server`. Those who trust each other hear the `address` of the other one, which is in `linked-person`, also with `trusts-me` |
| `?set-password email= password=`, `.forget-password` | |
| `?sign-in address= password=` | `digits` or `waiting`, and `invite`. Another device has to approve it, then `?confirm invite=` here |
| `?recover way=password address= password=`, then `?sign-in-code code=` | `sent`, then nothing or `wait` |
| `?recover person= address=` | `digits`, or `waiting` if they take longer. `address` is one's own, `person` the address of who helps |
| `?recover words= address=` | |
| `?help-recover person= digits=`, `?refuse-recover` | `wait`: until then, their devices can refuse |
| `?recovery-wait days=0\|1\|3\|7\|14` | See “Getting back in” |
| `?backup-recovery device= days=never\|0\|1\|3\|7\|14` | Without `device`, for what is stored here. `denied` if one may neither manage that device nor open a terminal there, `version` if it is too old |
| `?read-backups device=`, `?refuse-reading device=` | On the new device, to one from before, and on those from before. Without `device`, the second one is for this device |
| `?set-passphrase`, `.forget-passphrase`, `?remote-access ask=once\|month\|always\|here` | It asks for the passphrase itself |

Before a role is changed, someone is removed from a group or invited as an organizer or administrator, the limits of a child are changed, one becomes a child, `?remove` of another device, `?lost` (but for `ring`), `?delete-account`, `?trust`, `?set-password`, `?set-passphrase`, `?recovery-kit`, `?recovery-wait`, `?backup-recovery` (but for `never`) and confirming a device, someone has to type the password of this computer. In the first hour of an account that was made here, as long as it has no other device and nobody else in it, the first `?set-password` and `?recovery-kit` don't need that.
Streams with a screen, control or a terminal end first.

Words in `error`: `denied`, `unhandled`, `locked`, `busy`, `offline`, `asleep`, `timeout`, `version`, `expired`, `used`, `wrong`, `void`, `wrong-purpose`, `mismatch`, `cancelled`, `no-server`,
`unanswered`, `not-ready`, `unknown`, `lost` (the device was reported as lost), `interrupted` (the connection broke), `unconfirmed`, `not-trusted`, `taken`, `invitation`, `no-address`, `address-changed` (it leads to someone else than before), `both` (there is an account
already), `asked` (adults were asked, so try again once one has allowed it), `not-allowed`, `last-organizer`, `name`, `too-large`, `weak`, `wrong-password`, `failed`.

### Who asks

- **What someone has begun in the app** with `?invite` or `?join` is asked about there, with buttons that are `only-people=here`, and `?confirm` is enough, as only the profile `devices` may send it.
- `byo-devices` asks in an alert of its own if someone else has begun it, if the app isn't running (it has no `app` object with `app-id=org.byo.Devices`), or if it ends before there was an answer.
  Then, the `link-invite` has the flag `asked`, and only the answer to the alert counts, not `?confirm`.
- It has the flag `searching` after `?join code=` if no server is known that could say whose code it is. The other device then has to appear in the same network, which each says its last few open codes in.
- If the app ends, even if it comes back at once, the codes that it showed can't be used any more.
- Once someone has agreed here, it has the flag `confirmed` for as long as the other side hasn't.
- After pairing nearby, the numbers and the yes are one question: `state=compare` with `digits`, and one `?confirm` with `allow=`, on each side. The alert of `byo-devices` has *Numbers Match* and *Numbers Don't Match*. There is nothing to do after that.
- Notifications open the page where one can do something about it, such as `byo-settings:recovery`.
- What needs the password of this computer is always asked by `byo-devices`.
- **Whether a device may use something here** is a question like those about apps, which `byo-permissions` shows. That is for streams, and for someone who has entered a code to help:

  ```
  +permission-question question7 device=<id> kind=laptop name="Laptop" question="Allow “Laptop” to use your files, apps and terminal?" note="This is one of your devices."
  ?decide 0 devices:question7 answer=allow
  ```

  `answer` is `allow`, `once` (only this stream, and nothing is remembered), `deny` (after two within an hour, there are no more questions for an hour), or `later` (no, but it can be asked again). With the flag `once`,
  it is asked each time, so `allow` isn't more than `once`. The error `not-found` means that it is over: the object goes away if the stream ends, or after 2 minutes, which is a no. The same happens if nobody shows it.
  `name` is the person if it isn't one's own device, and `note` has the device. Only `byo-permissions` may send `?decide`.

**Allowed from the beginning:** `allow="shell,screen"` in the `?confirm` that ends pairing, or in `?confirm-device`, says what the other device can use here without a question. It is only for one's own devices that aren't
shared, only for `shell`, `screen`, `control`, `search` and `agents`, and only counts if the device is really added or confirmed. Anything else is `wrong`, and `not-allowed` if there is nothing to agree to, or if
`byo-devices` asks by itself. It is remembered like an answer. A stricter grant still counts, and so does the passphrase if it is asked for every time.

### Two new devices

If neither has an account, `link-invite` has `state=name` on both, and `found` on the one that has shown the code. `?create-account name=` there makes the account, and the same pairing goes on
with `asks` on both. On the other one, `?create-account` ends the pairing first. An account from another way (such as signing in) goes on or ends it in the same way. There are 5 minutes to enter the name.

### To the system that is being installed

The installer has people make or use an account in the live system. An account is keys and a log that only one device may write with them, so it can't be used in both
systems. With `?hand-over`, `byo-devices` ends all connections, writes everything, and answers. From then on, the file `moved` in its folder keeps it from using the account here, and it answers
`not-ready`. The installer then copies the folder, without `moved` and `lock`, and `devices.toml`. If the installation fails, `?hand-over back` has it go on here. In a
system that isn't a live one, it says `denied`.

## Groups

`service/groups.rs`. What a group is and who may change it is in `byo_link::group`: a signed log, which each member keeps in a file of its own (`groups/<id>`) and passes on.

- A group that isn't here is only taken from another own device that is confirmed, or from a contact, and only if there is an invitation for us in it by a contact whose devices are those in the
  group. Otherwise, anyone could make a group with the ID of a friend in it. If the invited one is off, it goes to their mailbox.
- **Members don't have to be contacts.** They are connected and get what the group may do, but never the log of our account. The group only has the keys of devices, so names, kinds and places are what these
  devices say themselves. They are `linked-person` with the flag `member`, and `linked-device`. `?block` works for them as well.
- Members tell each other where the devices of others are, but only those in groups that both are in. **Known limit:** so someone can learn the address of a device that doesn't show them whether it is online.
- A family knows all own devices, as each gives its card to one that is known. Other groups know the one that has joined, and what `?group-devices` says. Someone who chooses another one needs both to be online.
- Streams of others end if their role changes, as the program that serves them was told the old one.
- Whoever isn't in a group any more hears that, and nothing that came later. Groups that were left are kept for 30 days, so that all others can hear it.

**Children:** what they need an adult for is refused with `asked`, and each family gets the question. Once it is allowed, a notification says so, and the same request works. They can't make groups or receive from anyone
nearby. Up to two adults who are contacts get a piece of the recovery key by themselves. When a child grows up, there is a new key.

**The first device of a child:** `?invite purpose=child group= name=` on that of an organizer, `?join purpose=child` on the new one, which has no account. It makes one, both agree, and then it joins the
family by itself and takes the name. If that doesn't happen within 10 minutes, or the pairing fails, the account is deleted again.

## Guest passes

`service/passes.rs`. `?invite purpose=guest features="play print" until=` makes a `link-invite` with a `text` for a QR code, which up to 50 devices can use until then, or until `?cancel`. There is no short code for it. `?join text=byo-guest1:…`
uses one, also without an account. Whoever has given it isn't asked: having the text is enough, and `send` is asked about each time anyway.

- The host is then a `linked-device` with the flag `guest`, `until` and `may`, and programs open streams to it with `?pass` as usual. Each has a connection of its own (`byo-near/1`), without datagrams.
- Programs of the host get a peer of the group `guest`, whose name is only what it says.
- Neither side keeps this after a restart. If the pass ends, so do the streams. Someone we know gets `known`, as only the grants count for them. The device of a child gives no passes.

## Used recently

`link-use` is only for `send`, `screen`, `control`, `app`, `manage`, `shell`, `agents`, `search` and `store`. Our daemons open all other streams by themselves. `byo-folders` says with `?used device= feature=shares`
that someone has opened a file from afar, which is only taken while that device has a stream of it.

## Getting back in

- A new device has no server yet, so it uses the relay of the first one that it asks, until it is in an account, or nothing was asked for 15 minutes.
- The devices from before hear of it through their mailboxes, and ask whether to rejoin. Someone has to agree there, with the password of that
  computer, and on the new device. Until then, neither gets anything from the other.
- For the server, the account belongs to whoever got back in with the key that counted. Old keys, and the same one again, are refused.
- The name before the `@` stays the same.
- `linked-person` has `recovering` while someone who has chosen this account for it asks for help, and `confirmed` once their digits were entered here.
  In `link-account` of the new device, `digits` are those to tell them, and `pieces` how many have helped, or whether the password was right.
- `link-account` has `recovery-wait` in days, `recovery-wait-next` and `recovery-wait-from` if a shorter one counts later, and the flag `recovery-wait-fixed` if the server is an older one, which always takes 3 days. `?recovery-wait` then has
  the error `version` and `days=3`. Its other errors are `wrong`, `no-server`, `offline`, `not-ready`, `unconfirmed`, and `not-allowed` for a shared device. `recovering-until` says until when a recovery waits that someone has begun.

**Reading backups after that:** the new device has a `backup-source source-<device>` for each device from before that can store backups. `reading` is `never`, `possible` (with `days`), `waiting` (with `until`), `ready` or `refused`.
`?read-backups device=` begins the time there. Once it is `ready`, `?pass device= feature=store service=store` leads there, and nothing else does. The program there gets a peer of the group `recovered` that isn't `own`, and only lets it
read. Any `linked-device` has `backup-recovery`, with the flag `backup-recovery-fixed` if it can't be changed from here, and while someone waits or reads, `reading=<name>` and `can-refuse-reading`.

## Help and management

| | |
|---|---|
| `?get-help person=` | Asks all devices of a contact that are connected. `offline`, `busy`, `not-allowed` (adults have decided about it) |
| `?get-help way=code` | `code`, `until`. A pairing for this alone, so it isn't shown as a `link-invite` |
| `?give-help code=` | Answers once the other side has agreed, or with why not |
| `?end-help session=\|device=` | `device` is whoever helps, for *Stop Sharing* in the menu bar. Only for whoever gets help. For the one who helps, it ends 5 minutes after they have closed the screen |
| `?request-elevation device=` | From whoever helps. Answers once someone there has: `denied`, `not-administrator`, `locked`, `busy` (they don't control it, or someone else does), `expired`, `interrupted` |
| `?allow-management to= scripts`, `?forbid-management to=` | `person:<id>` (one's own is all other own devices), `device:<id>` or `group:<id>/administrator` of a team |
| `?setup-code group=`, `?allow-management code=` | `code`, `until`: for one device and a week, from an administrator of a team |
| `?manage device= task= app=` | `text`. `not-managed`, `wrong`, `offline`, `no-passphrase`, `busy`, `failed`, `interrupted`, `timeout` |
| `?management-log` | `log`. `denied` while someone sees or controls this device from elsewhere |

- **Help** gives `screen` for as long as it lasts, whatever the grants say, but not against what adults have decided. The first stream of `control` is a `permission-question` of its own, also if the grants would allow it. After a yes,
  the `help-session` has the flag `control`, and nobody is asked again until it ends. The app of whoever helps is opened with `?launch` to
  `apps:byo-remote-desktop` and `url=byo-device:<id>`. Someone who helps with a code and isn't a contact is a person in no group until 5 seconds after the end, and gets nothing else.
- **Administrator access** needs a stream of `control`, a user who could be an administrator (in the group `wheel`, `sudo` or `admin`), and their password. There is an `elevation` for the seat of everyone
  from elsewhere, so nobody else can control the device while it lasts. *Only This Once* lasts for 2 minutes, as nobody tells `byo-devices` what was pressed.
- **Management**: the device that does a task checks everything itself. One's own devices prove to it with `byo_link::passphrase` that someone knows the passphrase. Those of others check it by themselves,
  with the passphrase of their owner, which the managed device has to believe. A session also gives `screen` and `control`, and ends after 15 minutes without a task, or with the connection.
- **Tasks** are programs with fixed arguments: `status`, `logs` (`journalctl` or `log`), `updates` (`pkcon`), `install` (`flatpak`, only the ID of an app, for this user), `lock` and `restart` (logind). Whatever is missing isn't
  offered. polkit decides whether this user may do it, and nobody is asked. **`command` and `setting` aren't there**, as both could change who may manage the device, and the log.
- **The log** is the file `journal`. A line is on the disk before something is done, and has a hash of the one before. If it can't be read, it is put aside and someone hears of it. The device that manages
  remembers how far it went, and says so if that isn't there anymore. What is pressed with administrator access isn't in it, only that someone had it.
- A device with a code of a team needs no account. Only the device that made the code knows it, and it can only do tasks there. It gets the log of the team from that device, so an administrator who was removed
  could keep quiet about that.
- `byo-devices manage <device>[,<device>…] <task> [<app>]` does the same in a terminal. Each command asks for the passphrase in a window, except for `status` and `updates` with `scripts`.
- **Not there yet:** an administrator who agrees on their own device (`?elevate`), *Go On After a Restart*, what was pressed in the log, a security key, and everything at the login screen, as `byo-devices` runs in the session of a person.

## Lost devices, and the end of an account

- `do=lock` has the device send `.note lock:screen text=…` and `.lock`, so that the lock screen shows the message, show it as a notification, and end what others do on it from afar. From
  then on, each other own device that knows of this gives it nothing (those that are off learn it when they connect), whether the lost one has heard of it or not. `lost` of its `linked-device` is `waiting` until its screen
  is locked, then `locked`. What it is told is signed by the device where someone has said it, sealed, and has a time, so neither the
  server nor an old message can do that. `do=found` ends it. Nothing here gives it anything either: `?pass` and `?post` to it have the error `lost`, and open streams end, but for `shell`, `screen` and `manage`, with which
  one gets things back from it. The lost device can't say that itself.
- It has the recovery key and all it had before. Only `do=sign-out` makes new keys.
- **`do=erase` is `unhandled`**, and so is `?allow-erase`. What is to be deleted (the home folder, all disks, what is mounted) isn't decided, and it can't be taken back.
- `?wake` sends a packet for Wake-on-LAN from this device or another own one that is in the same IPv4 network as the device was last. Whether
  it wakes up is up to its firmware and network card, and with Wi-Fi, it mostly doesn't. The answer only says that it was sent.
- `?delete-account` removes all other devices, which hear it directly or through their mailboxes, and then has the server forget everything but the ID of the account,
  so that a device that comes later can't bring it back. If the server can't be reached at the start, nothing happens. People who are connected see
  that no device is left. Others only see that all are offline.
- **Known limit:** names of devices can be read by whoever knows the ID of the account, as the server gives its log to everyone. It refuses that to
  devices that were removed, but those can ask with another key. That needs names that are encrypted in the log.

## Tests

`src/service/tests.rs` has several daemons in one process, which connect over the loopback device. Those about getting back in
also have the server there, with an account and a relay. Days that one has to wait are skipped by telling the server another time. `tests/server.rs` runs the real server there, with HTTP, and everything goes over its relay.
Neither needs a network.
