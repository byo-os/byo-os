# The firewall for the network

`byo-network-firewall` knows what others can connect to on this computer, and what its programs connect to, and changes that. It has no
firewall of its own: it works with the one that the system has. The window is a part of [`byo-rules`](../../apps/rules/RULES.md) (Firewall).

| | Incoming connections | Connections of apps |
|---|---|---|
| Linux | firewalld or ufw | OpenSnitch |
| macOS | only shows the built-in firewall, and opens System Settings | not possible without a system extension of Apple’s |

It never has the rights of an administrator, and never sees a password. The system asks for that, with polkit.

## Incoming connections

The one that is on counts, or else one that is installed, and firewalld first. They are looked at once someone opens the page, as some
systems want a password even for that.

- **firewalld** (`firewalld.rs`) is asked over D-Bus. Each change is made twice: in its configuration for the next start, and for now. The
  first one asks for the password, which then counts for some minutes. Zones that have networks are shown, and the default one. Rich
  rules, forwarding and so on aren’t shown. Turning it on and off is `systemctl enable` or `disable --now firewalld.service`.
- **ufw** (`ufw.rs`) only talks to root, so it is run with `pkexec`, which asks each time. Everyone can read whether it is on. The rules come
  from `ufw show added`, once someone presses “Show Rules”, which also works while it is off. After a change, they aren’t read again, as that would
  need the password again.
- **macOS** (`mac.rs`): `socketfilterfw`, only with what starts with `--get` and `--list`.

What someone types is either a port such as `8080/tcp` or `60000-61000/udp`, or a service that the firewall knows. Only rules that are in the
list can be removed. Programs are only taken from the folders of the system, and get their arguments without a shell.

## Connections of apps

The service of [OpenSnitch](https://github.com/evilsocket/opensnitch) holds back connections that no rule is about, and connects to a
window to ask. We are that window, instead of its own: `listen.rs` waits at the socket that is in its configuration
(`/tmp/osui.sock`), `snitch.rs` knows what is said, `proto.rs` has as much of the messages as is needed, and `http2.rs` with `hpack.rs`
as much of HTTP/2 as gRPC needs for one client on a local socket.

- Only root can connect. All others are sent away, as they could make up questions and read the rules.
- If its own window is open already, that keeps the socket, and the app says so. If ours has it, the other one doesn’t get any questions.
- A question is a card at the top of the screen, which doesn’t take the focus. It is [`only-people`](../../system/orchestrator/PERMISSIONS.md#only-people),
  and its buttons work after 0.8 seconds. OpenSnitch waits for 2 minutes, and then does what its `DefaultAction` says. The
  card says which that is. While it waits, that counts for all other new connections, too, so there is hardly ever more than one question.
- Rules are for the path of a program, and for one server, unless someone chooses otherwise. For programs that run others, such as Python,
  they are for the whole command.
- The last 300 different connections are in memory only. They aren’t written anywhere, and the ones before the start aren’t known.

Its rules that are more than that, such as lists of addresses, are shown and can be turned off, but not made here. The system firewall that
OpenSnitch has as well isn’t shown.

## The object

There is one, `network-firewall:main`, of the type `network-firewall`. Only programs with the profile `rules` may observe and ask it.

| Request | |
|---|---|
| `?status 0 network-firewall:main after=3 incoming` | Answers with `revision` and `content`, a [`State`](src/lib.rs) as JSON, once that is another one than `after`. With `incoming`, that part is read if nobody has yet, and with `again` in any case |
| `?change 0 network-firewall:main what=allow zone=public value=ssh` | Answers when it is done, or with an `error` for people |

| `what` | |
|---|---|
| `power` | `value=on` or `off` |
| `unlock` | Reads the rules of ufw |
| `zone` | Another default zone |
| `allow`, `remove` | A service or port, in a `zone` |
| `settings` | Opens System Settings on a Mac |
| `start-apps` | Turns the service of OpenSnitch on |
| `rule` | Turns the rule `value` of OpenSnitch on or off (`on=true`) |
| `delete-rule` | Deletes it |
| `decide` | The opposite of what has happened with the connection `value`, from now on |
| `install` | `firewalld` or `OpenSnitch` |

## Trying it

`cargo test -p byo-network-firewall` has invented answers of all of them, and speaks HTTP/2 with itself. With the real ones:

1. `sudo apt install firewalld`, then open Firewall. Allow `8080/tcp`, and look at `firewall-cmd --list-all`.
2. `sudo apt install opensnitch` without its window, then open a website in a browser that no rule is about.
