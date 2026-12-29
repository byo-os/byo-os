# byo-link: what it has

The names and formats are those of [`CONNECTED.md`](../../services/devices/CONNECTED.md). Nothing here waits, reads a clock or a file, or
sends anything. All functions that need the time get it. How things work and why is in [`LINK.md`](LINK.md).

## IDs (`byo_link::{DeviceId, TransportId, BoxId, AccountId, GroupId, OpHash}`)

32 bytes each, in the public field `.0`. As text (`Display`, `FromStr`, serde) they are a letter (`d`, `t`, `b`, `a`, `o`) and 52 characters of
`a-z2-7`, so the same text works as the ID of an object, in `devices.toml` (`device:d…`, `person:a…`) and in JSON.
`Copy`, `Ord`, `Hash`. `DeviceId` is the hash of the first `sign` key of a device, and stays the same if that is replaced. `BoxId` is the hash of
a `box` key. `TransportId(*endpoint_id.as_bytes())` is iroh's `EndpointId`, the only one that is a key itself.

```rust
pub enum Error { … }                       // byo_link::Error: Display (a sentence), std::error::Error, Clone, PartialEq
                                           // Error::Suite(u8): a suite that this version doesn't know
pub type Result<T> = std::result::Result<T, Error>;
pub fn plain_name(text: &str) -> String    // of a name from outside: one line, no invisible characters, at most 64 characters
```

## `keys`

Public keys, signatures and sealed messages are bytes that begin with the number of their suite. Keys for signing have 2.6 KB, signatures 4.7 KB,
`box` keys 1.6 KB. A signature with the recovery key has 30 KB and takes about a second, as does the first `public()` of one: do it in a thread.

```rust
pub const SUITE: u8 = 1;
pub struct SignPublic; pub struct BoxPublic; pub struct Signature;       // Clone (cheap), Eq, serde (base64)
impl SignPublic { fn from_bytes(&[u8]) -> Result<Self>; fn as_bytes(&self) -> &[u8]; fn suite(&self) -> u8; fn id(&self) -> DeviceId;
                  fn verify(&self, purpose: &str, message: &[u8], signature: &Signature) -> bool }
impl BoxPublic  { fn from_bytes(&[u8]) -> Result<Self>; fn as_bytes(&self) -> &[u8]; fn suite(&self) -> u8; fn id(&self) -> BoxId }
impl Signature  { fn from_bytes(&[u8]) -> Result<Self>; fn as_bytes(&self) -> &[u8] }

pub struct SignSecret; pub struct TransportSecret; pub struct BoxSecret;   // seeds, wiped when dropped. Clone
impl SignSecret      { fn generate() -> Self; fn public(&self) -> &SignPublic; fn sign(&self, purpose: &str, message: &[u8]) -> Signature }
impl TransportSecret { fn generate() -> Self; fn from_bytes(&[u8; 32]) -> Self; fn id(&self) -> TransportId;
                       fn to_bytes(&self) -> Zeroizing<[u8; 32]> }         // iroh::SecretKey::from_bytes(&secret.to_bytes())
impl BoxSecret       { fn generate() -> Self; fn public(&self) -> &BoxPublic }

pub struct DeviceKeys { pub sign: SignSecret, pub transport: TransportSecret, pub box_key: BoxSecret, … }   // Clone
impl DeviceKeys { fn generate() -> Self; fn id(&self) -> DeviceId;
                  fn renewed(&self) -> Self;                               // same ID and transport, new sign and box. For Log::new_keys
                  fn to_bytes(&self) -> Zeroizing<Vec<u8>>; fn from_bytes(&[u8]) -> Result<Self> }       // for a file with 0600

pub fn seal(from: &DeviceKeys, to: &BoxPublic, purpose: &str, message: &[u8]) -> Result<Vec<u8>>         // at most SEALED_MESSAGE bytes
pub fn open(with: &BoxSecret, purpose: &str, sealed: &[u8]) -> Result<Opened>
pub struct Opened;                                      // encrypted for us, but by whom has to be checked
impl Opened { fn claims(&self) -> DeviceId;             // who it says it is from: look for their key in the log
              fn verify(self, key: &SignPublic) -> Result<Vec<u8>> }       // → the message

pub struct RecoveryKey;                    // a seed of 32 bytes, wiped when dropped. Clone
impl RecoveryKey { fn generate() -> Self; fn from_bytes(&[u8; 32]) -> Self; fn to_bytes(&self) -> Zeroizing<[u8; 32]>;
                   fn text(&self) -> Zeroizing<String>;                    // `BYO-RECOVERY1:…` for the QR code
                   fn words(&self) -> Zeroizing<String>;                   // the same as 24 words
                   fn parse(&str) -> Result<Self>;                         // either of them
                   fn public(&self) -> RecoveryPublic }
pub struct RecoveryPublic { pub sign: RecoverySign, pub box_key: BoxPublic }

pub struct AccountKey { pub generation: u32, pub check: [u8; 32], … }     // Clone
impl AccountKey { fn seal(&self, purpose: &str, message: &[u8]) -> Result<Vec<u8>>;    // such as notes in a mailbox
                  fn open(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>>;
                  fn fits(&self, sealed: &[u8]) -> bool }                  // whether it was sealed with this key
```

## `channel`

The first thing on each connection, before any stream of a service: both send one frame and read one. iroh only knows an Ed25519 key.

```rust
pub enum Side { Dialed, Accepted }                      // whether we have dialed
pub struct Channel;
impl Channel {
    // `secret`: 32 bytes from conn.export_keying_material(&mut secret, channel::EXPORTER, b""). `peer`: conn.remote_id()
    fn new(me: &DeviceKeys, side: Side, secret: &[u8; 32], peer: TransportId) -> Result<(Channel, Vec<u8>)>;   // JSON to send, for one frame
    fn message(self, frame: &[u8]) -> Result<Peer>;     // the frame of the other side. After an error, close the connection
}
pub const EXPORTER: &[u8];
pub struct Peer { pub device: DeviceId, pub sign: SignPublic, pub transport: TransportId }   // Clone. Proven to have both keys.
                                                        // Whether that device is in an account: People::who, State::by_peer
```

## `account`

```rust
pub struct Info { pub name: String, pub kind: String, pub system: String }         // kind: see KINDS. What a device says about itself
pub struct Device { pub id: DeviceId, pub sign: SignPublic, pub transport: TransportId, pub box_key: BoxPublic,
                    pub name: String, pub kind: String, pub system: String, pub shared: bool, pub added: Added }
pub enum Added { First, Device(DeviceId), Recovery }     // how it came into the account, as the log shows
pub struct Server { pub host: String, pub relay: Option<String>, pub key: Option<TransportId> }   // relay: https URL

pub struct State { pub name: String, pub time: u64, pub era: OpHash /* the operation that began it */, pub devices: BTreeMap<DeviceId, Device>, pub removed: BTreeSet<DeviceId>,
                   pub recovery: RecoveryPublic, pub servers: Vec<Server>, pub key: Option<KeyState>,
                   pub refused: BTreeMap<OpHash, BTreeSet<DeviceId>> /* eras, and who has said “This Wasn’t Me” */,
                   pub managed: BTreeSet<GroupId> /* groups in which this is the account of a child, or was: for `group::Groups` */ }
impl State { fn by_peer(&self, &Peer) -> Option<&Device>;                   // all three have to be right
             fn by_transport(&self, &TransportId) -> Option<&Device> }     // only to know whom to expect, not who it is
pub struct KeyState { pub generation: u32, pub check: [u8; 32],
                      pub clean: bool,                  // false: someone who is gone has it, so `tidy` makes a new one
                      pub missing: Vec<BoxId> }         // who doesn't have it yet

/// What a new device signs, so that it can be added: that it wants to be in this era of this account (`state().era`).
pub struct Certificate { … }                            // serde, Clone
impl Certificate { fn new(keys: &DeviceKeys, info: &Info, account: &AccountId, era: &OpHash) -> Result<Self>;
                   fn device(&self) -> &Device; fn account(&self) -> &AccountId; fn check(&self) -> Result<()> }

pub struct Log;                                          // Clone
impl Log {
    // making
    fn create(keys: &DeviceKeys, info: &Info, recovery: &RecoveryKey, name: &str, time: u64) -> Result<Log>;
    fn add(&mut self, me: &DeviceKeys, new: &Certificate, shared: bool) -> Result<()>;      // fine if it is there already
    fn remove(&mut self, me: &DeviceKeys, device: &DeviceId) -> Result<()>;                 // with a new key. Also oneself: “Sign Out”
    fn remove_since(&mut self, me: &DeviceKeys, device: &DeviceId, last: Option<OpHash>) -> Result<()>;
                                                         // the same, but all it did after `last` is taken back
    fn update(&mut self, me: &DeviceKeys, device: &DeviceId, change: &Change) -> Result<()>;
    fn new_transport(&mut self, me: &DeviceKeys, new: &TransportSecret) -> Result<()>;      // then store `me` with it
    fn new_keys(&mut self, me: &DeviceKeys, new: &DeviceKeys) -> Result<()>;                // new = me.renewed(); then store `new`
    fn rename(&mut self, me: &DeviceKeys, name: &str) -> Result<()>;                        // the account
    fn set_servers(&mut self, me: &DeviceKeys, servers: &[Server]) -> Result<()>;
    fn tidy(&mut self, me: &DeviceKeys) -> Result<bool>; // after anything new arrived: a new key, or the key for who doesn't have it. True if it did something
    fn set_recovery(&mut self, me: &DeviceKeys, new: &RecoveryKey) -> Result<()>;   // do this after each removal, as the removed device had the
                                                         // old key, and when pieces are made anew
    fn recover(&mut self, key: &RecoveryKey, new: &RecoveryKey, keys: &DeviceKeys, info: &Info, time: u64) -> Result<()>;
                                                         // a new era with this device alone, and another recovery key. The log is seen from it then

    fn set_managed(&mut self, me: &DeviceKeys, group: &GroupId) -> Result<()>;               // right after accepting the role `child`

    // eras: see LINK.md
    fn eras(&self) -> Vec<Era>;                          // others than the one that the log is seen from, and those before it
    fn elsewhere(&self, &Peer) -> Option<OpHash>;        // a device that is only in another era: it gets nothing but Sync
    fn state_in(&self, era: &OpHash) -> Option<&State>;
    fn rejoin(&self, me: &DeviceKeys, info: &Info, era: &OpHash) -> Result<Certificate>;    // someone agreed in front of this device. A device
                                                         // of that era adds it, then: enter()
    fn enter(&mut self, me: &DeviceKeys, era: &OpHash) -> Result<()>;
    fn refuse(&mut self, me: &DeviceKeys, era: &OpHash) -> Result<()>;      // “This Wasn’t Me”
    fn view(&mut self, era: &OpHash) -> Result<()>;      // for accounts of others. `People` does it

    /// Whether one of these is signed by us, but not in our log: there is a copy of this device. Ask before inserting what others send.
    fn is_from_a_copy<'a>(&self, me: &DeviceKeys, operations: impl IntoIterator<Item = &'a [u8]>) -> bool;

    // reading
    fn account(&self) -> AccountId;  fn state(&self) -> &State;  fn len(&self) -> usize;
    fn is_member(&self, keys: &DeviceKeys) -> bool;
    fn key(&self, me: &DeviceKeys) -> Result<AccountKey>;           // the current one
    fn keys(&self, me: &DeviceKeys) -> Vec<AccountKey>;             // all, newest first, for what was sealed earlier
    fn share_recovery(&self, me: &DeviceKeys, key: &RecoveryKey) -> Result<Vec<(DeviceId, Vec<u8>)>>;   // sealed for each other own device
    fn open_recovery(&self, me: &DeviceKeys, sealed: &[u8]) -> Result<RecoveryKey>;     // only if it is from one of them, and the current one
    fn history(&self) -> Vec<Entry>;                                 // for “all others are told”: what was done, and by whom

    // for others
    fn heads(&self) -> Vec<OpHash>;                                 // sorted. The same on both sides = the same log
    fn since(&self, heads: &[OpHash]) -> Vec<Vec<u8>>;              // all that somebody with these heads doesn't have, oldest first
    fn missing(&self) -> Vec<OpHash>;                               // others mention these, but nobody has sent them yet
    fn was_removed(&self, &Peer) -> bool;                           // it was in the account with these keys. Always ask this before until_removal,
                                                                    // as anybody can say that they have that ID
    fn until_removal(&self, &DeviceId) -> Vec<Sync>;                // for a lost device: its removal and all before that, nothing later. Else empty
    fn insert(&mut self, operation: &[u8]) -> Result<Inserted>;     // in any order, any number of times
    fn insert_all<'a>(&mut self, operations: impl IntoIterator<Item = &'a [u8]>) -> Report;
    fn to_bytes(&self) -> Vec<u8>;  fn from_bytes(&[u8]) -> Result<Log>;            // for a file, or a server
    fn read(account: &AccountId, &[u8]) -> Result<Log>;             // the same, but only if it is this account
}
pub enum Inserted { New, Known, Waiting }                           // Waiting: something before it is missing
pub struct Report { pub new: usize, pub known: usize, pub waiting: usize, pub refused: usize }
pub struct Entry { pub hash: OpHash, pub author: Option<DeviceId> /* None: with the recovery key */, pub what: What, pub counts: bool }
pub enum What { Created, Recovered(DeviceId), Added(DeviceId), Removed(Vec<DeviceId>), Updated(DeviceId), Renamed, Servers, Key, Recovery, Refused(OpHash), Managed(GroupId), Unknown }
pub struct Era { pub id: OpHash, pub device: Device, pub time: u64, pub current: bool /* false: with a recovery key that had been replaced */ }
pub struct Change { pub name: Option<String>, pub kind: Option<String>, pub system: Option<String>, pub shared: Option<bool> }  // Default

/// The two frames with which logs are compared and completed.
pub enum Sync { Heads { account: AccountId, heads: Vec<OpHash> }, Operations { account: AccountId, operations: Vec<Packed>, more: bool } }   // serde
impl Sync { fn heads(&Log) -> Sync; fn answers(&Log, heads: &[OpHash]) -> Vec<Sync> /* each fits a frame, the last has more=false */;
            fn take(&self, &mut Log) -> Result<Report> }
```

## `pieces`

The recovery key for trusted people and servers: any two pieces are enough, one says nothing.

```rust
pub struct Piece;                                        // Clone, wiped when dropped
pub fn split(key: &RecoveryKey, account: &AccountId, count: usize) -> Result<Vec<Piece>>;    // 2 to 16. All of them are one set
pub fn combine(one: &Piece, two: &Piece) -> Result<RecoveryKey>;     // OtherPieces if they aren't of the same set
impl Piece { fn account(&self) -> &AccountId; fn index(&self) -> u8; fn set(&self) -> &[u8; 8];
             fn seal(&self, me: &DeviceKeys, holder: &BoxPublic) -> Result<Vec<u8>>;          // for each device of the holder, or the server
             fn open(with: &BoxSecret, sealed: &[u8], owner: &Log) -> Result<Piece>;          // by the holder: from a device of the owner
             fn to_bytes(&self) -> Zeroizing<Vec<u8>>; fn from_bytes(&[u8]) -> Result<Piece> }
```
Old pieces stay good for the key they are of. So to take one away from somebody: `log.set_recovery(me, &new)`, then `split(&new, …)`.

For “Email and password”, one piece is at the server as it is (sealed for it), and another one sealed with `Stretched`.

## `password`

```rust
pub fn problem(password: &str, about: &[&str]) -> Option<Weak>;          // about: address and names. Before anything else, also for passphrases
pub enum Weak { Short, Simple, Personal }                                // Display: a sentence
pub struct Stretching { … }                                              // salt and how slow. serde: whoever checks keeps it, and gives it to anyone
impl Stretching { fn new() -> Self }                                     // reading refuses less than today's
pub fn stretch(password: &str, account: &AccountId, how: &Stretching) -> Result<Stretched>;      // a second or so, and 256 MB: in a thread
pub struct Stretched { pub sign_in: Zeroizing<[u8; 32]>, … }             // for the server, which keeps only a hash of it
impl Stretched { fn seal(&self, piece: &Piece) -> Result<Vec<u8>>; fn open(&self, sealed: &[u8]) -> Result<Piece> }     // WrongPassword
```

## `recover`

Getting a piece from someone, over any mailbox. All messages are JSON. Both sides can be stored between messages (serde; `Asking` is a secret).

```rust
pub struct Asking;                                       // the new device, one for each person that it asks
impl Asking { fn new(keys: &DeviceKeys, info: &Info, account: &AccountId) -> Result<(Asking, Vec<u8>)>;     // → 1, to the helper
              fn message(&mut self, message: &[u8]) -> Result<Vec<u8>>;      // 2, from the helper → 3
              fn digits(&self) -> Option<&str>;                              // after 2: what to tell the helper on the phone
              fn piece(&self, keys: &DeviceKeys, message: &[u8]) -> Result<Piece> }      // 4
pub struct Helping;                                      // someone who has a piece
impl Helping { fn new(message: &[u8]) -> Result<(Helping, Vec<u8>)>;         // 1 → 2. account() says whose piece is wanted
               fn account(&self) -> &AccountId; fn device(&self) -> &Device; // names are what the asking device says
               fn message(&mut self, message: &[u8]) -> Result<()>;          // 3
               fn enter(&mut self, digits: &str) -> Result<()>;              // what someone typed. Void after 3 wrong ones
               fn answer(&self, me: &DeviceKeys, piece: &Piece) -> Result<Vec<u8>> }     // → 4, only after the right digits
pub fn asked(message: &[u8]) -> Result<Certificate>;     // the server: who asks, from 1
pub fn answer_without_digits(me: &DeviceKeys, to: &Certificate, piece: &Piece) -> Result<Vec<u8>>;    // the server → 4, after the waiting time without a no
```
With two pieces: `log.recover(&pieces::combine(&one, &two)?, &RecoveryKey::generate(), keys, info, time)`.

## `prekeys`

Keys that are used once, for what waits in a mailbox: once it has been read, nobody can read it again, even with all other keys of the device. If
there are none left, the key of the week is used, which is deleted later.

```rust
pub struct Store;                                        // the secret ones of this device. Clone
impl Store { fn new() -> Store; fn to_bytes(&self) -> Zeroizing<Vec<u8>>; fn from_bytes(&[u8]) -> Result<Store>;      // a file with 0600
             fn refill(&mut self, me: &DeviceKeys, now: u64) -> Result<Option<PreKeys>>;     // a new set to give to others, if it is time. Store
                                                         // the secrets first. Ask daily, and after opening something. now: seconds since 1970
             fn renew(&mut self, me: &DeviceKeys, now: u64) -> Result<PreKeys>;              // the same, but always
             fn open(&mut self, me: &DeviceId, purpose: &str, sealed: &[u8]) -> Result<Opened>;  // the key is gone after that: write the message
                                                         // to disk, then the store. A second time is Error::Used
             fn left(&self) -> usize }
pub struct PreKeys;                                      // a signed set, or a part of it. Clone
impl PreKeys { fn read(&[u8]) -> Result<PreKeys>;        // the signature isn't checked: for a server
               fn device(&self) -> &DeviceId; fn until(&self) -> u64; fn made(&self) -> u64;
               fn verify(self, key: &SignPublic, now: u64) -> Result<Verified>;    // for whoever wants to write
               fn to_bytes(&self) -> Vec<u8>; fn ids(&self) -> Vec<BoxId>;         // the one-time keys in it
               fn take(&mut self) -> PreKeys }           // the server: a part with one of them, which it gives to nobody else, and the weekly one
pub struct Verified;                                     // seal() takes one of the keys out, so that it is used once
impl Verified { fn device(&self) -> &DeviceId; fn left(&self) -> usize;
                fn seal(&mut self, from: &DeviceKeys, purpose: &str, message: &[u8]) -> Result<Vec<u8>> }
```
`Opened` is that of `keys`: ask it for `claims()`, and `verify()` with the key of that device. What was sealed for the weekly key can be opened several times, so
messages need an ID of their own to find copies.

## `confirm`

```rust
pub struct Confirmed;                                    // which own devices someone has confirmed on this one. serde, Default, Clone. Never sent
impl Confirmed { fn confirm(&mut self, &Device);         // “It's Mine”, in front of this device
                 fn has(&self, &DeviceId) -> bool; fn forget(&mut self, &DeviceId);
                 fn first(&mut self, log: &Log, me: &DeviceId);          // once, when this device joins: those that are there now
                 fn follow(&mut self, log: &Log, me: &DeviceId);         // after each change: those that others have added. Not one that got back in
                 fn waiting(&self, log: &Log, me: &DeviceId) -> Vec<DeviceId> }          // whom to ask about. `Device::added` says how they came
```

## `passphrase`

A `Keeper` is for one checking and any asking device, so make one for each own device that is to check it, and give it only to that one.

One's own passphrase for terminals, screens and so on. Both sides have to know it, and neither learns anything if the other doesn't.

```rust
pub struct Keeper { … }                                  // what a device keeps to check it: salt and stretched secret. serde, a file with 0600
impl Keeper { fn new(passphrase: &str, account: &AccountId, device: &DeviceId, password: Option<&str>, about: &[&str])      // slow: in a thread
                  -> std::result::Result<Keeper, Refused> }                     // password: that of the account, if it is known: not the same
pub enum Refused { Weak(password::Weak), Same, Failed(Error) }           // Display
pub struct Tries;                                        // serde, Default: to be stored. 5 per device, then an hour, two, four …
impl Tries { fn wait(&self, who: &DeviceId, now: u64) -> Option<u64>;    // until when no more are possible. now: seconds since 1970
             fn forgive(&mut self, who: &DeviceId) }
/// What both sides know about the stream.
pub struct Context { pub asking: DeviceId, pub checking: DeviceId, pub feature: Feature, pub channel: [u8; 32] }     // of export_keying_material
pub struct Check;                                        // the device that is to be used
impl Check { fn begin(keeper: &Keeper, context: Context, tries: &mut Tries, now: u64) -> Result<(Check, Vec<u8>)>;     // → 1. Counts as a try
             fn message(self, tries: &mut Tries, message: &[u8]) -> Result<Vec<u8>> }                      // 2 → 3: it was right
pub struct Prove;                                        // the device where someone types it
impl Prove { fn begin(context: Context, message: &[u8]) -> Result<Prove>;                                  // 1: now ask someone
             fn enter(self, passphrase: &str, account: &AccountId) -> Result<(Proving, Vec<u8>)> }         // → 2. slow: in a thread
pub struct Proving;
impl Proving { fn message(self, message: &[u8]) -> Result<()> }                                            // 3: it is really that device
```

## `grants`

```rust
pub enum Feature { Presence, Clipboard, Send, Continue, Notifications, Settings, Chat, Print, Shares, Sync, Media, Play, Screen, Control, App,
                   Manage, Shell, Agents, Search, Store }                   // ALL, name(), parse(&str) -> Option, serde
impl Feature { fn is_decided_here(self) -> bool }       // other own devices can forbid it, but not allow it
pub enum Answer { Always, Once, Ask, Never }            // Ord: later is stricter. ALL, name(), parse()
pub enum Kind { Family, Household, Team, List }         // of a group
pub enum Role { Organizer, Administrator, Adult, Child, Member }
pub enum Subject { Group(String), Role(String, Role), Person(AccountId), Device(DeviceId) }   // Display, FromStr: "group:family/child"
pub struct Now { pub time: u64, pub offset: i32 }       // seconds since 1970, and how far local time is ahead of UTC in seconds
pub enum Until { Day { year: u16, month: u8, day: u8 }, Local(i64), At(i64) }   // Display, FromStr. Until the end of that day, here
pub struct Grant { pub to: Subject, pub feature: Feature, pub answer: Answer, pub until: Option<Until>,
                   pub user: Option<String> }           // `as` in the file: without it, `shell` is never for others. Grant::new(to, feature, answer)
pub fn usual_own(feature: Feature) -> Answer            // the table
pub fn usual(feature: Feature, kind: Kind, role: Role) -> Answer

/// Who is at the other end. From `People::who`, which leaves `confirmed` false: set it with `Confirmed::has`. An own device that isn't
/// confirmed gets nothing, whatever the grants say.
pub struct Who { pub device: DeviceId, pub person: AccountId, pub own: bool, pub confirmed: bool, pub shared: bool,
                 pub doubted: bool /* their account was recovered: at least `ask` */, pub groups: Vec<Membership> }
impl Who { fn can_use_passphrase(&self) -> bool }
pub struct Membership { pub group: String, pub kind: Kind, pub role: Role }

pub struct Grants;                                      // devices.toml, with its comments. Clone
impl Grants { fn parse(text: &str) -> Result<Grants>;   // if that fails, use locked(), which gives nothing to anyone
              fn locked() -> Grants; fn new() -> Grants; fn text(&self) -> String;
              fn list(&self) -> &[Grant]; fn problems(&self) -> &[String];
              fn set(&mut self, Grant); fn clear(&mut self, to: &Subject, feature: Feature) -> bool; fn clear_all(&mut self, to: &Subject);
              fn replace(&mut self, old: &DeviceId, new: &DeviceId);                 // a new device takes the place of an old one
              fn user(&self, who: &Who, now: Now) -> Option<&str>;                    // whom others are here, for `shell`
              fn answer(&self, who: &Who, feature: Feature, now: Now) -> Answer;
              fn decide(&self, who: &Who, feature: Feature, now: Now, memory: &Memory) -> Decision }
pub enum Decision { Allow, Ask { once: bool }, Refuse } // after someone agreed: memory.agreed(…) if `once`; else memory.refused(…)

pub struct Memory;                                      // serde: whom someone has agreed to, and refusals
impl Memory { fn agreed(&mut self, who: &Who, feature: Feature); fn refused(&mut self, who: &Who, now: Now);
              fn silent(&self, who: &Who, now: Now) -> bool;    // two refusals: no more questions for an hour, or until
              fn forgive(&mut self, who: &Who);         // someone wants to hear from them again
              fn forget(&mut self, device: &DeviceId);
              fn tidy(&mut self, still_once: impl Fn(&DeviceId, Feature) -> bool) }     // after grants have changed

pub mod limits {                                        // what no grant changes
    pub fn file_may_leave(path: &str) -> bool;
    pub fn object_may_leave(kind: &str, flags: &[&str]) -> bool;    // clipboards that are `secret`, passwords, questions
    pub fn may_press(flags: &[&str]) -> bool;           // `only-people`
}
```

## `pairing`

Everything goes over a connection after `Channel` is done, on a stream with the service `pair`. The `Peer` is what `Channel` gave. `now` is in milliseconds, of a clock that never goes back and goes on during sleep.

```rust
pub enum Purpose { Device, Person }
pub enum Way { Text, Code, Near }

/// What someone else needs to reach us, for the text and for mailboxes of codes. Only a hint.
pub struct Meeting { pub key: TransportId, pub device: DeviceId, pub relay: Option<String>, pub addresses: Vec<SocketAddr> }
impl Meeting { fn to_text(&self) -> String; fn parse(&str) -> Result<Meeting> }

/// What is shown. Clones are the same invitation: it works once, whatever number of connections try it.
pub struct Invitation;
impl Invitation { fn text(purpose, meeting: Meeting, now: u64) -> Result<Invitation>;
                  fn code(purpose, number: u32, now: u64) -> Result<Invitation>;     // `number` of the mailbox, up to 999999
                  fn shown(&self) -> String;            // `byo1:…` or `7421-guitar-orbit`
                  fn qr(&self) -> String;               // the same in capitals, which makes smaller QR codes
                  fn purpose(&self) -> Purpose; fn way(&self) -> Way; fn until(&self) -> u64;
                  fn is_open(&self, now: u64) -> bool; fn cancel(&self) }

/// What the other side has read or typed.
pub enum Origin { Scanned, Typed, Link }                // a link never adds a device
pub enum Ticket { Text(…), Code(…) }
impl Ticket { fn parse(text: &str, purpose: Purpose, origin: Origin) -> Result<Ticket>;   // refuses the wrong purpose
              fn meeting(&self) -> Option<&Meeting>;    // of a text: whom to connect to
              fn purpose(&self) -> Purpose;
              fn number(&self) -> Option<u32> }         // of a code: which mailbox to ask for a Meeting
pub fn purpose_of(text: &str) -> Option<Purpose>        // of a `byo1:` text, to open the right window

/// Who we are.
pub enum Me<'a> { Member { log: &'a Log, keys: &'a DeviceKeys },         // for persons, and the old device
                  New { keys: &'a DeviceKeys, info: &'a Info } }         // the new device

pub struct Pairing;
impl Pairing {
    fn shown(invitation: &Invitation, me: Me, peer: &Peer, now: u64) -> Result<Pairing>;   // someone has connected to us
    fn join(ticket: &Ticket, me: Me, peer: &Peer, now: u64) -> Result<(Pairing, Vec<Output>)>;    // we have connected
    fn near(purpose: Purpose, me: Me, peer: &Peer, now: u64) -> Result<(Pairing, Vec<Output>)>;   // we begin, local network
    fn near_answer(purpose: Purpose, me: Me, peer: &Peer, now: u64) -> Result<Pairing>;    // Purpose::Device only if that window is open
    fn purpose(&self) -> Purpose; fn peer(&self) -> &Peer; fn is_over(&self) -> bool;

    fn message(&mut self, frame: &[u8], now: u64) -> Vec<Output>;   // a frame of the stream
    fn confirm(&mut self, now: u64) -> Vec<Output>;                 // someone agreed to Output::Ask (and the digits are the same)
    fn founded(&mut self, log: &Log, now: u64) -> Vec<Output>;      // after Output::Neither with joins=true and Log::create. Does nothing on the other side
    fn added(&mut self, log: &Log, now: u64) -> Vec<Output>;        // after Output::Add was done
    fn cancel(&mut self) -> Vec<Output>;  fn lost(&mut self) -> Vec<Output>;    // the connection has ended
    fn tick(&mut self, now: u64) -> Vec<Output>;                    // at least every few seconds
}
pub enum Output {
    Send(Vec<u8>),            // JSON, for one frame
    Ask(Question),            // show this, and call confirm() or cancel()
    Neither(Question),        // Purpose::Device, and neither has an account. joins=true: ask for a name here, create the account, then founded().
                              // joins=false: say that it goes on at the other device. Ask comes next on both
    Add(Certificate),         // old device only: log.add(keys, &certificate, shared), then added(&log)
    Done(Outcome),
    Failed(Error),            // it is over
}
pub struct Question { pub purpose: Purpose, pub digits: Option<String>, pub name: String, pub kind: String, pub system: String,
                      pub joins: bool /* it comes into our account, or the one we make now; false: we go into theirs, or a person */ }
pub enum Outcome { Added(DeviceId), SignedIn(Log), Person(Met) }
pub struct Met { pub account: AccountId, pub log: Log, pub device: DeviceId, pub name: String, pub verified: bool }

/// By address: requests in the mailbox, sealed for each device of the other.
pub struct Request { pub id: [u8; 16], pub account: AccountId, pub name: String, pub log: Log, pub device: DeviceId }
pub fn request(me: &DeviceKeys, log: &Log, to: &Log) -> Result<(Asked, Vec<(DeviceId, Vec<u8>)>)>;
pub struct Asked { pub id: [u8; 16], pub account: AccountId }                                    // serde: to be kept
pub fn read_request(me: &DeviceKeys, own: &Log, sealed: &[u8]) -> Result<Request>;
pub fn answer(me: &DeviceKeys, own: &Log, request: &Request, accept: bool) -> Result<Vec<(DeviceId, Vec<u8>)>>;
pub fn read_answer(me: &DeviceKeys, asked: &Asked, them: &Log, sealed: &[u8]) -> Result<bool>;
```
While both wait after `Neither`, `cancel`, `lost` and `tick` work as always (5 minutes). The daemon must not make an account in any other way on the side with `joins=false` then, or has to `cancel` first. If the
connection ends after `founded`, the account stays, and the next code adds the other device as usual.

For “not verified”, both run `near` over their connection with `Purpose::Person`. `Met::verified` is true then; compare `Met::account`.

## `frame`

```rust
pub const LARGEST: usize = 1 << 20;
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>>;   pub fn encode_bytes(json: &[u8]) -> Result<Vec<u8>>;    // with the length
pub struct Reader;                                      // Default
impl Reader { fn new() -> Reader; fn with_limit(usize) -> Reader; fn push(&mut self, &[u8]);
              fn next(&mut self) -> Result<Option<Vec<u8>>>;        // the JSON of one frame. After an error, close the stream
              fn wanted(&self) -> usize;                            // how many bytes the current frame still needs: read no more of a stream with raw data
              fn into_rest(self) -> Vec<u8> }                       // bytes after the last frame, which belong to the service

pub enum Class { Input, Live, Normal, Bulk }            // Default is Normal; priority(): 30, 20, 10, 0
pub struct Header { pub v: u32, pub feature: Option<Feature>, pub service: String, pub class: Class, pub args: serde_json::Map<String, Value> }
impl Header { fn new(feature, service: &str) -> Header; fn parse(&[u8]) -> Result<Header> }      // feature: None only for ACCOUNT and PAIR
pub const ACCOUNT: &str = "account"; pub const PAIR: &str = "pair";      // services of byo-devices itself
pub enum Reply { Asking, Ok, Error(Refusal) }           // to_json() -> Vec<u8>, parse(&[u8]) -> Result<Reply>
pub enum Refusal { Denied, Unknown, Locked, Busy, Offline, Asleep, Other(String) }

/// What goes over the local socket with `datagrams`.
pub enum Piece { Bytes(Vec<u8>), Datagram(Vec<u8>), Path(PathInfo) }        // encode(&self) -> Result<Vec<u8>>
pub struct PathInfo { pub rtt: u32, pub loss: f32, pub rate: u64, pub largest: u32, pub relayed: bool }
pub struct Pieces;                                      // Default; push(&[u8]), next() -> Result<Option<Piece>>. Kinds that it doesn't know are left out
```

## `people`

```rust
pub struct Stamp { pub time: u64, pub count: u32, pub by: DeviceId }        // milliseconds since 1970
pub enum PersonState { Asked, Asks, Accepted, Blocked }
pub struct Person { pub account: AccountId, pub name: String, pub groups: Vec<String>, pub contact: Option<String>,
                    pub verified: bool, pub state: PersonState, pub address: Option<String> }
pub struct Group { pub id: String, pub name: String }

/// What someone's own devices know about others, and share only with each other. Each entry has a stamp, and the later one counts.
pub struct Notes;                                       // Clone
impl Notes {
    fn new(me: DeviceId) -> Notes;  fn from_bytes(me: DeviceId, &[u8]) -> Result<Notes>;  fn to_bytes(&self) -> Vec<u8>;
    fn digest(&self) -> [u8; 32];                       // the same on both sides = nothing to do
    fn merge(&mut self, other: &[u8], now: u64) -> Result<Merged>;      // then People::follow and give_grants. `other` is to_bytes() of another own device; now in ms since 1970
    fn repair(&mut self, now: u64) -> bool;             // after the clock was wrong. Happens by itself before something is written
    fn person(&self, &AccountId) -> Option<Person>;  fn persons(&self) -> Vec<Person>;
    fn put_person(&mut self, &Person, now: u64) -> Result<()>;      // `verified` can only be taken away by this
    fn remove_person(&mut self, &AccountId, now: u64);
    fn groups(&self) -> Vec<Group>;                     // friends are always there
    fn put_group(&mut self, id: Option<&str>, name: &str, now: u64) -> Result<String>;   // → id. With an ID: a new name
    fn remove_group(&mut self, id: &str, now: u64) -> bool;
    fn take_over(&mut self, old: &Notes, own: &AccountId, now: u64) -> Result<usize>;        // this device came from another account; `own` is the new one
    fn take_grants(&mut self, &Grants, now: u64) -> bool;    // devices.toml has changed
    fn give_grants(&self, &mut Grants) -> bool;              // something was merged: changes the text only where it differs
}
pub struct Merged { pub changed: usize, pub early: usize }   // early: stamps more than 5 minutes ahead were left out; they come again

/// Notes and the logs of the people in them.
pub struct People { pub notes: Notes, … }
impl People {
    fn new(notes: Notes) -> People;                     // whoever is accepted and in no list is in `friends`
    fn met(&mut self, met: Met, groups: &[&str], now: u64) -> Result<()>;            // after pairing
    fn ask(&mut self, log: Log, address: &str, now: u64) -> Result<()>;              // after request(): `Asked`
    fn asks(&mut self, request: &Request, now: u64) -> Result<PersonState>;          // Accepted, if we had asked them, too
    fn accept(&mut self, &AccountId, now: u64) -> Result<()>;  fn block(&mut self, &AccountId, now: u64) -> Result<()>;
    fn remove(&mut self, &AccountId, now: u64);
    fn check_address(&self, address: &str, account: &AccountId) -> Result<()>;       // an address that leads to someone else than before
    fn log(&self, &AccountId) -> Option<&Log>;  fn add_log(&mut self, Log, now: u64) -> Result<()>;    // merges; from a file, too
    fn log_mut(&mut self, &AccountId) -> Option<&mut Log>;
    fn follow(&mut self);                               // after notes.merge(): sees all accounts from the era that was confirmed
    fn is_verified(&self, &AccountId) -> bool;          // and nobody has got back in to their account since
    fn confirmed(&mut self, &AccountId, now: u64);  fn unconfirmed(&self, now: u64) -> Vec<AccountId>;       // not for 30 days
    fn who(&self, own: &Log, peer: &Peer) -> Option<Who>;    // None: a stranger, blocked, not accepted yet, or removed
}
```

## `nearby`

```rust
pub const LASTS: u64;                                   // seconds that a tag is good for
pub fn tag(secret: &[u8; 32], from: &DeviceId, now: u64) -> [u8; 8]      // what to say in the local network instead of who we are
pub fn is_from(tag: &[u8], secret: &[u8; 32], from: &DeviceId, now: u64) -> bool     // `secret` is one that both devices have. Seconds
```

## `group`

Shared groups. All times are in seconds. IDs of groups in grants (`Subject::Role`, `Membership`) are `GroupId::to_string()`.

```rust
pub struct Me<'a> { pub keys: &'a DeviceKeys, pub account: AccountId }              // Copy
pub enum Rule { Contacts, Groups, Leave, Screen, Control, Send }                     // ALL, name(), parse()
pub enum About { Here, Person(AccountId), Group(GroupId) }                           // Leave: Here. Groups: Group. All others: Person
/// What a device signs so that a group may know it. Own devices send theirs to the one that accepts or adds them.
pub struct Card;   impl Card { fn new(&DeviceKeys, &AccountId, &GroupId, shared: bool) -> Card; fn to_bytes(&self) -> Vec<u8>; fn from_bytes(&[u8]) -> Result<Card>;
                               fn device(&self) -> &DeviceId; fn is_shared(&self) -> bool; fn is_of(&self, &Peer) -> bool }

pub struct State { pub kind: Kind, pub name: String, pub time: u64, pub members: BTreeMap<AccountId, Member>, pub invited: BTreeMap<AccountId, Invited>,
                   pub open: bool, pub key: Option<KeyState>, pub limits: BTreeMap<(AccountId, Rule), Answer>,
                   pub decided: BTreeMap<(AccountId, Rule, About), bool>, pub questions: Vec<Question> }
impl State { fn by_peer(&self, &Peer) -> Option<(&AccountId, &Card)>;  fn is_invited(&self, &Peer) -> bool;  fn role(&self, &AccountId) -> Option<Role>;
             fn may_organize(&self, &AccountId) -> bool;  fn is_adult(&self, &AccountId) -> bool;  fn adults(&self) -> impl Iterator<Item = &AccountId> }
pub struct Member { pub name: String, pub role: Role, pub by: Option<AccountId>, pub devices: BTreeMap<DeviceId, Card>, pub others: u16, … }
pub struct Invited { pub invite: OpHash, pub by: AccountId, pub role: Role, pub name: String, … }
pub struct Question { pub id: OpHash, pub child: AccountId, pub rule: Rule, pub about: About, pub name: String }

pub struct Group;                                        // Clone
impl Group {
    fn create(me: Me, kind: Kind, name: &str, shown: &str, others: u16, time: u64) -> Result<Group>;  // shown: one's own name. others: own devices it doesn't know
    fn invite(&mut self, me: Me, who: &AccountId, role: Role, shown: &str, devices: &[(DeviceId, DeviceId)]) -> Result<OpHash>;
                                                         // devices: all that aren't shared in the log of that person, as (id, sign.id()). Also with
                                                         // new ones, after they got back in
    fn invitation(&self, me: Me) -> Option<&Invited>;
    fn accept(&mut self, me: Me, invite: &OpHash, role: Role, shown: &str, cards: &[Card], others: u16) -> Result<()>;   // role: what was shown
    fn set_role(&mut self, me: Me, who: &AccountId, role: Role) -> Result<()>;       // to `child` only with invite() and accept()
    fn leave(&mut self, me: Me) -> Result<()>;  fn remove(&mut self, me: Me, who: &AccountId) -> Result<()>;             // also an invitation
    fn rename(&mut self, me: Me, name: &str) -> Result<()>;  fn set_open(&mut self, me: Me, open: bool) -> Result<()>;   // adults may invite adults
    fn set_devices(&mut self, me: Me, add: &[Card], remove: &[DeviceId], others: u16) -> Result<()>;
    fn set_limit(&mut self, me: Me, child: &AccountId, rule: Rule, answer: Answer) -> Result<()>;
    fn ask(&mut self, me: Me, rule: Rule, about: About, shown: &str) -> Result<()>;                                      // by a child
    fn answer(&mut self, me: Me, question: &OpHash, allow: bool) -> Result<()>;                                          // by an adult
    fn decide(&mut self, me: Me, child: &AccountId, rule: Rule, about: About, allow: bool) -> Result<()>;
    fn tidy(&mut self, me: Me) -> Result<bool>;          // after each change, also by others, if is_member(me)
    fn key(&self, me: Me) -> Result<AccountKey>;  fn keys(&self, me: Me) -> Vec<AccountKey>;
    fn id(&self) -> GroupId;  fn state(&self) -> &State;  fn is_member(&self, me: Me) -> bool;  fn history(&self) -> Vec<Entry>;
    fn heads, since, missing, insert, insert_all, to_bytes                                                               // as `account::Log`
    fn from_bytes(id: &GroupId, &[u8]) -> Result<Group>;
}
/// serde. As that of accounts.
pub enum Sync { Heads { group, heads }, Operations { group, operations, more } }
impl Sync { fn nothing(&GroupId) -> Sync;  fn heads(&Group) -> Sync;  fn group(&self) -> &GroupId;
            fn answers(&Group, &Peer, heads: &[OpHash]) -> Result<Vec<Sync>>;        // NotMember: none of their business
            fn answers_own(&Group, heads: &[OpHash]) -> Vec<Sync>;                   // for own devices
            fn take(&self, &mut Group) -> Result<Report>;  fn start(&self) -> Result<Group> /* one that we don't have */ }

pub enum Need { Nothing, Ask(Vec<GroupId>), Refused }
pub struct Groups;                                       // Clone
impl Groups {
    fn new(account: AccountId) -> Groups;  fn get(&self, &GroupId) -> Option<&Group>;  fn get_mut(&mut self, &GroupId) -> Option<&mut Group>;
    fn iter(&self) -> impl Iterator<Item = &Group>;  fn put(&mut self, Group) -> Result<()>;  fn drop(&mut self, &GroupId);
    fn who(&self, own: &Log, people: &People, peer: &Peer) -> Option<Who>;           // instead of People::who
    fn is_child(&self, managed: &BTreeSet<GroupId>) -> bool;                         // managed: own.state().managed, here and below
    fn need(&self, managed: &BTreeSet<GroupId>, rule: Rule, about: &About) -> Need;
    fn at_least(&self, managed: &BTreeSet<GroupId>, who: &Who, feature: Feature) -> Answer;
    fn watch(&mut self, Group) -> Result<()>;  fn unwatch(&mut self, &GroupId);  fn watched(&self) -> impl Iterator<Item = &Group>;
    fn manager(&self, peer: &Peer) -> Option<Who>;       // only for `manage`
}
```

What the daemon does:

1. **Keep** each group in a file of its own, with its ID from the name of the file, and in a second folder those that are watched. Send all to own devices with `answers_own`.
2. **Who is there:** `groups.who(own, people, peer)`. The answer for a feature is `max(grants.answer(&who, …), groups.at_least(managed, &who, feature))`, as later answers are stricter.
3. **On each connection** to a member or somebody invited (`by_peer`, `is_invited`), send `Sync::heads`. To heads, answer with `Sync::answers`; if that is `NotMember`, say nothing. After
   `take`: `tidy`, store, and send new heads on. Only take a group that isn't here (`start`) from own devices and accepted people, and only keep it if `invitation(me)` is there.
4. **Joining:** show the kind, name, role and who invites. Get the `Card` of the other own devices that are online, then `accept`; others are added later with `set_devices`. If the role is `child`, call
   `own.set_managed` in the same step, before anything is sent.
5. **Children:** before `?invite` or `?join` with a person, accepting someone, joining a group and leaving one, call `need`. `Ask(groups)`: `ask` in each of them, and show that adults have to agree. Once a group has changed, look
   at `need` again. `Questions` of the state are `group-question` objects for whom `is_adult` is true.
6. **Roles, removing and limits** need the password of the device. After a change of roles or members, look at all open streams again.
7. If a child grows up (an organizer changes the role), have that account make a new recovery key (`own.set_recovery`), so the pieces that the adults have are void.
8. If one's own device was removed or has new keys, `set_devices` in each group.

## `elevation`

Times are seconds of a clock that also runs during sleep and never goes back (`CLOCK_BOOTTIME`, `mach_continuous_time`), except for `date`, `Return` and the journal.

```rust
pub struct Session(pub u64);                             // of the daemon, never used twice
pub enum For { Once, Session, Management }
pub enum By { Here, Manager { device: DeviceId, person: AccountId } }
pub struct Elevation { pub session: Session, pub device: DeviceId, pub person: AccountId, pub what: For, pub by: Option<By>, pub until: u64, … }
pub enum Why { Done, Time, Locked, Session, Stopped, Forbidden }
pub struct Ended { pub elevation: Elevation, pub why: Why }

pub struct Elevations;                                   // Default
impl Elevations {
    fn ask(&mut self, session: Session, who: &Who, now: u64) -> Result<bool>;        // true: show the question
    fn question(&self, session: Session, now: u64) -> Option<(DeviceId, AccountId, u64)>;
    fn agree(&mut self, session: Session, what: For, by: By, now: u64) -> Result<Elevation>;     // the password was right, or may_manage and the passphrase
    fn refuse(&mut self, session: Session);
    fn manage(&mut self, session: Session, who: &Who, grants: &Grants, date: grants::Now, is_proven: bool, now: u64) -> Result<Elevation>;
    fn may(&self, session: Session, is_here: bool, now: u64) -> bool;                // is_here: `only-people=here`
    fn use_it(&mut self, session: Session, is_here: bool, now: u64) -> Result<Option<Ended>>;    // before each task and each thing pressed
    fn iter(&self) -> impl Iterator<Item = &Elevation>;
    fn stop, closed(&mut self, session: Session) -> Option<Ended>;  fn locked(&mut self) -> Vec<Ended>;
    fn follow(&mut self, grants: &Grants, date: grants::Now, who: impl Fn(&DeviceId) -> Option<Who>) -> Vec<Ended>;      // grants or groups have changed
    fn tick(&mut self, now: u64) -> Vec<Ended>;  fn next(&self) -> Option<u64>;
}
pub fn may_manage(grants: &Grants, who: &Who, date: grants::Now) -> bool;
pub struct Return;                                       // serde. fn new(&Who, control: bool, time: u64), fn is_for(self, &Who, time: u64) -> bool

pub enum Did { Began { management: bool, by: Option<DeviceId> }, Refused, Task { task: String, about: String }, Command { text: String }, Pressed { text: String }, Ended { why: String } }
pub struct Line { pub number: u64, pub time: u64, pub session: u64, pub device: DeviceId, pub person: AccountId, pub name: String, pub did: Did, … }
pub struct Journal;                                      // Default
impl Journal {
    fn parse(text: &str, after: Option<(u64, OpHash)>) -> Result<(Journal, bool)>;   // true: the last line was cut off, so write text() again. Error: it was changed
    fn after(end: Option<(u64, OpHash)>) -> Journal;     // a new file, once add() says Full
    fn add(&mut self, time: u64, session: u64, who: (DeviceId, AccountId), name: &str, did: Did) -> Result<String>;      // what to append
    fn lines(&self) -> &[Line];  fn end(&self) -> (u64, OpHash);  fn has(&self, end: (u64, OpHash)) -> Option<bool>;  fn text(&self) -> String;
}
```

What the daemon does:

1. For each `Elevation` there is an `elevation` object, which is removed for each `Ended`. Call `tick` at `next()`, `locked` when the screen locks, `closed` when the stream ends, and `follow` after each change of grants or groups.
2. For management, `who` is `groups.who(…)` if `may_manage` says yes to that, else `groups.manager(peer)`.
3. Write the line of the journal and have it reach the disk **before** something is done. If that fails, it isn't done. Send `end()` to the device that manages, which keeps it and compares it with `has` next time.
4. Delete the file with a `Return` before looking at `is_for`.

## `visit`

Texts for whoever comes once. All go through a connection where `channel` has shown who is there. `Proof` is serde, and what is sent first.

```rust
pub struct Proof;
// visit::guest
pub const FEATURES: [Feature; 3];                        // play, print, send
pub fn latest(now: Now) -> u64;                          // the end of tomorrow
pub struct Welcome { pub features: BTreeSet<Feature>, pub until: u64 }              // serde: the answer to the guest
pub struct Guests;                                       // Default. Not kept in a file
impl Guests {
    fn invite(&mut self, features: &[Feature], until: Option<u64>, most: usize, meeting: &Meeting, now: Now) -> Result<(u32, String)>;   // None: today. The text begins with byo-guest1:
    fn cancel(&mut self, number: u32);
    fn enter(&mut self, me: &DeviceKeys, peer: &Peer, proof: &Proof, now: Now) -> Result<Welcome>;
    fn open(&mut self, seconds: u64, now: Now);  fn close(&mut self);  fn open_until(&self, now: Now) -> Option<u64>;    // “Receive from Anyone Nearby”
    fn answer(&self, peer: &Peer, feature: Feature, is_near: bool, now: Now) -> Answer;
    fn next(&self, now: Now) -> Option<u64>;             // when to close streams
}
pub struct GuestTicket { pub until: u64, pub meeting: Meeting, … }
impl GuestTicket { fn parse(text: &str, now: Now) -> Result<GuestTicket>;  fn proof(&self, me: &DeviceKeys, host: &Peer) -> Result<Proof> }
pub struct Digits;                                       // six digits on both sides, for someone nearby
impl Digits { fn new(me: &DeviceKeys, side: Side, peer: &Peer) -> Result<(Digits, Option<Vec<u8>>)>;  fn message(&mut self, frame: &[u8]) -> Result<Step> }
pub struct Step { pub send: Option<Vec<u8>>, pub digits: Option<String> }

// visit::enroll. Seconds since 1970
pub struct Codes;                                        // Default, serde: a file with 0600, as the codes are in it
impl Codes {
    fn invite(&mut self, me: Me, group: &Group, meeting: &Meeting, until: u64, now: u64) -> Result<String>;              // for a week at most. byo-setup1:
    fn enter(&mut self, me: Me, groups: &Groups, peer: &Peer, proof: &Proof, now: u64) -> Result<Vec<u8>>;               // store, then send
    fn open(&self) -> usize;  fn cancel_all(&mut self);  fn tidy(&mut self, now: u64);
}
pub struct Setup { pub until: u64, pub meeting: Meeting, … }                        // at the device that is set up
impl Setup { fn parse(text: &str, now: u64) -> Result<Setup>;  fn proof(&self, me: &DeviceKeys, host: &Peer) -> Result<Proof>;
             fn finish(&self, host: &Peer, answer: &[u8]) -> Result<Offer> }
pub struct Offer { pub group: Group, pub by: AccountId }  impl Offer { fn grant(&self) -> Grant }
```

What the daemon does:

1. **Guests:** for a peer that `groups.who` doesn't know, `guests.answer(…)` counts instead of the grants, and there is no other way in. If somebody is known, only the grants count. Don't let anyone in on the device of a child (`groups.is_child`). `is_near` is only true
   if the connection is direct, in the local network, and both people have said that their `Digits` are the same. The name that a stranger gives is only text. Close streams at `next()` and after `cancel`.
2. **Setting up:** after `finish`, show the name of the group and what administrators can do then. Once someone has entered the password, do `groups.watch(offer.group)` and `grants.set(offer.grant())`. “Forbid” removes both. Ask any device of
   the group for news with `Sync` before each session of management, as someone may not be an administrator any more; `Sync::answers` is `NotMember`
   for it, so the device that manages answers its heads with `answers_own`, for this group and only to a device that it is about to manage.

## `changes`

New ways to get back in that only count after a day. Seconds since 1970.

```rust
pub enum What { Password, People, Kit }
pub enum Standing { Waiting { until: u64 }, Refused { by: DeviceId }, Counts }
pub struct Change { pub id: OpHash, pub what: What, pub device: DeviceId, pub about: [u8; 32], pub seen: u64, … }
pub struct Changes;                                      // serde
impl Changes {
    fn new(account: AccountId) -> Changes;  fn list(&self) -> &[Change];
    fn propose(&mut self, me: &DeviceKeys, state: &account::State, what: What, about: &[u8], now: u64) -> Result<(OpHash, Vec<u8>)>;     // about: all that is new
    fn refuse(&mut self, me: &DeviceKeys, state: &account::State, change: &OpHash, now: u64) -> Result<Vec<u8>>;
    fn insert(&mut self, bytes: &[u8], state: &account::State, now: u64) -> Result<bool>;       // from an own device; true: new, so tell people
    fn standing(&self, change: &OpHash, now: u64) -> Option<Standing>;  fn waiting(&self, now: u64) -> BTreeMap<OpHash, u64>;
    fn take(&mut self, change: &OpHash, about: &[u8], now: u64) -> Result<()>;       // right before it is given to people or the server
    fn tidy(&mut self, state: &account::State, now: u64);  fn all(&self) -> Vec<Vec<u8>>;
}
```

What the daemon does: `propose`, send the bytes to all own devices (also through the mailbox), and keep what is new only on this device. On others, each that waits is a `link-change`, and *Refuse* sends what `refuse` gives. A day later, `take`, and only then
give out the pieces or tell the server. Nothing leaves the device before that. If there is just one device, it counts at once. When own devices connect, each sends `all()`. Call `tidy` after a device was removed.

## Moving a device to another account

1. Someone agrees at this device, with its password. If it is the only one that isn't shared, say that the old account can only be opened with a way to get back in, then.
2. Pair with `Purpose::Device` and `Me::New { keys, info }`, with `keys.clone()` of the keys that it has: people and grants for this device stay the same.
3. Only when that is done: `old_log.remove(&keys, &keys.id())`, and send that to the old account. In groups that only the old one is in, `set_devices` with `remove`, before.
4. `new_notes.take_over(&old_notes, &new_account, now)` if someone wants to take people along, then store, and delete the log, notes, groups and keys of the old account.

A child gets an account of its own in the same way, or keeps it and becomes an adult (`set_role`). The old account can't be the one that decides about that, but the adults of the group are: `need(Rule::Leave, &About::Group(id))`.
