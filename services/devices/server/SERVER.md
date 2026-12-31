# byo-devices-server

What devices need to find each other from everywhere: a relay for when there is no direct way, a mailbox for what is sealed, addresses such as
`ana@example.org`, and a place for short codes. It can't read anything, and can't add a device to an account. What it can see is in
[`CONNECTED.md`](../CONNECTED.md#what-a-server-can-see).

## Set it up

You need a computer that is always on (the smallest rented one is enough) and a name that leads to it, such as `devices.example.org`.

1. Open the ports 443 (TCP), 7842 and 7843 (UDP).
2. Build it, and copy it there: `cargo build --release -p byo-devices-server`, then `target/release/byo-devices-server` to `/usr/local/bin`.
3. Write `/etc/byo-devices-server.toml`:
   ```toml
   host = "devices.example.org"
   acme = "you@example.org"      # Let's Encrypt writes there if something is wrong with the certificate
   ```
4. Copy [`byo-devices-server.service`](byo-devices-server.service) to `/etc/systemd/system`, and run `systemctl enable --now byo-devices-server`.
5. Run `byo-devices-server invite` for each new account. It prints a word that works once.

Then choose the server in Devices, with its name and that word. With Podman or Docker, use the [`Containerfile`](Containerfile) instead of 2 and 4.

With the unit above, the folder belongs to a user of its own, so commands run as `root` find it at `/var/lib/private/byo-devices-server`, which `/var/lib/byo-devices-server` leads to.

## Try it on one computer

`./try-devices.sh` in the main folder starts a server, and two desktops with a home folder each, which can be linked with each other. `byo-devices-server try <folder>`
is only the server: it listens on `127.0.0.1:7840`, everyone can have an account, and codes for emails are written to the terminal. People call it `localhost`. This is the
only server that devices talk to without encryption between them and it, as nothing of that leaves the computer.

## Settings

| | |
|---|---|
| `host` | Its name. Devices connect to `https://<host>` |
| `domain` | What is after the `@` in addresses, if it is something else. `https://<domain>/.well-known/webfinger` then has to lead to the one of `host` |
| `accounts` | `invited` (as it is without this), `open` or `closed` |
| `acme` | Your email address, to get certificates from Let's Encrypt |
| `certificate`, `key` | Files with your own certificate instead. They are read again when they change |
| `http` | Where to listen, usually `0.0.0.0:443`. Without `acme` or a certificate, it has to be an address of this computer, for a web server in front of it |
| `udp`, `finding` | `0.0.0.0:7843` for the mailbox, `0.0.0.0:7842` to tell devices their addresses |
| `folder` | `/var/lib/byo-devices-server`. Everything is in there |
| `open-relay` | `true` lets anyone use the relay. Otherwise these can: devices of accounts here, those of people they know, and `guests` (50) new ones for 15 minutes, as they need it for pairing |
| `speed` | Bytes for each second that a device can send over the relay, 4000000. `0` is without a limit |
| `links`, `all-links` | How many bytes of files each account can have there for *Send with a Link…* and *Ask for Files…*, 5000000000, and all of them together, 50000000000. With `links = 0`, there are none, and links only work in the network of whoever sends something |

For people who want to get back in with a password, emails have to work. The program `curl` sends them:

```toml
[mail]
server = "smtps://smtp.example.org"   # or smtp://smtp.example.org:587, with STARTTLS
from = "devices@example.org"
user = "devices@example.org"
password-file = "/etc/byo-devices-server.password"   # only root and the server should be able to read it
```

With the unit, give it that file with `LoadCredential=mail:/etc/byo-devices-server.password`, and set `password-file = "/run/credentials/byo-devices-server.service/mail"`.

### Behind a web server

With `http = "127.0.0.1:8080"`, something like Caddy can be in front of it: `reverse_proxy 127.0.0.1:8080`. It has to pass on WebSockets, has to let bodies of 5 MB through (`client_max_body_size` of nginx), and has to support
the key exchange X25519MLKEM768, as devices offer nothing less. Current versions of Caddy, nginx with OpenSSL 3.5, and HAProxy with that do. Devices can't ask for
their addresses then, as `finding` needs a certificate, so more connections go over the relay.

## Commands

`byo-devices-server` runs it. `invite` makes a word for one new account, `backup <file>` copies everything into a new file, also while it runs, `check` looks at
the settings and the database, and `status` says how many accounts, devices and messages there are. To restore a backup, stop the server and
put the file in the folder as `server.db`. A backup has the key of the server in it, so keep it as safe as the server itself.

## Only a relay

If someone runs an ordinary `iroh-relay` (1.7 or later, with X25519MLKEM768), devices can use it with its address, such as `https://relay.example.org`. Then there are no
addresses, no mailbox and no codes from afar, so devices find each other with QR codes, and only while both are on.

## What it keeps

- Logs of accounts, until someone deletes the account: there is no limit in time, but 16 MB for each. After that, only the ID is left, so
  that a device that was off can't bring it back.
- The keys of devices that were removed from an account, which don't get its log anymore.
- Sealed messages for 30 days. A device can have 10,000 of them or 64 MB, and at most 16 MB from the same sender.
- A piece of the recovery key of those who have chosen a way back in that needs it. It says nothing alone.
- How many days someone has to wait who wants to get back in, which the devices of the account choose (`Patience` in `api.rs`: 0, 1, 3, 7 or 14, and 3 at first). A longer time counts at once, a shorter one only after
  the time that it was before, and the server tells all other devices. Whoever has got back in can change it once a device from before is in the account again, or after 14 days. With a password, nobody waits if none
  of the devices was there for 30 days. A database of an older version gets the columns for this by itself at the start.
- For those with a password: their email address, a hash of one half of what is made from the password, and the other piece, which the other half opens. Whoever steals the disk
  can try passwords. After 10 wrong ones, only a device of the account can make it work again.
- Files for people with a link, sealed with a key that is only in the link, until it expires (30 days at most) or was used as often as it can be. The server sees how much there is, and
  who gets it from where. The page that decrypts them comes from the server as well, so whoever controls it could change the page to read what is opened from then on.
- Never addresses of where someone connects from. Limits for them are only in memory.

## How it works

`host.rs` has the network: the relay is `RelayService` of `iroh-relay`, with our pages next to it, and devices ask over a connection of iroh with the protocol in `api.rs`,
which `byo-devices` includes, too. So whoever asks is known by the key of the connection. `answers.rs` decides, `store.rs` has the database (SQLite), and `email.rs` calls `curl`.
Both `answers.rs` and `store.rs` get the time, so tests can wait for days.
