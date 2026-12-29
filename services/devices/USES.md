# What people want to do, and what would stop them

A walk through ordinary situations with the rules of [`CONNECTED.md`](CONNECTED.md). Where a rule would have stopped someone for no good reason, it was changed. *Now* means that it belongs to the first
version, *later* that nothing in the design stands in the way.

## Starting

| Someone wants to | What would have stopped them | Decision | |
|---|---|---|---|
| Just connect their two computers | Having to make an “account” first | Pairing two devices makes it in the background. The word only appears when it matters, such as for a server | now |
| Connect two devices that both have an account already | A device is in one account | “Move this device to Ana's account?” Contacts, groups and folders come along, and the old account ends if it is empty | now |
| Do it without a camera, or on a device without a screen | A QR code | Digits on both, a text to paste, or `byo-devices join` in a terminal | now |
| Use a new computer instead of the old one, or install the system again | It is another device, so grants and folders are gone | *Replace a Device…*: the new one gets the grants, folders and backups of the old one, which is removed. Others have to agree only to what is `once` | now |
| Restore a backup on a second computer, or copy a virtual machine | Both would have the same keys | Keys aren't in backups. If a device notices that someone else has its key (its own operations that it doesn't know), it makes a new one and asks to be added | now |
| Use an old device that wasn't updated for a year | An unknown suite is an error | It says “Update this device to connect it”, and stays in the account | now |
| Stop using all of this | Nothing said how | *Delete Account…* on the devices and at the server | now |

## Several people, one device

| Someone wants to | What would have stopped them | Decision | |
|---|---|---|---|
| Share a computer with the family, each with a login | A “device” was the whole computer | A device is one *user on a computer*. Several can run at the same time, and are shown as one computer with several people | now |
| Reach a computer where nobody has logged in, or after a restart | `byo-devices` runs for a user | For management, there is a second one for the system, `byo-devices --system`, which only knows `manage` and `wake`. Everything else waits for a login | later |
| Let everybody use the TV in the living room | It asks each time, and has no owner who could answer | A shared device has its own column: members may always play, control playback, print and send there. Organizers decide about the rest | now |
| Set up a TV that has no keyboard, only a phone as its trackpad | What is `only-people` can't be pressed from elsewhere | It shows digits, which are entered on the phone. Whoever can read them is in front of it, as pictures for others never have them | now |
| Confirm something on a device that has no password | “asks for the password of this device” | Then a button has to be held for three seconds | now |

## Others

| Someone wants to | What would have stopped them | Decision | |
|---|---|---|---|
| Send a file to someone nearby whom they just met | Only contacts can send | *Receive from Anyone Nearby* for 10 minutes. Both see the same digits, and nobody becomes a contact | now |
| Send something to a friend in a café | Devices are only advertised with their name if someone wants that | Contacts recognize each other in any network, by tags that change every 15 minutes and that say nothing to anybody else | now |
| Show slides on a screen in a meeting room, or have a guest print | Only contacts can ask | *Guest pass*: a QR code or digits on that device, for `play`, `print` or `send`, until the end of the day | now |
| Send a photo to someone with an iPhone, Android or Windows | They need BYO/OS | *Send with a Link…*: a page that a browser can open, with the key in the part of the address that servers don't get. Also the other way, *Ask for Files…*. Nearby, [LocalSend](https://localsend.org), which exists for all systems | now |
| Use their phone, which has another system, for the clipboard, notifications and as a trackpad | There is no app of ours for it | [KDE Connect](https://kdeconnect.kde.org) has apps for Android and iOS. Such a phone is a `linked-device` with fewer features. It doesn't have our algorithms, so it only gets what someone turns on, and never `shell`, `control` or `manage` | next |
| Move the pointer to a Windows laptop from work | It needs `byo-reach` | [Deskflow](https://github.com/deskflow/deskflow) as a component, behind the same `screen-neighbor` objects | later |
| Play on a TV or loudspeaker by others | It needs `byo-together` | Google Cast and AirPlay receivers as places to play, where that is possible without their keys | later |
| Write with people who don't have BYO/OS | The same | Not with Chat. Mail stays the way to them. Matrix would be the one to look at | open |

## Other people's computers, servers and storage

| Someone wants to | What would have stopped them | Decision | |
|---|---|---|---|
| Use a NAS or small server without a desktop | The daemons need the orchestrator, and questions a screen | The orchestrator runs without a compositor, with `system-server.toml`. Questions that are `ask` go to the confirmed devices of its owner | now |
| Give a friend a login on a computer | `shell` was the owner's own user, with all files | It can be given to a person, but then has to name another user of the computer. The app offers to make one | now |
| Use a computer that is asleep | It isn't online | Another own device in the same network that is awake wakes it (Wake-on-LAN). Where nobody is, it says that it can't | now |
| Run scripts and jobs between their own servers | The passphrase needs someone to type it | An answer for this device, without an end, is enough. `manage` always needs someone, except for `status` and `updates` if allowed by name | now |
| Have a folder that is there when the other person's laptop is off | Someone who has it must be online | A server or NAS that only has it encrypted | now |

## Work, school and help

| Someone wants to | What would have stopped them | Decision | |
|---|---|---|---|
| Be in a team without showing it their private devices | Members would see the whole log of the account | One chooses which devices a group knows. The others see only that there are more, with neither names nor kinds. Names in the log are encrypted for the account | now |
| Have a computer that belongs to the company | It would belong to the person | A device can belong to a team, and a person uses it. When they leave, it stays, and their account is signed out of it | later |
| Get help, but isn't an administrator on this computer | The password that is asked for | An administrator who may manage it can agree instead, on their own device, with the passphrase or a security key | now |
| Get help with an update that needs a restart | Help ends with the session | “Go on after a restart”, once, for 30 minutes, if the person chooses it | now |
| Help a parent far away, again and again | Someone has to be there each time | Management, turned on once at their computer | now |
| Set up a child's device | `manage` is `never` | Setting it up asks whether the adults may manage it, with yes as the suggestion. The child sees it | now |
| Grow up | Children can't leave | An organizer changes the role, the account belongs to them alone then, and pieces that adults had are void. At 18, all are asked by themselves | now |

## When something is lost

| What happens | What would have stopped them | Decision | |
|---|---|---|---|
| A phone is lost or stolen | It could only be removed | *Lost Device…* on any own device: ring, lock with a message, and sign out, which deletes its keys and what is synchronized. Erasing all has to have been allowed on it before | now |
| A thief has an unlocked phone | Any device can remove the others and change the ways back in | Removing others, the ways back in, groups, `manage` and the passphrase always ask for the password of the device first. Changed ways back in count after a day, and a shorter waiting time only once the old one has passed. Others can refuse | now |
| A phone is lost while traveling, and everything else is at home | A new one needs approval | A trusted person or email, as before. Devices at home have to be confirmed there; somebody in the household who can unlock them can do that | now |
| Everything burned, and the backup is on a NAS far away | It has to be confirmed in person | Whoever is there does it. For places where nobody is, one can allow in advance to only *read* one's own encrypted backups after 0 to 14 days, if no other device refuses. It is off at first, and a row on the page of that place in Backups | now |
| Someone has died | Nobody can get in | Their trusted people can, as after any loss. Without any, nobody can, and the app says so when one has none | now |
| The server of the account is shut down | Its piece for getting back in is gone | Devices notice after a week, and make new pieces with the next server | now |
| A stolen device tries passphrases, so nobody can use them for an hour | Tries were counted for all together | They are counted for each device that tries | now |
| Someone refused by mistake | “isn't asked again” | One can ask again after an hour, and everyone who was refused is in Devices, with *Allow…* | now |

## Networks

| Where | What would have stopped them | Decision | |
|---|---|---|---|
| At work, where a proxy opens all TLS, or only allows HTTPS | “X25519MLKEM768, and nothing less” | That is about what is *between devices*. The way to a relay or server is only a tube, with any TLS 1.3 or a proxy of the system. What is in it is still protected by our own | now |
| In a guest network that keeps devices apart | mDNS doesn't get through | The way over the relay, if there is a server | now |
| Without any network, such as on a train | Nothing works | One opens a hotspot, and the other gets in with the same QR code | later |
| With a connection that is always metered | `bulk` always asks | One can allow it for a network, with a limit for each month | now |

## What stays impossible, on purpose

- Doing on someone's device what is `only-people=here`, from afar, also for administrators, organizers and parents.
- Seeing someone's screen, files or messages without it being shown there.
- Getting back in without another device, trusted person, email or kit. A server that could do that could also let others in.
- Turning off encryption to connect something that doesn't have it. Such devices get fewer features instead.
