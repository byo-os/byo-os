# byo-peers

For daemons that do something with other devices, see [`CONNECTED.md`](../../services/devices/CONNECTED.md). It is blocking, has no async code, and
only talks to `byo-devices` on this computer, over a socket. Nothing here has keys, and nothing has to check who someone is: that is done already.

## Asking from threads

Most services open and take streams in threads, while the main loop is the only one that hears answers. An `Asker` is between them:

```rust
let asker = Asker::new({
    let out = out.clone();
    move |kind, seq, to, props| out.batch(|em| em.request(kind, seq, to, props))
});
asker.hear(&command);                                   // for each command that comes. True if it was an answer for a thread

let stream = asker.pass(&device, "send", "transfer")?.class(Class::Bulk).open()?;   // in a thread, never in the main loop
let answer = asker.ask("grants", LINK, &props)?;        // the props of any answer. After 20 s, it is Error::NotReady
asker.say("used", LINK, &props);                        // without waiting

asker.serve("transfer", &["send"], Limits { each: 16, all: 64 }, move |incoming| { … });
```

`serve` asks for the streams of a service, has a thread for each, and asks again if `byo-devices` has ended. It refuses

- streams with another feature than those that it was given, with `Denied`
- more than `each` of one device, or `all` together, with `Busy`. The last quarter of `all` is only for one's own devices. A stream counts until the function
  returns, so it has to stay there while it is used.

The rest of this is what it does inside, and what those who ask from their main loop need.

## Opening a stream

From the main loop, ask for a pass. The profile `peers` allows it.

```rust
use byo_peers::{Class, Error, LINK, Pass, pass_props};

out.batch(|em| em.request("pass", seq, LINK, &pass_props(&device, "clipboard", "together")));
```

`device` is the ID of a `linked-device`, without `devices:` or with it. Then, when `.pass seq …` comes, in a thread:

```rust
let stream = Pass::parse(&props)?               // Error::Denied, Unknown, NotReady …
    .class(Class::Bulk)                         // Input, Live, Normal (default) or Bulk
    .args(json!({ "path": "a" }))               // what the other side gets to see before it answers, at most 32 KB
    .wait(Duration::from_secs(30))              // how long to try to reach the device, 15 s by default
    .open_asking(|| tell("Waiting for an answer on Ana’s laptop"))?;   // or .open()
```

A pass is for one stream, and has to be used within a minute.

`Stream` is `Read + Write` (also `&Stream`), and has `try_clone()`, `set_read_timeout()`, `set_write_timeout()`, `shutdown(Shutdown)`, `peer()`, `as_fd()` and
`into_socket()` (a `UnixStream`, such as for the stdin and stdout of a program).

- `shutdown(Write)` says that there is no more to come. The other side then reads 0 and can still answer.
- **Reading 0 can also mean that the connection was lost**, or that people have taken back what they allowed. Whoever has to know that everything is there says so
  in what is sent.
- Streams survive short breaks (up to about 30 s) without anyone noticing. After that they end, and the service goes on where it was in a new one.

## Serving

```rust
out.batch(|em| em.request("serve", seq, LINK, &serve_props("transfer", &["send", "shares", "sync"])));

// .serve seq …, in a thread
let mut server = Server::parse(&props)?;
while let Some(incoming) = server.next_stream() {
    let peer = incoming.peer().clone();         // who, and what was allowed
    if incoming.args()["path"].is_null() {
        incoming.refuse(Error::Unknown);
        continue;
    }
    let stream = incoming.accept()?;            // within 30 s. Dropping it refuses it with Busy
    thread::spawn(move || serve(stream, peer));
}
// byo-devices has ended, or another program serves this now: ask again with ?serve after a pause.
```

`server.closer().close()` ends it from another thread.

`Peer` has `device`, `name` (of the device), `person` (empty for one's own), `person_name`, `group` (`own`, `family`, `friends` …), `feature`, `own` and `ask`. The last one is true if the
answer is `ask` and nobody was asked yet: for `send` and `store`, that is up to the service, which knows more about it. **One service can be
reached with several features. Look at `peer.feature`, and only do what belongs to it**: a stream for `send` may not read a synchronized folder.
`args` and all that comes over the stream is hostile: have limits, and never put it into paths or commands unchecked.

Only streams with one of the features in `serve_props` get to the service. Without `features` in `?serve`, there is an error.

## Frames and datagrams

With `.datagrams()`, both sides take the stream apart with `stream.framed()`. On the other side, `incoming.has_datagrams()` is true.

```rust
let (mut reader, mut writer) = stream.framed()?;
writer.send(b"arrives, in order, as one frame")?;     // up to 1 MB
writer.send_datagram(&small)?;                         // may be lost or late, up to Info::largest (about 1100 bytes)
match reader.next_frame()? {
    Some(Frame::Data(data)) => …,
    Some(Frame::Datagram(data)) => …,
    Some(Frame::Info(info)) => …,                      // rtt (ms), loss (0 to 1), rate (bit/s, 0 if unknown), largest, relayed
    None => …,                                         // the end
}
```

An `Info` comes at once, and when something changes. Datagrams that there is no room for are left out, never kept, so leave out what is late as well.

## Messages

`write_message(&mut stream, &value)` and `read_message::<T>(&mut stream, longest)` are JSON with a length before it, for whatever is `Serialize` and `Deserialize`.

## Errors

`Error::Unconfirmed` means that nobody at the other device has confirmed yet that this one belongs to the same person.

`Error::ReportedLost` (the word `lost`) means that someone has said that the device was lost or stolen, so it gets nothing until it is found.
`Error::Lost` (`interrupted`) is only about the connection.

`Error::text("Ana’s laptop")` is for people, `word()` for programs. `reason(word, "Ana’s laptop")` has a sentence for all words that `byo-devices` answers with in `error`,
also those that aren't about streams. `can_pass()` says whether to try again without anyone asking for it, with `Backoff`:

```rust
let mut backoff = Backoff::new();
loop {
    let lasted = match open() {
        Ok(stream) => { let began = Instant::now(); use_it(stream); began.elapsed() }
        Err(e) if !e.can_pass() => break,
        Err(_) => Duration::ZERO,
    };
    thread::sleep(backoff.ended(lasted));   // 0, 1, 2, 5, 15, 60 s, and a bit more or less
}
```

What has lasted for 10 seconds counts as success, and the pauses start over. `Backoff::with(&[1, 30])` has other pauses, and `.exact()` is for tests.
If `linked-device` says that the device is `online` again, call `reset()` and try at once.

## Commands of another device

With the service `objects`, a stream is a client of the orchestrator there: write ordinary commands (`#observe notification`), and read what comes back with
`byo::scanner::Scanner`. What it may do depends on the feature, see the profiles `peer-*` in `firewall.toml`.

## Tests

`byo_peers::testing` needs no daemon and no network:

- `pair(&Way { latency, loss, rate })` and `framed_pair(…)`: two ends and a `Cable`, with `cut()` and `change(way)`.
- `Daemon::new()` stands for `byo-devices`: `serve("transfer")` and `pass("transfer", &peer)` are the props that the answers to `?serve` and `?pass` would have, and
  `server(…)` and `open(…)` do the rest, too. `cut()` ends all streams, `set_way`, `set_asking` and `set_refusal(Some(Error::Denied))` do what they say.
- `own_peer("Laptop")` is a `Peer` that is one's own device.
- `Arc<Daemon>` has `asker(from)`: an `Asker` whose `?pass` and `?serve` the daemon answers by itself.
