# Connected devices

`byo-devices` connects the devices of a person with each other, and with those of friends and family. Everything else that
goes between devices, such as the clipboard, files and backups, uses its connections. (What *kind* of device a screen is, a phone or a
desktop, is in [`../DEVICES.md`](../DEVICES.md).) Which situations this was made for, and what each needs, is in [`USES.md`](USES.md).

Four rules that everything here follows:

- **The device that gives something decides.** It checks who asks, every time, by the key of the connection. No server, no contact
  and no message can give a right.
- **State instead of events.** After a lost connection, both sides compare what *is*. Nothing is replayed.
- **Offers first, data when it is wanted.**
- **Nothing is sent to anyone unasked.** Until someone chooses a server, only the local network is used.

## Parts

| Part | What |
|---|---|
| `libs/link` (`byo-link`) | Accounts, pairing, grants and the messages between devices. No network, no clock, no files, so everything can be tested |
| `services/devices` (`byo-devices`) | The daemon: keys, connections (QUIC, with [iroh](https://github.com/n0-computer/iroh)), and the objects for others |
| `libs/peers` (`byo-peers`) | What other daemons use: open and take streams, over a local socket. No async code, few dependencies |
| `services/devices/server` (`byo-devices-server`) | For those who want to be reachable everywhere: relay, mailbox and addresses such as `ana@example.org` |
| `apps/devices` (`byo-device-center`, “Devices”) | The window: own devices, those shared with me, and nearby ones |
| `services/devices/pages` (`byo-devices-pages`) | The pages and sheets that Devices and Settings show |

What is built on it:

| Daemon | What |
|---|---|
| `services/together` (`byo-together`) | Clipboard, notifications, players, going on elsewhere, settings and themes, printers |
| `services/transfer` (`byo-transfer`) | Sending files, links and text once |
| `services/messages` (`byo-messages`), `apps/chat` (Chat) | Messages between people and in groups |
| `services/folders` (`byo-folders`) | Folders that several devices or people have: opened from afar, synchronized, or stored encrypted for others |
| `services/backup` | Backups, and storing those of others |
| `services/remote`, `services/remote-host` | Terminals, apps, files and screens of other computers |
| `services/reach` | Pointer and keyboard across devices, sound |
| `services/search`, `services/assistant` | Answer own devices, too |

## Accounts

Each device makes three keys, which never leave it: `sign` is who it is, `transport` is that of its connections and can be exchanged, and `box` is
for what others encrypt for it.

### Algorithms

Everything uses two algorithms at once, an old and well-tested one, and one that a quantum computer can't break either. An attacker has to break both.

| For | Algorithms |
|---|---|
| `sign` | Ed25519 and ML-DSA-87, combined as in [RFC 10073](https://www.rfc-editor.org/rfc/rfc10073.html), with a label of our own. Both have to be right |
| `box` | X25519 and ML-KEM-1024. The key is a hash (SHA3-256) of both secrets, both ciphertexts, both public keys and a label |
| Recovery | Ed25519 and SLH-DSA-SHAKE-256s. This one only relies on a hash function, so it still works if someone finds a weakness in all of ML-KEM and ML-DSA |
| Connections | TLS 1.3 with X25519MLKEM768, and nothing less. That is what iroh has |
| Data | ChaCha20-Poly1305 or AES-256, and BLAKE3 with 256 bits |

These are the highest levels there are, which is what [cryptographers advise](https://cirg.org/statements/1/) for new designs since a new attack on lattices was
found in November 2026. It is far from being practical, but more may follow. RFC 10073 combines ML-DSA-87 only with Ed448, for which there is no well-tested library in Rust, so we take Ed25519.

iroh knows devices by an Ed25519 key alone. So after each handshake, both sides sign a value that only this connection has (from
`export_keying_material`) and who they are, with `sign`. Nothing else is accepted before that. Someone who could forge the key of iroh would still get nowhere.

Each key, signature and sealed message begins with the number of its *suite* (this one is 1). If a suite has to be replaced, a device publishes new
keys, signed with the old ones. Unknown suites are an error, and nobody is ever talked down to a weaker one. As these keys are long, devices and accounts are
known by the hash of all of them.

Two things aren't protected against someone who has a quantum computer *while* it happens: the short codes for pairing (SPAKE2), and SSH and Syncthing by
themselves, which are only used inside our connections. What is recorded today can't be read later.

### The log

An account is a log of signed operations. The hash (BLAKE3) of the first one is the ID of the account:

```
genesis { recovery, device, time }
add { device }  remove { device, last }  update { device }  servers { … }  key { generation, wrapped }  recovery { … }
```

Each has the hashes of those before it, its author and a signature. What comes out only depends on the set of operations, never on when or in
which order they arrive:

1. The recovery key beats everything in the log. But no device gives the recovered one anything before someone has agreed there.
2. Removing beats whatever the removed device did in the meantime. `last` is its last operation that counts. If two remove each other, both
   are gone, as a thief could have either.
3. If two change the same thing at once, the lower hash counts.

A device also signs “I belong to this account” itself when it is added; the signature of the one that adds it isn't enough. Keys are public, so
otherwise Eve could list the key of Ben's laptop in *her* account. Whatever that laptop then sends would seem to come from Eve, and get what others allow
her. As Ben's laptop never signed that it belongs to Eve, everybody ignores such an entry. A removal comes with a new
key of the account, encrypted for the remaining devices.

### Getting back in

Nobody has to write anything down. Setting up an account shows no words and no codes, only what is needed for the next step.

| Way | What someone does |
|---|---|
| Another device | Nothing. Each device of the account can add a new one and remove a lost one. This is what almost everybody needs |
| Trusted people | Chooses one or two in Settings. If all devices are lost, a new one shows six digits, which one tells them on the phone or in person, and they enter them |
| Email and password | Chooses a password at the server where the account is. If all devices are lost, signs in with the address and password, and enters a code that comes by email |
| Recovery Kit | Prints or saves a page with a QR code, which is scanned later. The same key is on it as 24 words, for those who want to keep it by hand, and the server where the account is. This is an option, not a step |

Whichever way someone gets back in, the devices they still have need to be confirmed one by one, see [below](#new-devices-and-the-passphrase).

Behind these is a *recovery key*, which the account knows the public part of. With trusted people, it is split into pieces, any two of which are
enough, and a single one says nothing (Shamir's scheme). Each person has one, and so does the server if there is one. So one person and the server are enough,
or two people, but nothing asks two people yet. Without a server, nobody could find the account, so there is no way at all then. The server only gives its piece after the [waiting time](#the-waiting-time), and tells all devices at once, any of which can refuse. The app of a
trusted person tells them, too, before it gives anything. Pieces are sealed for their holder, and made anew if someone is removed as a trusted person.

With **email and password**, both pieces are at the server, one of them encrypted with the password. The device makes a key of it with Argon2id, sends half of that to
sign in, and keeps the other half, which opens the piece. The server never gets the password, takes 10 tries and then only the other ways. If
one of the account's devices was there in the last 30 days, it takes the waiting time, and any device can refuse. Otherwise it is immediate, whatever was chosen. The weakness: whoever runs the server, or
steals its disk, can try out passwords as fast as their computers allow. So weak ones aren't accepted, and Devices says so when someone chooses this way.

Two people who work together, or one and whoever runs the server, could take over an account whose devices are all off. The app says so when someone
chooses them.

With only one device and none of these, someone who loses it can't get back in. *Sign-In and Recovery* in Settings says so in one line, and nothing else does: no notification, no other app, no step of
a setup. Whoever can't get back in makes a new account, and loses what is stored encrypted elsewhere, but no files on devices.

#### The waiting time

`recovery-wait` is one setting for the whole account: 0, 1, 3, 7 or 14 days, and 3 if nobody has chosen. It counts wherever getting back in waits: for the piece of the server, and for the password while other devices are in use.
The server keeps it. Only a confirmed device can change it, with the password of that device, and all others are told. A recovery that has begun keeps its time. A longer time counts at once, a shorter one only
once the time from before has passed, and any other device can set it back until then. An older server always waits for 3 days, and the answer says so instead of pretending.

What a shorter time gives to others:

- **A stolen, unlocked device:** nothing at once. Changing it takes the password of the device, and the old time has to pass first, while all other devices know of it. Whoever knows that password, too, could remove devices anyway.
- **The password of the account, and the email:** they can get in after that time, unless a device refuses. With 0, they are in at once, and people only hear of it afterwards. Even then, no device gives them anything before
  someone has confirmed that at the device itself, but they have the name, the groups, and what is stored encrypted elsewhere. So 0 is only for those who would rather risk that than wait.
- **A trusted person who isn't honest:** the same, with the piece of the server.

A longer time only costs patience: other ways, such as the Recovery Kit or two trusted people, don't wait for the server at all.

Servers only store the log. As devices compare the newest hashes each time they connect, one that holds something back is noticed.

## Pairing

There are two kinds, with different windows and codes: a device of one's own, which may do nearly everything, and a person. A link never
begins the first.

| Way | How | Protection |
|---|---|---|
| QR code or text | `byo1:…` has the purpose, the transport key, addresses and 16 random bytes. For 5 minutes, once | The secret proves who has read it |
| Short code | `7421-guitar-orbit`: a mailbox at the server or in the local network, and two words for SPAKE2 | One guess per try, void after 3 wrong ones |
| Local network | Both show the same 6 digits, which are fixed by a commitment before either side knows the other's part | One try in a million |
| Address | `ana@example.org`, for people only, with WebFinger | Says “not verified” until both compare the digits |

If neither device has an account yet, the one that has shown the text or code (or that was found nearby) asks for a name, makes the account, and the pairing goes on without another
code. If the connection ends after that, the account stays.

For a device of one's own, the one that is already in the account asks (with a button that only people can press), and says what it gives. All others are told.

People are tied to a contact by hand; `byo-contacts` only gives names and pictures. Its group “Family” is a suggestion of whom to invite, never a right.

## Groups and grants

`own` are the devices of the account. Others are people, in groups, of which there are two kinds:

| | Shared group | Private list |
|---|---|---|
| Examples | A family, a household, a team | Friends, neighbors |
| Members | The same for everyone in it. All see who is in it, and as what | Only its owner sees it. Nobody is told that they are on it |
| Joining | Someone invites, and the person accepts | One puts people there |
| Roles | Yes | No |
| Leaving | Anyone, at any time, except children | Doesn't apply |

`friends` is a private list that is always there. A family doesn't exist until someone chooses “Set Up Family…” or accepts an invitation. Someone can be in several, such as
a child whose parents live apart.

### Shared groups

A shared group is a signed log like an account, with accounts as members instead of devices. Its operations are `genesis { kind, name }`, `invite`, `accept`,
`role`, `leave`, `remove` and `rename`, each signed by a device of a member's account. Nobody is a member without an `accept` of their own, for this group and the role
they were invited as, for the same reason as devices of an account. All members keep the whole log and pass it on to each other, so all come to the same set, without a server, too.

| Role | May |
|---|---|
| `organizer` | Everything an adult may; invite and remove people, change roles and the name |
| `adult` | Invite adults if the organizers allow it, answer the requests of children, help others to get back in to their account |
| `child` | Use what the group shares. See below |

- Whoever makes the group is an organizer. There can be several, and two are suggested for a family.
- The last organizer can't leave or step down without naming another one, unless nobody else is there. If two remove each other at once, both stay as adults, and if there is no organizer then,
  all adults are.
- Joining and becoming a `child` need that person's own `accept`, which names the group and the role. All other changes of roles are up to an organizer, and
  count at once.
- Each member chooses which of their devices a group knows (all, for a family). It learns the keys of these, and of others only that they exist. Names and kinds in the log of an account are encrypted for
  the account, and given to contacts only for the devices they may know.
- Joining makes contacts of all members. They count as verified by the one who invited, and the app says so: “Verified by Ana”.
- A group has a key that all members have, as an account does, for what it shares: folders, calendars and lists. A new one is made when someone leaves.
- A team is the same with the roles `organizer`, `administrator` (may manage devices that allow it) and `member`.

What members have in common is the *set of people and their roles*. What each lets the others do on their own devices is still their own decision: the table below is what
applies until someone changes it. Someone can also block a member for themselves, without the group changing. So being in a family never opens a device by itself, and an
organizer has no power over the devices of other adults.

### Children

An account becomes that of a child by its own operation `managed { group }`, when it is set up as one, or accepts that role. Its devices then follow these rules by themselves:

- Getting to know people outside the group, joining other groups and leaving this one have to be allowed by an adult, who gets a question “Ben wants to add Mia Chen”.
- Nobody outside the group can see the screen, control anything, or send files without an adult having allowed that person. `shell` is never possible for others.
- Adults can lower these limits one by one, for each child: older ones need fewer.
- The account can be recovered by its adults without having been asked to prepare that.
- **The child sees all of this.** Devices has a page with what adults can see and decide, and what they have decided. Nobody can see its screen, files or messages without
  it being shown there while it happens, as with anybody else.

If one is a child in two families, an adult of either can answer, and both see what was decided. The stricter limit counts.

These are rules between people who mostly trust each other. Someone who can reinstall the device can get around them, and Devices says so.

Each *feature* is given `always`, `once` (asked the first time for each device), `ask` or `never`, for a group, person or device, also with an
end. The closest one counts: device, person, role in a group, group, then the table. Between equals, the stricter one does. They are in
`~/.config/byo-os/devices.toml`:

```toml
[[grant]]
to = "group:family/child"  # or group:family, person:<id>, device:<id>
feature = "print"
answer = "always"
until = 2027-01-15
```

| Feature | What | Own | Family: adults | Family: children | Friends |
|---|---|---|---|---|---|
| `presence` | See that I'm online | always | always | always | always |
| `clipboard` | Shared clipboard | always | never | never | never |
| `send` | Send me files, links and text | always | ask | ask | ask |
| `continue` | What I'm working on, to go on with it there | always | never | never | never |
| `notifications` | Show and answer them | once | never | never | never |
| `settings` | Settings and themes, after someone has chosen that on both | always | never | never | never |
| `chat` | Write me messages | always | always | always | always |
| `print` | My printers | always | always | always | ask |
| `shares` | Folders shared with them | always | always | always | always |
| `sync` | Synchronized folders shared with them | always | always | always | always |
| `media` | See and control what is playing | always | ask | ask | never |
| `play` | Play sound and videos here | always | ask | ask | ask |
| `screen` | See my screen | once | ask | ask | ask |
| `control` | Pointer and keyboard | once | ask | ask | ask |
| `app` | Use an app together | always | ask | ask | ask |
| `manage` | Administrator tasks, see [below](#help-and-management) | never | never | never | never |
| `shell` | Terminal, apps and all files | once | never | never | never |
| `agents` | Agents | once | never | never | never |
| `search` | Search my files | once | never | never | never |
| `store` | Keep their backups here | always | ask | ask | ask |

The columns say what these people may do on my device. A household or team is like friends, except that `print` is `always`.

`shell` for others always names another user of the computer (`as = "guest"` in the grant), never that of its owner.

Everyone else can only ask to be a contact, or use one of these, which end by themselves and make nobody a contact:

- **Receive from Anyone Nearby**, for 10 minutes: only `send`, always asked, and both see the same digits.
- **Guest pass** (`?invite purpose=guest features= until=`): a QR code for `play`, `print` or `send` on this device, at most until the end of the next day.

A **shared device**, such as a TV or a printer server, can belong to a family instead of an account. It then counts as an adult of it without any say. Its members may always use `play`, `media`, `print`, `send`,
`shares` and `sync` there, and `control` a TV. Everything else is up to the organizers, who can answer for it from their own devices.

A device without a screen can't ask anybody. What is `ask` there is asked on the confirmed devices of its owner, and what is `once` can be answered with the passphrase.

A device is one *user on a computer*. If several people use one, each has their own `byo-devices`, keys and account. `computer` in `linked-device` is the same for them.

No grant can change these: clipboards that are `secret`, passwords, `permissions.toml`, `rules.toml` and `devices.toml` never leave a device. A peer can't press what
has `only-people`, nor answer questions of `byo-permissions`. Nothing that is received is opened by itself.

If a grant changes, open streams that it no longer allows are closed. After two refusals within an hour, a peer isn't asked about again for an hour. Devices lists who was refused, with *Allow…*.

### New devices, and the passphrase

Being in the account isn't enough to control other devices. Each device decides by itself which others it has *confirmed*, and tells no server.

- **Adding a device always needs another one.** Someone who signs in on a new device, also with the right email and password, gets “Approve this on another device”, which shows the name of the new one
  and the same six digits. There is no way around that except getting back in, for when no other device is left (“I Don't Have My Other Devices”).
- A device that was approved like this is confirmed for all that is `always`. What is `once`, such as `shell`, `screen`, `control`, `agents` and `search`, needs an answer for
  this device first, on the one that would be controlled. While a device is added, each side has checkboxes for that, “Without asking, “Laptop” can:” *Use files, apps and the terminal*, *See this screen* and *Control
  this device*. All are off at first. Everything that wasn't chosen is asked about like what apps want, by `byo-permissions`: *Allow*, *Allow Once* or *Don't Allow*.
- **After getting back in, each device has to rejoin in person.** The recovered account begins with the new device alone. All others show “Ana's account was recovered on “New Laptop””, with *Rejoin…*, *Not Now* and *This
  Wasn't Me*. Until someone has chosen *Rejoin…* on a device itself, it gives the new one nothing: no clipboard, no settings, no old messages, no control. The passphrase doesn't help here, nor does any other
  device. Those that haven't rejoined go on trusting each other as before.
- *This Wasn't Me* blocks the new device there, tells the others that are still together, and offers to go on with a new recovery key and password. As a thief could press that on a stolen device, too, it decides
  nothing for others.
- People who are linked see “Ana's account was recovered. Check with Ana”. She isn't verified for them anymore, and what they allowed her is `ask` until they have compared the digits again. In shared
  groups, she stays a member, but isn't an organizer until another one confirms that.

*In person* means at the device: the question is `only-people`, can't be pressed with the pointer or keyboard of someone who is connected from elsewhere, isn't in pictures of the screen for them, and asks for the password (or
whatever unlocks the screen) of this device. If it has no password, a button has to be held for three seconds. If it has no keyboard, such as a TV, it
shows digits that are entered on a device next to it: whoever can read them is there. One without a screen has the command `byo-devices confirm`, which only works for whoever may administer it.

Some things ask for the password of the device one is *at*, so that somebody who has picked up an unlocked phone can't do them: removing other devices, ways to get back in, roles in groups, who may manage something,
and the passphrase. New ways to get back in count after a day, and any other device can refuse them until then.

The **passphrase for remote access** is a way to answer from afar what is `once`, for devices that were approved. It is optional, offered when someone turns on remote access, and is one for all devices of the account. So even if somebody
takes over the server and gets a device into the account, they can't log in to a computer, see its screen or type on it.

- It is never sent anywhere, neither to a server nor to the device that asks for it. Both sides only prove to each other that they know it (Argon2id, then SPAKE2, tied to this
  connection). So a device that only pretends to be the computer learns nothing.
- Each device keeps what it needs to check it in its keyring, with a salt of its own. It gets that from a confirmed device, never from the account, so a device that isn't confirmed can't
  try out passphrases by itself.
- After 5 wrong ones, that device can't try for an hour, then twice as long each time, and all devices are told. One can always answer at the computer itself.
- By default it is asked once for each device. “Every time” and “after 30 days” are possible, as is “only at the computer itself”.
- It isn't the password of the account or the computer, and one that is the same as that of the account is refused. If it is forgotten, a confirmed device sets a new one.

**Reading backups after losing everything:** a device that stores backups of one's own others can allow in advance that a recovered account reads them, with `backup-recovery`: `never` (at first), or after 0, 1, 3, 7 or 14 days. With `never`,
the new device has to be confirmed there first, like any other. It is chosen at that device, or from a confirmed one that may manage it or open a terminal there, with the password of the device someone is at. Turning it off needs none.

- The device that stores them counts the time itself, from when the new device has first asked, and only while it is on and awake. So a restart, sleep or a wrong clock can only make it longer. What was chosen when it began counts, but turning it off ends it.
- It tells all devices from before, and any that is confirmed can refuse until the new device is confirmed. That holds for this recovery, also if the setting changes later.
- After that, the new device can read the encrypted backups of this account there. It can't write, delete or list anything else, use another service, or see backups of other people. What it reads is only opened by the keys of the account,
  which it has from getting back in.
- Whoever takes over an account gets the same. So the shorter the time, the more it matters that one of the devices is looked at now and then. With 0, nobody can refuse in time.

**Lost devices:** any own device can let another one ring, lock it with a message, and sign it out, which deletes its keys and everything that is synchronized there as soon as it is online. To erase it entirely has to have been
allowed on it before. `?replace-device old=` gives a new device the grants, folders and backups of an old one, which is removed.

What it doesn't protect: backups and folders stored elsewhere are opened by the recovery key, as they would be lost otherwise. “Also require it for backups” changes that, with a clear
warning that they are lost with the passphrase.

### Help and management

What only people at a device may press (`only-people`: permissions, administrator tasks, questions about safety) can't be pressed from elsewhere, whoever is connected. There are two exceptions, which someone has
to allow at the device first.

**Help**, while someone is there:

1. Whoever needs help chooses *Get Help…*, and a person or a short code. That gives `screen`, and nothing else. If the helper wants to control the device, there is a second question for that, once they ask.
2. If the helper meets something that needs more, they press *Request Administrator Access*. The person sees “Allow Sam to make administrator changes?”, with *Only This Once*, *For This Session* and *Don't Allow*,
   and enters the password of the device. The helper never sees or gets that password. Later, if they aren't an administrator of the device themselves, someone who may manage it agrees on their own device instead.
3. While it lasts, the frame of the screen is colored, and the menu bar says “Sam can make changes”, with *Stop*. It ends with the session, when the screen locks, or after an hour.
   With *Go On After a Restart*, the helper will be able to come back once within 30 minutes. That isn't there yet.

**Management**, without anyone there, for one's own servers, a parent's computer or those of a team:

- The feature `manage` is `never` for everyone, also for one's own devices, until it is turned on at the device itself: *Allow Management By…*, a person, a device or the role `administrator` of a group.
  In a team, someone with that role can also hand out a code to enter when a device is set up.
- It allows a session with administrator rights, also while the device is locked (the screen then shows only that it is being managed), and a list of tasks without a screen: `status`, `updates`,
  `restart`, `install`, `logs` and `lock`. Commands and settings aren't among them, as they could change who may manage it. `byo-devices manage <device> <task>` does them for scripts and several devices at once.
- Setting up a child's device asks whether the adults may manage it, and suggests it. The tasks `status` and `updates` can be allowed for scripts, without anyone there. All others need a session.
- Each session needs the passphrase for remote access, or a security key at the device of the administrator. It is valid for 15 minutes without use.
- The device shows who manages it, in Settings > Help and Management, and that can be ended there by an administrator of the device.

Every such session is in a log on the device, with who, when, and which tasks. The person can read it, and an administrator from afar can't delete it.

Even then, some things need someone at the device, as they could make access permanent or reach everything else: confirming devices after an account was recovered, who may manage it, the passphrase, the log, and
showing saved passwords. They are `only-people=here`.

**How it works:** the compositor marks events from elsewhere with `remote`, and the orchestrator holds those back for `only-people`, unless there is an `elevation` object for the pointer and keyboard they come from. Only
`byo-devices` can make one, and it always has an end. Tasks that need `root` go through polkit with the user of the device, or a helper that only knows these tasks, never through a general way to get `root`.

### The firewall

What a peer asks daemons goes through the orchestrator like anything else. A stream of the service `objects` is an ordinary client of it, a process called
`app-peer-<feature>_<group>[-<role>]_<device>` (`family-child` and so on, if there are roles) that `byo-devices` starts, and its profile `peer-<feature>` only has the rules for this
feature. So Firewall shows it, people can add rules such as `[[match]] process = "app-peer-*_friends_*"`, and
a mistake in `byo-devices` doesn't open more than one feature. The process (`byo-devices-pipe`) also leaves out what is `secret`, and answers `!ping`.

A daemon that wants something from another device writes ordinary commands into such a stream, such as `#observe notification`, and gets what is there now, also
after each new connection.

## Messages

A conversation is with a person or a shared group, whose members are always those of the group. `byo-messages` keeps it on all devices of the account.

- Each message is encrypted for every device of everyone in the conversation, including one's own. If a device is online, it gets it directly, or else through the mailbox.
- **One-time keys:** the mailbox gives a new `box` key for each message, which the device that gets it deletes after reading it. So someone who takes a device later
  can't open what was recorded before. Devices leave signed sets of such keys at the mailbox, and one that is exchanged weekly for when they run out.
- Messages are signed, so the author is certain, but a recipient could also prove to others who wrote something.
- They have an ID from the device and a counter, and refer to the newest ones that the author knew. Everybody sees the same order, whenever they arrive.
- Edits, reactions and deletions are messages, too, which only count from the same author (reactions from anyone). Deleting can only ask the devices of others to delete.
- Files go through `byo-transfer`. Links aren't loaded for a preview, as that would tell a server who reads it and when.
- Read receipts and “is writing” can be turned off. Then one doesn't see those of others either.
- Someone who isn't a contact can't write. A child can write with members of the family, and with people an adult has allowed.
- What someone writes is data, never commands. The server only knows which mailbox got how much, and when.

It only reaches people who use BYO/OS. All others can get and send files with a link in a browser, see `byo-transfer`.

## Connections

One QUIC connection for each pair of devices, however many things use it. iroh finds a direct way through routers, or goes over a relay on port 443, and
changes from Wi-Fi to a mobile network without a stream noticing. We add:

- **Sleep**: iroh doesn't notice it. If the clock that goes on during sleep is ahead of the one that doesn't, the endpoint is made anew. The same if it says it is
  online, but reaches nobody for 10 s.
- **Local network**: devices are found with mDNS, and advertised with their key and name only for 10 minutes if someone wants that. Otherwise, only with tags that
  contacts and own devices can recognize (a hash of its key, which only they know, and the time, new every 15 minutes). Both dial, which opens firewalls on both sides.
  - Others in the network see that a computer with BYO/OS is there, and its address and UDP port, but no name or key. The port stays the same so that devices find each other after a
    restart. So someone who watches several networks can guess from it that it is the same computer.
  - Whoever has known the key once can recognize the device in networks where both are: also a device that was removed, a person who was, or someone who was in the same network
    while it was visible with its key. They only learn that it is there.
  - Someone who hides whether they are online still says the tag, as their own devices have to find them.
  - A firewall may block mDNS (UDP port 5353). See [`DAEMON.md`](DAEMON.md).
- **Trying again** after 0, 1, 2, 5, 15 and 60 s, and at once if the network changes.
- **Metered networks**: nothing of the class `bulk` without asking. One can allow it for a network, with a limit for each month.
- **Sleep of others**: `?wake device=` has another own device in the same network send Wake-on-LAN.
- **Proxies**: the way to a relay or server is only a tube. It uses the proxy of the system, and may have any TLS 1.3. The rules for algorithms are for the connection between devices, which is inside.

### Streams

The first frame of a stream is a header, all frames are a length (`u32`, big endian) and JSON:

```
→ {"v":1,"feature":"clipboard","service":"objects","class":"normal","args":{}}
← {"asking":true}                         (only while someone is asked)
← {"ok":true}   or   {"error":"denied"}   (unknown, locked, busy, offline, asleep)
```

After that, it is up to the service. Unknown fields are ignored. `class` is the priority: `input`, `live`, `normal` or `bulk`.

### For daemons

Whoever wants to use this asks for a pass first, so the firewall decides who may:

- `?pass 0 devices:link device=<id> feature=clipboard service=objects` → `socket=<path> token=…`, which opens one stream.
- `?serve 0 devices:link service=transfer` → `socket=<path> token=…`, which gets all streams of this service, as long as the connection to the socket lives.

`byo_peers` has the rest: `Pass::open()` gives a socket that can be read and written, `Server::next()` the next stream, with who it is from: device, person,
group, feature, and whether it is one's own. With `datagrams`, a stream is made of frames instead: a kind (`u8`), a length (`u32`), then the data. Kinds are 0
for bytes that arrive in order, 1 for datagrams, which may be lost, and 2 for what is known about the way there: `{"rtt":23,"loss":0.01,"rate":8000000,"largest":1150,"relayed":false}`.

Programs that only know files and pipes use `byo-devices-pipe <device> <service>`, such as `ssh` with `ProxyCommand`. This way only leads to `shell`, which
asks for a key of its own.

## Objects

- `linked-device <id>`: `name`, `kind` (`laptop`, `desktop`, `phone`, `tablet`, `tv`, `server`), `system`, `own`, `this`, `shared`, `person`, `state` (`online`, `asleep`,
  `offline`), `way` (`local`, `direct`, `relayed`), `rtt`, `seen` (seconds since 1970), `services` (those that it has), `computer` (the same for all
  people on one), `manage` (the tasks one may do there), `lost` (`waiting`, `locked`), `erasable`, `backup-recovery`.
- `linked-person <id>`: `name`, `groups`, `contact`, `verified`, `state` (`asked`, `asks`, `accepted`, `blocked`), `address`.
- `linked-group <id>`: `name`, `kind` (`family`, `household`, `team` or `list`), `shared`, `role` (one's own), `state` (`invited`, `member`).
- `group-member <id>`: `group`, `person`, `role`, `state` (`invited`, `member`), `by`. Only for shared groups; lists are in `groups` of a person.
- `group-question <id>`: `group`, `child`, `what`, `about`, for adults.
- `link-account account`: `state` (`none`, `ready`, `removed`), `name`, `server`, `server-state`, `recovery` (`none`, `devices`, `people`, `kit`: the ways there are), `visible` and `receiving` (until when), `recovery-wait` (days), `signed-out`
  (a flag with `state=removed`, only if another own device did that).
  `near` is the ID that this device has for strangers nearby, as a `nearby-device`.
- `nearby-device near-<key>`: `name`, `kind`, and the flag `receiving` while it takes files from anyone. `<key>` is that of its connection, so nobody else can have this ID.
  `?pass device=near-<key> feature=send` leads to it. What comes from a stranger has `device=near-<key>`, `group=nearby`, `ask` and no `person`, and only ever is `send`.
- `link-manager <id>`: `to`, `name`, `scripts`. Who may manage this device.
- `help-session <id>`: `name`, `state` (`waiting`, `active`), `control`, `elevated`.
- `link-change <id>`: `what` (`password`, `people`, `kit`), `device`, `until`. A new way to get back in that doesn't count yet.
- `link-refusal <id>`: `device`, `feature`, `time`.
- `backup-source source-<device>`: a device from before the account was recovered, which may have backups: `device`, `name`, `state` (`online`, `offline`), `reading` (`never`, `possible`, `waiting`, `ready`, `refused`), `days`, `until`.
- `elevation <id>`: `seat`, `until`, see [`PERMISSIONS.md`](../../system/orchestrator/PERMISSIONS.md#only-people).
- `link-invite <id>`: while pairing: `purpose` (`device`, `person`, `child`), `way`, `code`, `text`, `digits`, `name`, `state` (`waiting`, `name`, `compare`, `asks`, `done`, `failed`), `error`, `until`.
  In `name`, neither device has an account yet: the one with the flag `found` asks for a name and sends `?create-account`, and the other one waits. `asked`: `byo-devices` asks
  about it in an alert, so the app doesn't. `confirmed`: someone here has agreed, and the other side hasn't yet.

- `permission-question question<number>`: whether a device can use something here, which `byo-permissions` shows and answers with `?decide`, see [`DAEMON.md`](DAEMON.md#who-asks).

Requests to `devices:link`, only for programs with the profile `devices`:

- `?create-account name=`. `?recovery-kit` (text of the QR code and words) after asking for the password. `?trust person=`, `.distrust person=`,
  `?recover` on a new device (→ `digits`), `?help-recover person= digits=` on that of a trusted person.
- `?recovery-wait days=`. `?backup-recovery device= days=never|0|1|3|7|14`, `?read-backups device=`, `?refuse-reading device=`.
- `?invite purpose= way=` → `invite=<id>`. `?join text=|code=|device=` → `invite=<id>`. `?confirm invite= allow=` and `?cancel invite=`.
- `?remove device=|person=`, `?rename device= name=`, `?block person=`
- `?create-group kind= name=`, `?invite-member group= person= role=`, `?join-group group=`, `?role group= person= role=`, `?leave-group group=`,
  `?remove-member group= person=`, `?answer-child question= allow=`, `?limit child= what= answer=`.
- `?group name= id=` (lists), `?put person= groups= contact=`
- `?grants to=` → `grants` (JSON), `?grant to= feature= answer= until=`
- `?set-passphrase` (the text is asked for by `byo-devices` itself, in a sheet that is `only-people`), `.forget-passphrase`, `?confirm-device device= allow=` on the device that is asked.
  `?pass` can answer `error=unconfirmed`, with `passphrase` if that would help; `byo-devices` then asks for it.
- **Help:** `?get-help person=|way=code` → `code`, `until`. `?give-help code=`, `?end-help session=`. `?request-elevation device=`.
- **Management:** `?allow-management to=|code= scripts`, `?forbid-management to=`, `?setup-code group=` → `code`, `until`. `?manage device= task= app=` → `text`.
  `?management-log` → `log` (JSON: `[{"who","time","did":[…]}]`). `?allow-erase on=`. `?confirm` has `manage=` for a child's device.
- **Devices:** `?replace-device old=`, `?wake device=`, `?lost device= do=ring|lock|sign-out|erase|found message=`.
- **Guests:** `?receive-nearby seconds=`, `?invite purpose=guest features= until=` → `invite`.
- **Links for everyone:** `?web-drop bytes= until= uses= ask` → `url`, `id` and `key` for a place on the own server that is as large as that, which any
  browser can open. `byo-transfer` encrypts what is in it. Errors: `no-server`, `offline`, `full`.
- `?group-devices group= devices=`, `?forget-refusal refusal=`, `?refuse-change change=`, `?rename-account name=`, `?delete-account`.
- `?seal purpose=backup text=` → `sealed=` (base64), for up to 32 KB of text, for the devices of the account and its recovery key. `?unseal purpose= sealed=` → `text=`. The purpose is a part of what is sealed.

Where the password of the device is needed, `byo-devices` asks for it itself, and answers `error=cancelled` if someone closes that.

- `?server address=`, `?visible seconds=`, `?pause on=`

## Networks go away

What each service has to do by itself, as a connection only survives about 30 s without a network:

| | |
|---|---|
| Files, backups | Go on where they were, also after both have restarted |
| Clipboard, what can be continued | Are gone. Nothing older is pasted instead |
| Notifications, settings | Are compared on the next connection |
| Pointer and keys | Everything is released after 500 ms without news |
| Sound, video | Late parts are left out. Players pause after 2 s, and go on if it is back within 30 s |
| Terminals, apps | The far side keeps them, as `byo-remote` already does |

What is waiting always says for what: “Waiting for Ana’s laptop”, never just “Waiting”.

## The server

`byo-devices-server` is one program with one file of settings, for a small computer or a rented one. We can run one, and so can anybody else. An account names the servers it uses,
can have several, and can move to another one without anybody having to be added again.

| Part | What it is for |
|---|---|
| Finding a way (what STUN does) | Tells a device under which address others see it, so that two behind routers can connect directly |
| Relay (what TURN does) | Passes on encrypted packets if there is no direct way. Port 443, so that it works in hotels, too |
| Addresses | `ana@example.org` leads to an account (WebFinger). First come, first served |
| Accounts | Keeps the signed logs of accounts and groups, so that a device that was off gets them |
| Mailbox | Sealed messages for devices that are off, for 30 days, and one-time keys |
| Meeting point | For short codes |
| Getting back in | Pieces, waiting times, and email if someone has set that up |

The relay and the way there are those of iroh, which does the work of STUN and TURN with QUIC. A separate TURN server isn't needed.

- **Signing in is done with the keys of a device.** There is no password for daily use, and the server can't add a device to an account, as others check its log themselves.
- **Who may have an account** is up to whoever runs it: `open`, `invited` (with links that `byo-devices-server invite` makes) or `closed`. The relay can be limited to accounts of this server and
  whoever they connect to.
- Limits for each account (storage, traffic of the relay, messages) and for each address someone comes from.
- Certificates by itself with ACME, everything in one folder with SQLite, `backup`, `check` and `status` as commands, a page with its state only for the local computer, and no logs with addresses of people
  for longer than a day.
- Email needs an SMTP server in the settings. Without one, that way back in isn't offered.

## What a server can see

Addresses, which keys talk to each other, when and how much. It can hold back messages. It can't read anything, or add a device (unless it guesses
the password of someone who has chosen to get back in with one). Whoever takes over
its name can give the wrong account to a *new* contact, which is why these say “not verified”, but never changes an existing one.
