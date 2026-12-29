# byo-link

Accounts, pairing, grants and messages of connected devices, without a network, a clock or files: the daemon ([`byo-devices`](../../services/devices/CONNECTED.md))
and the server give it the time and the bytes, and it says what follows. What there is to call is in [`API.md`](API.md).

## Keys

Each device has a key to sign (ML-DSA-87 with Ed25519), one for its connections (Ed25519, as iroh wants it), and one that others encrypt for (ML-KEM-1024 with
X25519). The recovery key signs with SLH-DSA-SHAKE-256s and Ed25519, and is a seed of 32 bytes. Two algorithms always both have to be right. Every public key,
signature and sealed message begins with the number of its suite. An unknown one is an error, and there is never a way back to an older one.

IDs are hashes, so they stay short. A device keeps the ID of its first key when it gets others.

Whatever is signed or encrypted says what it is for, so nothing can be used in another place. It has exactly one form (`wire.rs`): fixed sizes, big endian, lengths
first, nothing left over. JSON is only around it.

## The log of an account

An account is a set of signed operations, each with the hashes of those that its author knew. The ID of the account is the hash of the first one. Everyone who has the
same operations comes to the same state, in whatever order they came, so a server can only hold something back.

- An operation is allowed if its author was in the account and wasn't `shared`, judged by what came before it.
- Removing a device also takes back what it has done that whoever removed it didn't know. If two remove each other, both are gone. If a device exchanges
  its keys, nothing counts that was signed with the old ones later.
- Of two changes at once, the one with the lower hash counts.
- There is a key that all own devices have, for backups and mailboxes. Whoever sees that someone who is gone has it makes a new one (`tidy`).

The recovery key can only do one thing: begin a new **era**, with one device and another recovery key. Nothing in one era changes another one. So a
stolen recovery key takes nothing away from the devices that are there. Each of them stays in its era until someone in front of it says “It’s Mine” (`rejoin`, `enter`), or
“This Wasn’t Me” (`refuse`). For the devices of other people, an era counts after the digits were compared (`People::confirmed`). Until then, all of that
account is `doubted`, and can at most ask.

## Pairing

First, both sides make sure that nobody is in between:

| | How | Limits |
|---|---|---|
| Text or QR code (`byo1:`) | Both prove that they know its 16 random bytes | 5 minutes, once |
| Code (`7421-guitar-orbit`) | SPAKE2, and a proof from both. Whoever typed it goes first | 5 minutes, once, 3 wrong ones |
| Near | Both show six digits. Whoever begins is bound to a number before it knows the other one | 5 minutes |

The proofs are about both devices, both ends of the connection, and whether this is for a device or for a person. Then both say who they are, and someone agrees on each side. A new
device sends its certificate and gets the log; persons send their logs to each other. Links can't add devices, and people who have come with one aren't `verified`.

If neither of two devices has an account, whoever has shown the code (or was found nearby) makes one, and says so. The other one waits, and refuses to be told that by
anyone but that side, so there are never two accounts. Then it goes on as if that one had always been there, and both sides are asked.

With pieces of the recovery key (`recover`), it is the same as near, with a mailbox in between, and the answer is encrypted for the keys that the digits are of.

## Shared groups

A group is a log like that of an account, with accounts as members. The log says itself which devices sign for them, so everyone comes to the same state without knowing the accounts of the others.

- Joining and becoming a child need an own `accept`. Everything else is up to organizers. If there is none left, all adults may do that.
- Whoever loses a role, or is removed, also loses what they did with it meanwhile (`Also` in `history.rs`). Taking another role doesn't bring back someone who was removed at the same time. If two remove each other, both stay, as adults: other than with devices, there is no thief who has to get out at any price.
- At the same time, what is stricter counts: the role that may do less, the stricter limit, and “no” if one adult says yes and another one no.
- Someone who got back in to their account comes back with an invitation of an organizer, which replaces all of their devices. So a family should have two.
- A group knows devices without their names, and only those that a member has chosen. A membership only counts for these.
- What a child may do is decided on its own devices, which know from their account that it is one, also before they have the group. Until then, others get nothing.

A device that a team has set up **watches** the group without being in it. Its log can be old: somebody who isn't an administrator any more could manage it until it hears of that.

## Elevation, guests and changes

Whoever helps or manages gets an `Elevation` for one session, which always ends. Everything done with it is in a journal, in which each line has the hash of the one before. Someone who can write the file can make up a whole new one, so
the other device keeps the end of it.

Guests have a text of their own kind, which never leads into an account or to the people that someone knows. Codes to set up devices are the same. Both only have a secret of 16 random bytes, and the proof of it only works between two devices.

A new way to get back in counts a day after a device has heard of it, by its own clock. Whoever can set the clock of the device that keeps it gets around
that, which only administrators of it can.

## Notes

What someone has noted about others is the same on all of their devices. Each entry has a stamp with the time, and the later one counts. Entries from more than 5 minutes in the future wait, so a clock with a wrong
year can't win for years. Grants are entries, too. But what can do the most (`Feature::is_decided_here`) can only be forbidden this way, not allowed.

## Limits

1024 operations in an era, 64 devices, 16 eras, 12 MB for an era, 1 MB for a frame, 15000 notes. A group has 2048 operations, 64 members and 128 devices, in 24 MB. A quarter of an era, and of a group, is kept for removing devices and new keys.
Only at these limits can it matter in which order something came.
