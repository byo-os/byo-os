# BYO/OS — Project Conventions

## Architecture

BYO/OS is a terminal-protocol-based desktop environment. All communication
happens via ECMA-48 APC escape sequences over stdin/stdout.

```
+----------+   stdout    +--------------+                   +------------+
|   App    |------------>| Orchestrator |------------------>| Compositor |
|          |<------------|   (router)   |<------------------|            |
+----------+   stdin     |              |   input events    +------------+
                         |              |
                         |              |--> Controls Daemon
                         |              |--> Text Daemon
                         |              |--> Media Daemon
                         +--------------+
```

- **Orchestrator** — launchd-like process manager + APC escape code router (the hub)
- **Compositor** — Bevy/wgpu GPU renderer (just another spoke)
- **Daemons** — System services (controls, text, media) that own rendering of their domain
- **Apps** — Userland programs in any language that can write to stdout

The orchestrator is the central hub. The compositor is symmetrical with apps
from the orchestrator's perspective — it's a client with surface_provider +
input_provider capabilities. SSH is the remote desktop protocol
(stdin/stdout = network transparency).

## APC Escape Sequence Protocol

Transport: APC sequences (`ESC _` ... `ST`), where ST is the two-byte
String Terminator `ESC \` (0x1B 0x5C).

```
ESC _ B <byo protocol payload> ST    -- BYO/OS protocol (B prefix)
ESC _ G <kitty graphics data> ST     -- Kitty graphics passthrough (G prefix)
```

Kitty graphics (`G`) commands are routed directly to the compositor,
out-of-band from the BYO/OS (`B`) protocol. They upload/manage image
data which the compositor holds as GPU-side resources. BYO/OS commands
can then reference these resources via props (e.g. as view backgrounds,
image fills, etc.). IDs are local to a client. Those that others see in its objects are global,
and can be used in their own. The two protocols are complementary: `G` manages
pixel data, `B` manages the object tree that uses it.

The orchestrator keeps uploaded images, up to 256 MB for each client, and sends them again
to a compositor that restarts or joins late (`images.rs`). Large ones are in shared memory:
`G` observers get the path of a file (`t=f`) and have to answer each with `i=<id>;OK` or an
error. If one can't open them (`EBADF`), as it runs on another machine, it gets the data
instead. Clients can only send the data itself.

Multiple commands can be batched inside a single APC sequence.
Whitespace and newlines between commands are ignored, allowing
readable indentation.

### Object model

The protocol is **type-agnostic**. Object types are freeform strings (e.g.
`view`, `layer`, `window`, `button`). A standard set of operations applies
to all types:

#### Object operations

| Op  | Form          | Meaning                                               |
|-----|---------------|-------------------------------------------------------|
| `+` | `+type id|_`  | Create or update (idempotent upsert, _ for anonymous) |
| `-` | `-type id`    | Destroy (including children)                          |
| `{` | `{`           | Push (begin children of last `+`/`@`)                 |
| `}` | `}`           | Pop (end children context)                            |
| `@` | `@type id`    | Patch props / set context                             |
| `::` | `::name { }` | Slot block (content projection, inside `{` `}` only)  |

Type and ID are positional. Props follow as `key=value` pairs.
Use `_` as the ID for anonymous objects (cannot be updated, deleted,
or referenced — internally assigned a unique ID). Only `+` supports
anonymous objects; `-` and `@` require a named ID. The orchestrator names
them `_anon-...`; that prefix is reserved.

`+` is a **full replace** — all props are set to exactly what's
specified (idempotent). `@` is a **patch** — only mentioned props
are modified, everything else is left untouched. In `@`, bare
`key` or `key=value` sets a prop, `~key` removes a prop:

```
+view sidebar class="w-64" order=0      ← full replace
@view sidebar order=1                    ← patch: update order, keep class
@view sidebar hidden ~disabled           ← add boolean, remove prop
```

Where objects go:

- `+` inside a block puts the object in that parent, moving it there if it
  is elsewhere. At the top level, a new object has no parent and an
  existing one stays where it is.
- Children mentioned in a block end up in the order they are mentioned.
  New ones go right after the child mentioned before them, or else right
  before the next existing child mentioned, or else at the end. Children
  that aren't mentioned stay. So `@view p { +view new @view first }`
  inserts, and `@view p { +view new }` appends.
- `+` on an existing ID with a different type replaces the object, with
  its children, in the same place.
- An object can't be put inside itself, or more than 256 levels deep.

`{` implicitly targets the object from the preceding `+` or `@`
command — this ensures the target always exists before pushing into it.
`@` can combine patching with context setting: `@view foo hidden { ... }`.

Objects carry arbitrary key-value props. The protocol itself does not
prescribe any specific prop names — interpretation is up to the receiver
(compositor, daemon, etc.). Visual attributes may be passed as props
on types the compositor handles directly (e.g. `class` on views).
Daemon-owned types like controls use semantic props (e.g. `label`,
`variant`) — the daemon decides how they look.

References such as `$img(1)`, `$buf(id)`, `$view(id)` and `$font(id)` only count in `font-family`, and in props whose name is or ends in `cursor`, `icon`,
`icons` or `image` (`byo::vars::may_refer`). Everywhere else they are text, which the orchestrator never changes.

`label=$t(save)` **without quotes** is the text of a `t` object of the same client, in props for text (`byo::vars::may_be_text`). The orchestrator puts that in its place, so nobody else ever sees
one. In quotes, it is only text. See [`LOCALIZATION.md`](services/localization/LOCALIZATION.md).

#### Slot blocks (content projection)

Slot blocks use CSS pseudo-element syntax (`::name { ... }`) to
partition children for content projection in daemon expansions:

```
+dialog d {
  ::header { +text title content="Settings" }
  ::_ { +button ok label="OK" }
}
```

- `::name` — named slot (e.g. `::header`, `::footer`)
- `::_` — default slot (receives bare unslotted children)
- Slot blocks can only appear inside `{ }` children blocks
- Both `+` and `@` support slot blocks in their children
- Slot blocks are consumed by the orchestrator during expansion
  rewriting and never reach the compositor

**Expansion side** — daemons declare slots in their `.expand` response:

```
.expand 0 {
  +view d-root class="dialog" {
    ::header { +text hdr content="Default Header" }
    ::_ {}
  }
}
```

The orchestrator matches app-side `::header` content to the daemon's
`::header` slot. If the app provides content, it replaces the daemon's
fallback. If not, the daemon's fallback content is used. `::_ {}`
with no fallback produces nothing when the app provides no bare children.

**Patch semantics**: `@` on daemon-owned types has additive slot
semantics — children in mentioned slots are added or updated, as in any
other block, and unmentioned slots are preserved. An explicitly empty
`::name {}` clears the slot (reverts to daemon fallback). Bare children
and `::_ { ... }` are the same thing: the default slot. The daemon is
only asked to expand again if props change, not for new content.

What a daemon puts into the objects of its expansion later, with ordinary commands, belongs to
the expansion as well, until the next one.

**Nested controls**: a slot block directly inside a claimed object in an
expansion provides content for that object. Anywhere else in an
expansion it is a placeholder. So a daemon can pass content on with
`+dialog d { ::_ { ::_ {} } }`.

**Conditional slots**: If a daemon's expansion conditionally omits
slots based on props (e.g. no `::header` when `variant=compact`),
app-provided content for those slots isn't shown. It reappears when a
prop value re-introduces the slot.

**State tree**: Slot nodes use qualified IDs with `::` separator
(e.g. `app:dialog::header`, `controls:d-root::_`).

#### Events

| Op       | Form                | Meaning                             |
|----------|---------------------|-------------------------------------|
| `!`      | `!type seq id`      | Event (input, control, etc.)        |
| `!ack`   | `!ack type seq`     | Acknowledge a received event        |

Events flow in both directions. The compositor/daemons send input
events to apps (pointer, keyboard, focus, control interactions), and
apps ACK them.

Each side maintains its own incrementing sequence counter for
messages it sends. Sequence numbers are **namespaced per event type**
— `!click 0`, `!keydown 0`, etc. each have independent counters.
No global counter needed. ACKs reference the event type and sequence
number: `!ack click 0` is unambiguous.

ACK carries a handling disposition for event bubbling:
- `handled=true` — event was consumed, stop propagation
- `handled=false` — event was not handled, bubble to parent

#### Pragmas

| Op  | Form                  | Meaning                                |
|-----|-----------------------|----------------------------------------|
| `#` | `#claim type,...`     | Claim ownership of object type(s)      |
| `#` | `#unclaim type,...`   | Release claim on object type(s)        |
| `#` | `#observe type,...`   | Observe final output for type(s)       |
| `#` | `#unobserve type,...` | Stop observing type(s)                 |
| `#` | `#redirect id`        | Route passthrough to named tty         |
| `#` | `#unredirect`         | Restore default passthrough (root tty) |
| `#` | `#handle type?req,..` | Register as handler for request(s)     |
| `#` | `#unhandle type?req,..`| Release handler registration           |
| `#` | `#tap type!event,..`  | Tap (eavesdrop) events for type(s)     |
| `#` | `#untap type!event,..`| Stop tapping events                    |

Pragmas are fire-and-forget stream directives — they have no
sequence numbers and no responses. They manage subscriptions and
passthrough routing.

**Two subscription modes:**

| Command | Mode | Meaning | Counterpart |
|---------|------|---------|-------------|
| `#claim type` | Expand | "I own this type — send me `?expand`" | `#unclaim type` |
| `#observe type` | Consume | "I consume final output for this type" | `#unobserve type` |

**Claim** is singular — only one daemon can claim a type at a time.
A claim means the daemon receives:
- All `?expand` requests when any app creates/updates that type
- All input events targeted at objects of that type
- Also for those that the daemon itself makes, such as a button in a window of its own
- All of them again if it has released the type with `#unclaim` in between, such as in the same batch

**Observe** is plural — multiple processes can observe the same type.
Observers receive the final expanded output. Use cases:
- Compositor observes `view`, `text`, `layer`, `tty` → renders them
- Accessibility service observes `view`, `text` → builds a11y tree

**Passthrough routing:** `#redirect id` routes passthrough bytes
(plain text/VT100 output outside APC sequences) to the named tty
entity. `#redirect _` discards passthrough. `#unredirect` restores
routing to the implicit root tty (`/`).

For example, the controls daemon at startup:
```
\e_B #claim button #claim slider #claim checkbox \e\
```

After this, any `+button` from any app triggers a `?expand` to
the controls daemon.

**Request handler registration:** `#handle type?request,...` registers
the process as the handler for custom requests targeting objects of the
specified types. Targets are `type?request` pairs (e.g. `view?measure`,
`button?accessibleDescription`). Singular ownership per pair, like
`#claim`. `#handle type?expand` is rejected — use `#claim` for
expansion handling.

The orchestrator routes custom requests using a **3-tier strategy**:
1. **Explicit handler**: `handlers[(obj_type, request_kind)]`
2. **Owner**: the process that created the target object (but for `?measure` of something that a daemon has
   drawn, the third one comes first, as the owner can't know where it is)
3. **BFS fallback**: walk expansion children to find a type with
   an explicit handler (e.g. `?measure` on a `button` → finds a
   `view` child → routes to compositor)

**Event tapping:** `#tap type!event,...` registers the process to
receive read-only copies of events matching the given (type, event)
pairs. Plural — multiple processes can tap the same pair. Tap copies
are fire-and-forget: they carry the original sender's sequence number,
use the fully qualified target ID, and include a `tap` flag prop.
The event sender and primary recipient are excluded (self-suppression).
Use case: multi-compositor sync (e.g. scroll position replication).

#### System-injected props

The orchestrator injects the following props during routing:

- `kind=<type>` — added to `?expand` requests with the original
  object type being expanded
- `in=<id>` — added to `?expand` requests if the object is directly in another one that the
  same daemon renders, such as a `list-item` in its `list-view`
- `device=<name>` — added to `?expand` requests if the object is on a phone or so, which the closest object around with `device`
  says, or else its screen. If it changes, the daemon is asked again
- `seat` — in events, requests and messages, it is qualified like an ID
- `tap` — boolean flag on event tap copies, indicating the event
  is a fire-and-forget eavesdrop copy (no ACK expected)

#### Requests and responses

| Op  | Form                   | Meaning                             |
|-----|------------------------|-------------------------------------|
| `?` | `?expand seq id`       | Request daemon expansion            |
| `?` | `?kind seq target`     | Generic/custom request              |
| `.` | `.expand seq { body }` | Expansion response with body        |
| `.` | `.kind seq props`      | Generic/custom response             |
| `.` | `.kind target props`   | Standalone message (fire-and-forget) |

Requests (`?`) and responses (`.`) handle daemon interactions.
`?expand` expects a `.expand` response from the daemon.

If nobody can handle a custom request, or whoever got it ends first, the
orchestrator answers with `error=unhandled`. In the same way, events for a
program that has ended get `handled=false`.

**Standalone messages** (`.kind target`) are fire-and-forget
imperatives directed at objects. Distinguished from responses on the
wire by the absence of a sequence number — the token after the kind
name starts with a letter (target ID) rather than a digit (seq).
Routed using the same 3-tier handler resolution as requests but with
no response expected. Use cases: `scroll-to`, `focus`, `text`, etc.
If nobody handles one for an object of the sender yet, such as `focus` before the
compositor is there, it waits for the next `#handle` that fits.

`?expand` carries the qualified ID and original props (e.g.
`?expand 0 notes-app:save kind=button label="Save"`). The daemon
responds with a grammar-scoped `.expand` containing compositor-native
commands:

```
\e_B
  .expand 0 {
    +view save-root class="inline-flex px-4 py-2 rounded bg-blue-500" {
      +text save-label content="Save" class="text-white"
    }
  }
\e\
```

#### Reserved event, pragma, and request names

Unqualified names are reserved for BYO/OS built-ins.
Third-party events/requests must use dot-qualified names (same rule
as type names).

Known built-in events parse as keywords with typed fields in the
`byo` library. Unknown events parse into a generic form, keeping
the protocol extensible.

**Input events (`!`):**
- `click`, `keydown`, `keyup`, `pointer`, `scroll`, `pinch`
- `focus`, `blur`, `resize`
- `fit` — how large a view would have to be so that nothing in it scrolls
- `textinput`, `composition` — finished and unfinished text to insert
- `dragover`, `dragleave`, `drop`, `dragtarget`, `dragend` — dragging something

**Event responses (`!`):**
- `ack` — acknowledge a received event

**From the orchestrator (`!`):**
- `ping` — asks whether a program still responds: `!ping seq _`

**Pragmas (`#`):**
- `claim` — claim ownership of an object type
- `unclaim` — release claim on an object type
- `observe` — observe final output for a type
- `unobserve` — stop observing a type
- `redirect` — route passthrough to a named tty
- `unredirect` — restore default passthrough routing
- `handle` — register as handler for (type, request) pairs
- `unhandle` — release handler registration
- `tap` — tap (eavesdrop) events for (type, event) pairs
- `untap` — stop tapping events

**Requests (`?`):**
- `expand` — request daemon expansion

**Responses (`.`):**
- `expand` — expansion response with body

**Future (reserved):**
- `touch`, `gesture`, `paste`

The orchestrator uses ACKs for **liveness detection** (`liveness.rs`).
A program that hasn't answered anything for 5 seconds (or longer, while nothing is sent to it) gets `!ping seq _`,
to be answered with `!ack ping seq` like any other event. It should
come from the main loop, not from a thread that only reads, unless the
main loop is waiting for something. If a
program that has answered pings before doesn't for 10 seconds, it isn't
responding. If it has `restart`, it is ended, and starts again. Programs
that never took part in the protocol's exchanges aren't sent pings, and
those that ignore them are left alone.

For each program that runs, there is an `orchestrator:<name>` object of
type `process`, with the flag `not-responding` while that is so. A window
manager can `#observe process` to show it.

#### Orchestrator frame coordination

When an app sends commands involving daemon-owned types (e.g.
`+button`), the orchestrator cannot pass them directly to the
compositor — the daemon must expand them into renderable primitives
first.

The orchestrator handles this by **buffering the batch, expanding
daemon types, and rewriting** before sending to the compositor.
The compositor only ever sees native types (`view`, `layer`, `text`).

**Full flow:**

1. App (`notes-app`) sends a batch:
   ```
   +view sidebar {
     +view child1
     +button save label="Save"
     +view child3
   }
   ```
2. Orchestrator buffers the batch, recognizes `button` routes to
   the controls daemon
3. Orchestrator sends `?expand 0 notes-app:save kind=button label="Save"`
   to the controls daemon
4. Controls daemon responds with a grammar-scoped expansion:
   ```
   .expand 0 {
     +view save-root class="inline-flex px-4 py-2 rounded bg-blue-500" {
       +text save-label content="Save" class="text-white"
     }
   }
   ```
5. Orchestrator applies the batch and the expansion to its state tree,
   works out how each observer's view of the tree changed, and sends
   the difference, with the expansion in place of the button:
   ```
   +view notes-app:sidebar {
     +view notes-app:child1
     +view controls:save-root class="inline-flex px-4 py-2 rounded bg-blue-500" {
       +text controls:save-label content="Save" class="text-white"
     }
     +view notes-app:child3
   }
   ```
6. Requests, messages and events that came with the batch follow

The state tree holds what each client wrote, separately. What an observer
sees is always computed from it (`view.rs`), never from the commands that
led there, so an observer that joins late gets the same tree. The
`consistency` test checks this with random histories.

The orchestrator tracks a **refcount per batch** (WaitGroup pattern).
Each daemon-bound command increments it; each `.expand` response
decrements it. When the count reaches zero, the rewrite is performed
and the batch is flushed. Daemons can trigger further daemon work
(e.g. controls → text daemon), which increments the count again
before it decrements — naturally handling nested expansion.
A daemon that doesn't answer within 5 seconds no longer holds up the
batch; its expansion is added when it arrives. `!ack` and responses are
never held back.

**Scoping and ordering:** Each APC sequence is an independent
batch/transaction. Only `B` batches containing daemon-owned types
need expansion; batches with only compositor-native types need no
rewriting. However, **all output from the same client** is delivered
to the compositor in order — this includes `B` batches, `G` (kitty
graphics) commands, and plain text/VT100 output. If a `B` batch is
waiting for daemon expansion, all subsequent output from that client
is held until the expansion completes and the batch is flushed.
This ensures the compositor never sees a graphics upload or text
update that was meant to follow a not-yet-expanded UI change.
Different apps' output streams are independent and do not block
each other.

#### State reduction and crash recovery

The orchestrator maintains a **reduced state** for every object: the
latest `+` merged with all subsequent `@` patches, producing the
equivalent of a single `+` with the final props. This enables:

**Daemon crash recovery:**
1. Daemon disconnects — orchestrator removes all `daemon:*` nodes
   from the compositor
2. Daemon restarts, re-claims types via `#claim`
3. Orchestrator replays the reduced state for all objects of the
   daemon's claimed types as `?expand` requests
4. Daemon re-expands everything, compositor gets fresh subtrees

The orchestrator starts processes that crash again (`supervisor.rs`), waiting longer
each time. `restart` and `essential` in `system.toml` change that. The past
output of ttys isn't part of the state, so a compositor that restarts doesn't get it
again, nor the images that were put into it.

**Saved state:** What a client knows that nobody else does, such as text
that was typed but not submitted, would be lost in a crash. It can have
the orchestrator keep it in objects of the reserved type `state`:

```
+state notes for=notes-app:title text="Shopping li"
```

These aren't part of the tree, and no observer sees them. If the client
crashes, the next one of that name gets them all as `+state` before
anything else, unless the object that one is `for` is gone. They are
dropped when it ends by itself, after 3 crashes in a row (they may be the
cause), or with the orchestrator, as they are only in memory. A client can
have 16 MB of them. The text daemon keeps text, selections and focus there,
but not passwords or the undo history.

**Late daemon startup:** Apps can create daemon-owned types before
the daemon has connected. The orchestrator buffers the commands.
When the daemon subscribes, it receives the full replay. The UI
may tear briefly (compositor-native content appears before daemon
chrome) but this is graceful degradation, not failure.

**App crash recovery:** The orchestrator holds the reduced state
and can replay it to a restarted app or a newly connected
compositor.

The idempotent `+` design makes replay lossless — the same reduced
command always produces the same result regardless of prior state.

#### Lexical rules

| Token         | Pattern                      | Examples                                  |
|---------------|------------------------------|-------------------------------------------|
| Type name     | `[a-zA-Z][a-zA-Z0-9._-]*`    | `view`, `button`, `org.mybrowser.WebView` |
| ID (local)    | `[a-zA-Z][a-zA-Z0-9_-]*`     | `sidebar`, `item1`, `item1-label`         |
| ID (qualified)| `client:id`                  | `notes-app:save`, `controls:save-bg`      |
| Prop name     | `[a-zA-Z][a-zA-Z0-9_-]*`     | `class`, `content`, `order`               |
| Prop value    | unquoted, `"..."`, or `'...'`| `0`, `move`, `"px-4 py-2"`, `'hi'`        |
| Sequence num  | `[0-9]+`                     | `0`, `12`, `1042`                         |

Unquoted prop values match `[^\s{}="'~\\,!?]+`, so lists need quotes. Single and double quotes
are interchangeable. Quoted strings support backslash escape sequences
(see [`GRAMMAR.md`](GRAMMAR.md)). Bare values do not support escaping.

Negative values work bare after `=`: `x=-91.4`, `translate-x=-100`.
The `-` must be immediately followed by a word (no space). At the top
level, `-` still starts a destroy command (`-view id`).

Unqualified type names (no dots) are reserved for BYO/OS built-in
types — those shipped with the compositor and first-party daemons
(e.g. `view`, `layer`, `text`, `button`, `slider`). Third-party
daemons must use dot-qualified names with a reverse-domain convention
(e.g. `org.mybrowser.WebView`). IDs and prop names do not use dots.

#### Formal grammar

See [`GRAMMAR.md`](GRAMMAR.md) for the complete PEG grammar defining
the command language within APC payloads.

#### ID scoping

IDs are **local per client** (per process/connection). Apps use bare
IDs (`save`, `sidebar`). The orchestrator assigns each client a name
at connection time and qualifies IDs internally.

Daemons use **qualified IDs** (`client:id`) to reference cross-client
objects. The tree freely mixes nodes from different clients — client
namespaces control **ownership**, not tree position:

```
notes-app:sidebar              ← app owns
  notes-app:save-btn           ← app owns (the +button)
    controls:save-bg           ← controls daemon owns
      controls:save-label      ← controls daemon owns
```

Each client can only mutate nodes in its own namespace (enforced by
the orchestrator). It can put its own nodes inside another client's,
with `@type other:id { ... }` and no props, but not sort or clear what others have there. Nested colons (`a:b:c`) are reserved for future
use.

### Examples

Conceptual wire format (`\e_` = `ESC _`, `\e\` = ST).

A view with a text child:

```
\e_B
  +layer content order=0
  +view greeting class="p-4" {
    +text label content="Hello, world" class="text-2xl text-white"
  }
\e\
```

Sidebar with nested children:

```
\e_B
  +view sidebar class="w-64 h-full bg-zinc-800" {
    +view item1 class="px-4 py-2" {
      +text item1-label content="Network"
    }
    +view item2 class="px-4 py-2" {
      +text item2-label content="Display"
    }
    +view item3 class="px-4 py-2" {
      +text item3-label content="Sound"
    }
  }
\e\
```

Controls (rendered by the controls daemon — apps pass semantic props only):

```
\e_B
  +button save label="Save"
  +button cancel label="Cancel"
\e\
```

Destroying an object (also removes its children):

```
\e_B -view item3 \e\
```

Patching props on an existing object:

```
\e_B @view sidebar disabled ~tooltip \e\
```

Appending children to an existing object later:

```
\e_B
  @view sidebar {
    +view item4 class="px-4 py-2" {
      +text item4-label content="Storage"
    }
  }
\e\
```

Events (compositor/daemon → app):

```
\e_B
  !click 0 save
  !keydown 0 sidebar key=a code=KeyA mod-ctrl seat=compositor:seat
  !pointer 5 content x=120 y=45 type=move
  !focus 0 sidebar
  !resize 0 surface width=1280 height=720
\e\
```

App ACKs:

```
\e_B
  !ack keydown 0 handled=true
  !ack click 0 handled=false
\e\
```

Daemon claims (fire-and-forget, no response needed):

```
\e_B #claim button #claim slider #claim checkbox \e\
```

Expansion request (orchestrator → daemon):

```
\e_B ?expand 0 notes-app:save kind=button label="Save" \e\
```

Expansion response (daemon → orchestrator, grammar-scoped body):

```
\e_B
  .expand 0 {
    +view save-root class="inline-flex px-4 py-2 rounded bg-blue-500" {
      +text save-label content="Save" class="text-white"
    }
  }
\e\
```

### Controls

`switch`, `radio-group`, `segmented`, `tabs`, `stepper`, `progress-bar` and so on are in
[`services/controls/CONTROLS.md`](services/controls/CONTROLS.md), as is `navigation-view`, which is a
sidebar or one page after the other, depending on how much space there is. Classes such as `md:flex-row`
and `@md:flex-row` depend on that, too.

There are also `dial`, `spinner`, `status-light`, `help-button` and `hyperlink` (not `link`, which connected devices have). What says something only with a color has to say
it with a shape or word, too, if `appearance` has `differentiate-without-color`.

Numbers, money, phone numbers, card numbers, IP addresses and so on are a `text-field` with a `format`, such as `format=currency`, `format=br.cpf` or a mask of your own, which
also says what is wrong in `problem`. Never write such checks again: they are in `libs/masks`. A `combo-box` suggests what one can also write, and a
`token-field` has several things, such as people. See [`services/text/FIELDS.md`](services/text/FIELDS.md) and [`MASKS.md`](libs/masks/MASKS.md).

The documents of a window are tabs of a `tab-view`, which can also be at the side, and has an overview of them. See
[`services/controls/TABS.md`](services/controls/TABS.md).

Questions, confirmations and errors are an `alert`, which makes its own window, and has its buttons in the same places
everywhere: `+alert ask parent=w title=… text=… buttons="delete=Delete\ncancel=Cancel" danger=delete`, answered with
`!press`. See [`services/controls/ALERTS.md`](services/controls/ALERTS.md). In Rust, there is `byo_kit::alert`.

What is in a sheet is a `dialog`, whose buttons are in slots that say what each is for: `::confirm`, `::cancel`, `::danger` and so on. They are in a row at the end on a
computer, and in a bar at the top on a phone, so never draw that row yourself. In Rust, use `byo_kit::page::Sheet` and `dialog::Actions`. See
[`services/controls/DIALOGS.md`](services/controls/DIALOGS.md).

### Words in the interface

All text for people follows [`services/WORDING.md`](services/WORDING.md): standard terms as on macOS (“Restore Defaults”, not “As usual”), Title Case for
menus, buttons and sidebars, sentence case for the rest, hints only if they help, errors that say what failed and why.

### Languages

Our programs in Rust translate what they say with macros of the kit, such as `tr!("Delete “{name}”?", name)` and `trn!("{count} note", "{count} notes", n)`, from `assets/locale/<language>/<crate>.po`. Every text for
people goes through one of them, and dates, numbers and money through `byo_kit::formats`. Run `cargo run -p byo-strings update` after changing texts, and translate what is new with the words of
`assets/locale/glossary`. CI checks that nothing is missing. See [`libs/strings/STRINGS.md`](libs/strings/STRINGS.md). `byo-translations` is an app for these files, see
[`apps/translations/TRANSLATIONS.md`](apps/translations/TRANSLATIONS.md).

For other programs, `byo-localization` translates what they say. An app ships `.po` files (`+catalog main path=…`), makes a `t` for each text, such as `+t left message="{count} note" plural="{count} notes" arg-count=3`, and shows it with
`content=$t(left)` (`Prop::refer` in Rust). What isn't shown, such as the name of a file, is asked for with `?text 0 main message=Untitled`, also in another `language`. If the language changes, so do all texts, without the app. Words such as “Cancel” are translated already. Never put sentences together from parts, and give what people have
written as an argument. Arabic and Hebrew go from right to left: views with `dir-auto` are turned around, if they use `ps-4`, `me-2`, `start-0` and `border-s` instead of `pl-4` and so on. Places that are computed are `start=` and `translate-start=`, with events from `byo_kit::mirror::event`; what must stay gets `dir-ltr`. See
[`services/localization/LOCALIZATION.md`](services/localization/LOCALIZATION.md).

### Lists

`list-view` and `grid-view` of the controls daemon place items and handle selecting them. The
app says how many there are, and `!range` which of them it has to make, so they can be of any
length. Those with letters as headings say so with `sections` (`byo_kit::letters`), and get an index of them at the side on phones. See
[`services/controls/LISTS.md`](services/controls/LISTS.md).

### Colors

Views should use colors by what they are for, such as `bg-surface`, `text-fg` and `bg-accent`.
The compositor makes them dark or light, as the `appearance` object says. See
[`system/compositor/THEME.md`](system/compositor/THEME.md).

### Themes

What common controls, menus, windows and so on look like are names such as `skin-button skin-button-pressed`, which the
compositor knows the classes of. A theme is a TOML file that gives them others, and other colors and sizes. `byo-settings` makes
`skin` and `palette` objects from it, with the colors that people choose for it if it has `[colors]`. Without one, all looks as described here. If you change how a common control looks, change the
skin, and look at it in the other themes, too. Skins can also have images from the folder of the theme (`[images]`), and windows of `glass`, see [`LAYERS.md`](system/compositor/LAYERS.md#glass). See [`system/compositor/THEMES.md`](system/compositor/THEMES.md) and
[`assets/themes/THEMES.md`](assets/themes/THEMES.md).

### Scale

Everything can be larger or smaller, and drawn at exactly that size or at a whole scale that is then made smaller. Programs that draw by
themselves always hear a whole `scale`. See [`system/compositor/SCALE.md`](system/compositor/SCALE.md).

### HDR and wide gamut

A `buffer` says what its numbers stand for with `color`, such as `bt2020-pq`. While a screen shows HDR, everything is drawn as light in
floating-point numbers, where 1 is the white of everything else. Otherwise, all is converted to sRGB. New passes of the compositor must not cut off
what is above 1. See [`system/compositor/COLOR.md`](system/compositor/COLOR.md).

### Without a GPU, and e-ink

`byo-compositor --software` draws everything without a GPU, with `libs/raster`, also by itself if there is none. `--software=plain` has no
blur and reflections, `--software=direct` draws right into the picture of the screen without compositing, as desktops once did, and `--eink` is for
paper with few colors, which can be a list of inks (`--eink=inks:black,white,orange`). `--colors=565`, `256`, `16` and so on are for old screens: with 256, a part of
the palette follows what is shown. Photos, videos and plain areas each get another kind of dots. Reverse video is `backdrop-invert`
for areas and `edges="inverted"` for lines. Letters of whole pixels are made from any font, also with a GPU if
`text-smoothing` of `appearance` says so, and single ones can be drawn by hand, see
[`TUNED.md`](https://github.com/byo-os/tuned-fonts/blob/main/tuned/TUNED.md). A new material, effect or pass of the compositor needs its counterpart in `software/collect.rs` and there. See
[`system/compositor/SOFTWARE.md`](system/compositor/SOFTWARE.md) and [`RASTER.md`](libs/raster/RASTER.md). What draws and how many colors there are can change
while it runs (`renderer` and `colors` in the domain `display`). Each `screen` says so, and classes such as `few-colors:`, `mono:` and `software:` follow. It can be built without the feature
`gpu`, so types of Bevy's renderer come from `crate::gpu` there, and only what draws with a GPU may use it directly. How to keep components small is in
[`MEMORY.md`](system/compositor/MEMORY.md).

### Without another desktop

`byo-compositor --kms` has the whole screen of a Linux console by itself, without winit, a GPU, cage or Wayland: screens on KMS or `/dev/fb0`, input from libinput or the
kernel, and changing consoles. A screen has `mode` and `depth`, which can change while it runs. What draws only knows an `Output` (`software/output.rs`), which windows
are, too. `kms-test/run.py` tries all of it in QEMU. See [`system/compositor/KMS.md`](system/compositor/KMS.md).

### Several screens

Each is a `screen` object, and shows a part of one plane, whose 0 is the corner of the main one. What is at the top level is on the main one, unless it says `screen=<id>`.
`byo-compositor --screens 2` opens two windows. `virtual-screen` and `screen-copy` give the picture of one to a program (the latter also `of` a view), and `--headless` has only those. In Rust, use `byo::screens`. See
[`system/compositor/SCREENS.md`](system/compositor/SCREENS.md).

### Relief

Everything is flat, except for the buttons of windows and those in toolbars, menus and the dock, which are
bubbles, with `bubble`. Ordinary buttons have an outline and a bit of `relief` that one hardly notices. A `toolbar` has buttons, groups of them and other things, which people can change without the
app knowing about it, see [`services/controls/TOOLBARS.md`](services/controls/TOOLBARS.md) and
[`BUTTONS.md`](services/controls/BUTTONS.md). Views can also be raised and lit like our icons, with `relief`. See [`system/compositor/RELIEF.md`](system/compositor/RELIEF.md).

### Layers

Views do layout, layers choose what is drawn into what. A `layer` at the top level
or in a `window` is a plane in 3D space. Inside a view or layer it takes part in
the layout, and is drawn on its own to be composited with effects such as
`opacity` and `backdrop-blur`. See
[`system/compositor/LAYERS.md`](system/compositor/LAYERS.md).

### Text

A `text` can have parts in other styles with `spans="0-5 font-bold"`, and carets, selections and so on with
`marks="3 bg-fg, 0-2 bg-selected"`. See [`system/compositor/TEXT.md`](system/compositor/TEXT.md).

Lines go from top to bottom with `writing-vertical-rl` (Japanese) and `writing-vertical-lr` (Mongolian) on a text or view, as `writing-mode` in CSS. Interfaces for Mongolian are a
beta: the frames of windows stay, and what has `flow-auto` in them is turned. What an app computes from events goes through `byo_kit::mirror::event`, as for right to left. Text that is shown for its
letters, such as a sample of a font, gets the class from `mirror::flow_of(text)`, as Latin stays horizontal. What people read or write themselves offers `mirror::CHOICES`. Try an app with
`byo-settings write region vertical always`. See [`VERTICAL.md`](system/compositor/VERTICAL.md).

### Buffers

A program that draws by itself shares memory in a `buffer`, which any view can show with
`background-image="$buf(id)"`. Only where the memory is goes over stdout, not what is in it:

```
+buffer pixels path=/proc/123/fd/4 width=640 height=480 format=xrgb8888 frame=0
@buffer pixels frame=1 damage="0 0 64 64"
```

`.release` says that the memory may be drawn to again, and the answer to `?frame` that it
is time for the next one. See [`system/compositor/BUFFERS.md`](system/compositor/BUFFERS.md).

### Windows

The window daemon owns `app-window`, and draws its frame. It says how large a window should
be with `!configure`, and the app answers with a new size and content in the same batch.
See [`services/windows/WINDOWS.md`](services/windows/WINDOWS.md).

A dialog about one window is a `sheet` of it, which hangs below its toolbar, or is a window or box of its own if the theme wants that
(`sheet-look`). Apps don't have to know, but have to take `!close` like Cancel.

Small panels next to something, such as a selected word, are a `floating-panel` with an `anchor` (in Rust, `byo_kit::floating`). People can move them,
and they look like small windows of the theme. Don't draw your own.

Windows come out of what someone has pressed. Whatever opens another program passes on `byo_kit::opening::asked_by(props)` of the event in `?launch` or
`?open`. `byo-apps` makes a `token` for that, which the kit puts on the next window of the app, so nobody has to guess which one is meant. See
[Tokens](services/windows/WINDOWS.md#tokens).

What windows go to is a dock, a taskbar with a button for each, or icons on the desktop for those that are minimized (`style` in the domain `dock`, or `dock-look` of the theme). The first two have
live previews of windows. See [`apps/launcher/TASKBAR.md`](apps/launcher/TASKBAR.md). The menu with all apps has several styles and pinned apps, which can also be on
the desktop, see [`ALL-APPS.md`](apps/launcher/ALL-APPS.md). With `panel-look=taskbar` of the theme, `byo-panel` is at the end of the
taskbar instead of the top of the screen, in a view that the launcher's `status-area` names, see [`DESKTOP.md`](services/DESKTOP.md#the-end-of-a-taskbar). Any view can show another one with
`background-image="$view(id)"`, if it may, see [`LAYERS.md`](system/compositor/LAYERS.md#pictures-of-views).

A window about a file says so with `path`. In a toolbar, its title is a `document-title`, with an icon that can be dragged. What opens
files passes on `from`, so that windows come out of icons.

With `decorations=overlay`, the content fills the window, and the buttons are on top of it. What
covers something is its safe area, which all that is inside inherits: use classes such as `pb-safe` and
`px-safe-top-or-2` instead of numbers. See
[`system/compositor/SAFE_AREAS.md`](system/compositor/SAFE_AREAS.md).

### Clipboard, and drag and drop

Whoever has copied something has a `clipboard` object with the MIME types that there are.
Others get the data with `?paste`, only when they need it, as a `path` to shared memory or a
file if it is large. If the owner ends, `byo-clipboard` takes over. What someone drags is a
`drag` object that works the same way. The objects below it get `!dragover`, and one per seat
can be dragged. See
[`system/compositor/CLIPBOARD.md`](system/compositor/CLIPBOARD.md).

`byo-shelf` holds what someone drags until they drag it on, without the source or target knowing. So a source can have several
`drag` objects at once (`byo_kit::drags`), and must not take a release of the pointer for the end of one. Drags that only make sense
where they are from have `hold=none`. See [`services/shelf/SHELF.md`](services/shelf/SHELF.md).

`byo-clipboard` also keeps what was copied before, and has a panel for it (⌃⌘V). The app is `byo-clipboard-history`. See
[`services/clipboard/CLIPBOARD_HISTORY.md`](services/clipboard/CLIPBOARD_HISTORY.md).

### Colors, pictures, marks and printing

`byo-pickers` has a `color-well`, a `color-dialog` (one panel for each app, which isn't modal, or a sheet with `modal`), a `color-picker`
and its pieces, such as `color-slider`, `color-wheel` and `color-crayons`, an `image-picker` that also crops, an `annotation-view` to draw
on pictures and PDFs, and a `print-dialog`. A `code-scanner` reads QR codes with a camera, and says `!found`. What is in one is only data:
`byo_codes::meaning` says what it is for, and nothing may be opened before someone has chosen that. `byo-color-meter` shows the color of what is below the pointer. See
[`services/pickers/PICKERS.md`](services/pickers/PICKERS.md).

### Sharing

`byo-share` shows who can get a file, link or text: `+share s parent=w paths=…`. Apps that take something say so with
`X-BYO-Share` in their `.desktop` file, and get `!share`. People can add targets as files. The button for it is
`byo_kit::share::button`, in the same place everywhere. See
[`services/share/SHARE.md`](services/share/SHARE.md).

### Notifications, tray icons and so on

What programs tell the desktop are ordinary objects that others observe: `notification`,
`task` (whatever takes long, with how far it is), `tray-item`, `menu`, `media-player` and `appearance`, which says whether everything should be
dark. `byo-panel` shows them, and the menu bar of the active window (a `menu` with `window`).
With `menu-bar` in `appearance`, menus are in windows (drawn by `byo-windows`) or a panel whose submenus can be torn off. Apps do nothing for it.
The menus Edit and Window are the same everywhere. What has the focus says in `app-actions` what can be done, and apps only add
what is special, with `standard`.
`byo-popups` draws all menus. `byo-commands` finds what is in them, and what apps have in
`commands` objects, with ⇧⌘P (see [`apps/commands/COMMANDS.md`](apps/commands/COMMANDS.md)). `byo-menus` has menu bars for apps without one, from files that
anyone can write (see [`services/menus/MENUS.md`](services/menus/MENUS.md)). `byo-dbus` makes the same objects for programs that use D-Bus. See
[`services/DESKTOP.md`](services/DESKTOP.md) and
[`services/dbus/DBUS.md`](services/dbus/DBUS.md).

### Widgets, live activities and icons that change

`byo-widgets` shows small pieces of other programs, which say ahead of time what there is to see, and are only started for that: widgets in Control
Center, icons such as the calendar with its day (wherever there is `app:byo-agenda`), and the `ui` of a `task`, `notification` or `tray-item`. A `task`
with `ui-leading` and `ui-trailing` is also in the bar, and around the camera of a screen. Each provider has a file in `services/widgets/widgets` or next to the
person's other settings. In Rust, implement `byo_kit::widgets::Provider`. Ours are in `services/widgets/standard` (a group for each file), `services/widgets/tiny` (a
program for each) and `widgets.rs` of apps that have a mode `--widgets`. If what an app's widget shows has changed, it says so with `widgets::changed`. Nobody gets to
know when someone looks at a widget without a `widget-watcher`, which others have to ask for. A new widget that needs something of a daemon needs a profile in `firewall.toml`.
See [`services/widgets/WIDGETS.md`](services/widgets/WIDGETS.md).

### Apps in the background

`byo-background` wakes apps while they are closed, so that they can get news and change their badge: those with `background = 30` (minutes) in their `app.toml`
are started with `--background`, without a window, with what others leave of the processor, and for two minutes at most. They tell people something with a
`background-notification`, and end by themselves. See [`services/background/BACKGROUND.md`](services/background/BACKGROUND.md).

### GTK, Qt and Wine

`byo-toolkits` makes themes for them that look like our controls, with the colors, corners and
sizes of the compositor's `theme` objects, and a visual style for Windows programs in Wine. If a control in `services/controls` gets something else
than those, `services/toolkits` needs it, too. See [`services/toolkits/TOOLKITS.md`](services/toolkits/TOOLKITS.md).

### Settings

`byo-settings` works like `defaults` on a Mac: domains with keys, in TOML files that people can
edit. A `setting` object is told about one with `!change`, and `.set` changes it. `appearance` and
`key-bindings` (whether ⌘ is used as on a Mac) are made from them. `byo-config-editor` shows and changes all of them, with
`?read` and `?edit`. See
[`services/settings/SETTINGS.md`](services/settings/SETTINGS.md). Times, dates, temperatures and distances for people follow the `region` object: in
Rust, write them with `byo_kit::formats`, such as `formats::time(&time, "%-d %B %Y at %H:%M")`. What `strftime` writes by itself is in English.

### Sound, networks and power

`byo-hardware` has objects for loudspeakers, networks, Bluetooth, the battery and brightness, from PipeWire,
NetworkManager, BlueZ and UPower. Others show them, and change them with `.set` and `?connect`. It also has the clock, the language,
printers, users and disks, and `?configure` for networks, which goes back by itself if that cuts someone off. See
[`services/hardware/HARDWARE.md`](services/hardware/HARDWARE.md). `byo-mixer` (Audio Mixer) has the volume and device of each app, and a switchboard
where people drag cables between apps and devices, with `.link` and `.unlink`. See [`apps/mixer/MIXER.md`](apps/mixer/MIXER.md).

### Calendars

`byo-calendar` reads and writes folders of `.ics` files, reminds of what is in them, and answers `?events`. The app for
them is `byo-agenda`. It also has reminders, in `reminder-list` objects, and answers `?reminders`. The app for those is
`byo-reminders`. See [`services/calendar/CALENDAR.md`](services/calendar/CALENDAR.md).

### Weather

`byo-weather` gets forecasts from MET Norway for the places that people have added, and answers `?forecast`. It asks nobody before
someone has allowed it, and only while a `weather-viewer` shows it. The app is `byo-forecast`. See
[`services/weather/WEATHER.md`](services/weather/WEATHER.md).

### Wallpapers from the web

`byo-wallpapers` gets pictures for the desktop from Wikimedia Commons, the Art Institute of Chicago or The Met, once someone chooses one
of them, and another one every hour, day or week. They are `wallpaper` objects, with who made them, which has to be shown. See
[`services/wallpapers/WALLPAPERS.md`](services/wallpapers/WALLPAPERS.md).

They can also be looked at and chosen one by one (`?browse`, `?choose`). `collection` is our own selection of photos.

### Wallpapers and screen savers that are drawn

`libs/scenes` (`byo-scenes`) draws them in software, for any size. A wallpaper is `drawn:<id>` in the setting, which `byo_kit::wallpaper::of` (feature `scenes`)
takes like a path. Never add pictures to the repository for that. Scenes for Blender are in `assets/wallpapers`. See [`SCENES.md`](libs/scenes/SCENES.md) and
[`assets/wallpapers/WALLPAPERS.md`](assets/wallpapers/WALLPAPERS.md).

`byo-screensaver` shows a saver, turns displays off and lets the computer sleep while nobody uses it. `byo-lock` shows the same picture while the screen is
locked. `.start screensaver:all` starts it, and a `screensaver-view` is a small one. See [`SCREENSAVER.md`](services/screensaver/SCREENSAVER.md).

### Stocks

`byo-stocks` shows prices of shares, funds, currencies and crypto. Each kind has a source in `sources/`, which is one file and can be
exchanged. Nothing is asked before someone has allowed it for that source, and shares need a key that people get themselves. See
[`apps/stocks/STOCKS.md`](apps/stocks/STOCKS.md).

### Podcasts and audiobooks

`byo-podcasts` follows podcasts, plays and downloads their episodes, and plays audiobooks from a folder, also without a window. Searching in Podcast
Index and LibriVox is only possible after someone has allowed it. See [`apps/podcasts/PODCASTS.md`](apps/podcasts/PODCASTS.md).

### Feeds and books

`byo-reader` shows articles from feeds, and EPUB books, with our own `text` objects instead of a `web-view`. Everything about feeds (RSS, Atom, JSON Feed,
OPML, the tags of podcasts, and a tolerant parser for HTML and XML) is in `libs/feeds`, which `byo-podcasts` uses, too. See
[`apps/reader/READER.md`](apps/reader/READER.md) and [`libs/feeds/FEEDS.md`](libs/feeds/FEEDS.md).

### Contacts

`byo-contacts` reads and writes folders of vCard files, and answers `?contacts`, `?complete` and `?birthdays`. Only programs with
the profile `contacts` or `people` may ask. The app is `byo-address-book`. See
[`services/contacts/CONTACTS.md`](services/contacts/CONTACTS.md).

### Mail

`byo-mail` gets, keeps and sends mail with IMAP and SMTP, also offline, and answers only programs with the profile `mail`. The
app is `byo-mailbox`, which shows HTML in an `untrusted` `web-view`. See [`services/mail/MAIL.md`](services/mail/MAIL.md).

### Messages

`byo-messages` keeps messages between people and in groups, and brings them to the devices of everyone through `byo-devices`, also to those that are off.
It answers only programs with the profile `chat`. The app is `byo-chat`, which has no messages itself. What others write is only data. See
[`services/messages/MESSAGES.md`](services/messages/MESSAGES.md).

### Help

`byo-help` shows our pages of help, which are Markdown files (`apps/<app>/HELP.md`, and `apps/help/pages` for everything else), and the manual
pages of the system, in the same way, in a `web-view` if there is an engine. Addresses are `help:notes#write-a-note` and `man:ls(1)`. The Help menu of our apps opens their page by
itself. If you change what an app can do, change its page, too. See [`apps/help/HELP-APP.md`](apps/help/HELP-APP.md).

### Shared code

Don't write these again in Rust, but use what `libs/kit` has: `byo_kit::web` gets things over HTTPS (with `curl`, or by itself on phones, which have none, limits, and only from hosts
that may be asked; `Fetch` is for tests), `files::store` and `files::write` replace a file as a whole (the first is for files of our own, the
second for those of people), `files::free` and `names` find a name that nothing has yet, `folders::config`, `data`, `state` and `cache` say where files of
programs are, `component::program` finds a program, `programs::run` runs one with a limit to how long it may take, `watch` (a feature of the crate)
tells when a folder changes, `uri::encode_part` is for parts of addresses, `trash` moves files to the trash and back, `undo` takes back what was done to files, and
`formats::count`, `clock`, `bytes` and `left` write “3 items”, “1:02:03”, “1.5 MB” and “7 minutes remaining”. `ranges` reads and writes what is
selected in a list, `lists::label` and `detail` are the colors of text in lists, also if it is selected, `empty::Empty` is a page with nothing in it (`busy` while something loads, and `Page::busy` or `Part::note` for a line with a spinner), `tokens::Tokens` is what is in a `token-field`, and `find::simplify` is for searching, so that accents don't matter. Sort names with `find::compare_names`, which has
the letters where the language has them, never with `to_lowercase`.
`menus::draw` makes the menus of an app from a table, and `menus::pressed` says
which item a shortcut belongs to. `copied` has text that was copied, `consent` asks before something is sent to a server for the first time, and
`Page::resize` answers `!configure`. A sheet is a `page::Sheet`: a title, what scrolls and buttons, as high as what is in it, so never guess heights. `text_tools` has the menu items for Look Up, Writing Tools and speech, `spelling`
checks words, `linked` reads `linked-device` and `remote-computer` (their order, symbols, why one is away and what it offers), `titles::item` is the title of a toolbar with the icon of its file, `floating` is for small panels next to something, and `grips` has the grips, bar and magnifying glass for selecting text with fingers. `help` has the button that opens a page of help, at the end of a page or in a sheet (`Actions::help`). `turning` turns pages like those of a book, and `desk` zooms and moves them. `motion` and `slide` have the springs and distances for whatever fingers swipe.

Text from other programs, files and devices goes through `plain::line` (names and so on), `plain::lines` or `plain::marked` before people see it. `task::Task` is a
`task` object, which comes once something has taken a while, and only sends what has changed. `pace::Pace` says how fast one of others is, and how long it still takes. `folders::runtime` is a private folder for sockets, and
`folders::temporary` one that goes away by itself. `random::id`, `bytes` and `hex` are for what nobody should guess. `objects::local` and `owner` are the two parts of an
ID, and `objects::is_metered` says whether the network costs something. `out::lines` is a prop with a line for each thing in a list. `formats::ago`, `names` and `initials`, and
`dates::day` write “5 minutes ago”, “Ana, Ben and 3 more”, “AL” and “Yesterday”. `libs/cameras` (`byo-cameras`) has pictures of cameras, and `libs/codes` (`byo-codes`) finds QR codes in pictures. With the feature `paper`, `qr` makes QR codes, and `paper` pages to print, such as recovery kits.

A program can be a thread of another one, so `main` only calls `byo::pipes::main("notes", byo_notes::run)`, and `run(io, args)` in `lib.rs` uses `io` instead of stdin and stdout,
`byo::pipes::exit` instead of `std::process::exit`, and no `static` that changes. `byo_kit::routes` makes the addresses of places in an app, such as `/notes/Work`, and takes them apart. Give them to
`split::split_at`, or `Route::Private`, and answer `!navigate`, see [`ROUTES.md`](platforms/ROUTES.md).

`libs/link` (`byo-link`) has the accounts, pairing, grants and groups of connected devices, without a network, a clock or files, see
[`LINK.md`](libs/link/LINK.md). Nothing else should decide who may do what. `libs/peers` (`byo-peers`, see [`API.md`](libs/peers/API.md)) is for services that talk to other devices.

### Small apps

`byo-notes` keeps Markdown files in folders. `byo-editor` changes text files, plain or `.rtf`. Both use the `text-field` of the
text daemon. `byo-calculator` has a decimal type of its own, so 0.1 + 0.2 is 0.3. `byo-task-manager` shows processes, how busy the
computer is, and all `task` objects, and ends programs. `byo-device-info` shows what is in the computer.
`byo-disk-usage` shows what takes space on a disk, as a list and as a map in a `buffer`, see [`apps/disk-usage/DISK-USAGE.md`](apps/disk-usage/DISK-USAGE.md).
`byo-video-editor` cuts, crops, combines and converts videos with the program `ffmpeg`, and plays them with `media-view`.
`byo-paint` draws and changes images, in a `buffer` of its own with all pixels that one sees, see [`apps/paint/PAINT.md`](apps/paint/PAINT.md).
`byo-solitaire` and `byo-minefield` are games, with pieces from `byo-os/games` or their own drawings.

### The gallery of controls

`byo-control-gallery` has all controls, fields, lists and alerts on a few pages. Look at it in a theme or on a platform after changing what controls look like, and
add what is new there. See [`apps/gallery/GALLERY.md`](apps/gallery/GALLERY.md).

### Feedback and crashes

`byo-feedback` (Feedback Assistant) makes reports about problems and crashes, which people see and can change. It sends nothing itself: it opens a
new issue on GitHub with the text, or saves a file. `byo-feedback:new?app=byo-notes` opens it for an app. The orchestrator has `crash`
objects, also for services, and `byo-apps` shows the notifications. See [`apps/feedback/FEEDBACK.md`](apps/feedback/FEEDBACK.md).

### Licenses

`byo-licenses` shows who made what is in BYO/OS and on the computer, and under which licenses. It also has the windows
about our apps (`about:<app-id>`). `byo-licenses-collect` writes the list of what we ship. What cargo doesn't know belongs
into `apps/licenses/also.toml`. See [`apps/licenses/LICENSES.md`](apps/licenses/LICENSES.md).

### Maps

`byo-maps` draws a map of its own from the vector tiles of OpenFreeMap (OpenStreetMap data), in a calm style, with labels as `text`. What it sends to whom is in [`apps/maps/MAPS.md`](apps/maps/MAPS.md).

Any app can have such a map: a `map-view` of `byo-places`, with `map-pin`, `map-line`, `map-area` and `map-item` in it. People choose a place with a `location-well`, which
opens the `location-dialog`: one panel for each app, or a sheet with `modal`. The app only gets what they have chosen, and never where the computer is otherwise. See
[`services/places/PLACES.md`](services/places/PLACES.md). What draws and loads maps is in `libs/map` (`byo-map`). Showing a map loads tiles from a server, so never
put one where people don't expect that.

### Photos

`byo-photos` shows the pictures and videos in folders by time, by place and in albums, and changes them without touching the files: what
was changed is a recipe, and the result a copy in its own folder. `byo-preview` makes all small pictures, with `fill` for squares. See
[`apps/photos/PHOTOS.md`](apps/photos/PHOTOS.md).

### Torrents

`byo-torrents` is a window for a private Transmission, which is a separate program. See
[`apps/torrents/TORRENTS.md`](apps/torrents/TORRENTS.md).

### Virtual machines

`byo-machines` runs other systems in QEMU, a separate program. Each is a folder with a `machine.toml` and a disk. `libs/rfb` is a
client for VNC over anything that can be read and written, which shows its picture in a `buffer`. See
[`apps/machines/MACHINES.md`](apps/machines/MACHINES.md) and [`libs/rfb/RFB.md`](libs/rfb/RFB.md).

### Containers

`byo-containers` is a window for Docker, Podman and others with the same API, over their Unix sockets, and for Apple’s `container`
program. What containers write, and what their labels say, is only data. See
[`apps/containers/CONTAINERS.md`](apps/containers/CONTAINERS.md).

### Disks

`byo-disk-utility` mounts, checks, erases, partitions and copies disks, with UDisks or `diskutil`. Whatever changes a disk goes
through `guard.rs`, which says what may be done, and finds the disk again right before. See
[`apps/disk-utility/DISK-UTILITY.md`](apps/disk-utility/DISK-UTILITY.md).

### Backups

`byo-backup` backs up files with the program restic to disks, folders and other devices, and stores backups of others with `byo-store`, which has a process for
each offer. Files as they were are places such as `backup:/disk/…`. The app is `byo-backup-browser` (Backups). Passwords never go into arguments, the environment
or logs. See [`services/backup/BACKUP.md`](services/backup/BACKUP.md).

### Agents

`byo-agents` shows sessions with coding agents, which `byo-assistant` starts as programs and talks to over the Agent Client Protocol (`libs/acp`), also without
the window. What they write is only data, and what they ask for is only done if someone allows it. See
[`apps/agents/AGENTS-APP.md`](apps/agents/AGENTS-APP.md). They get MCP servers of ours to see and use apps, draw on the screen, arrange windows, change settings and show windows. An app
that shows secrets or decides who may do what must be denied in the profile `computer-use` of `firewall.toml`, see [`ASSISTANT.md`](services/assistant/ASSISTANT.md#tools-for-agents).

### Writing tools

`byo-assistant` also has text proofread, rewritten, summarized or translated: `?write 0 assistant:writing action=proofread text=…`. The text daemon has them in the menu of each field.
They are off until someone chooses a provider, and nothing is sent to others before someone has agreed to who gets it.
`byo-translate` (Translate) is the app for translating, which uses the same provider with `?translate`. See
[`services/assistant/ASSISTANT.md`](services/assistant/ASSISTANT.md).

### Accessibility

`byo-accessibility` has the screen reader, zoom, color filters, Sticky Keys, Voice Control, Switch Control, Dwell Control, a pointer that follows the head, Live Captions, focus mode and so on. What only
the compositor can do are objects such as `zoom`, `color-filter`, `key-filter`, `key-grab` and `touch-grab`. What can be computed without devices is in `libs/access` (`byo-access`).
Whatever can be pressed and isn't a control needs a `role`, and an `aria-label` if it has no text. What is chosen in a list that has the focus as a whole says `aria-selected` or `aria-current`, and
news say `role=alert`. `byo-accessibility-inspector` shows what is missing in a window. What shows pictures of its own leaves out those of `byo_kit::phobias`. See [`services/accessibility/ACCESSIBILITY.md`](services/accessibility/ACCESSIBILITY.md) and
[`system/compositor/ACCESSIBILITY.md`](system/compositor/ACCESSIBILITY.md).

### Small language models

`byo-inference` runs them in its own process, in Rust with candle, without a server or a network. A `language-model` object says which there is and what
it is for, and the keyboard on the screen asks the one for typing what fits a sentence: `?predict 0 inference:typing before="Thank you very " typed=m words="much\nmany"`.
Without the download, there is no such object, and all has to work without it. See [`services/inference/INFERENCE.md`](services/inference/INFERENCE.md).

### Reading aloud, and dictation

`byo-speech` reads text with voices that work offline: `.speak speech:main text=…`, with `for=<object>` to hear which word it is at. `byo-dictation` writes what
someone says into the field that has the focus while they speak, as an input method, with whisper.cpp or sherpa-onnx, or an online service once
someone has agreed to that. Otherwise, both need nobody else's server. See
[`services/speech/SPEECH.md`](services/speech/SPEECH.md) and [`services/dictation/DICTATION.md`](services/dictation/DICTATION.md).

### Pictures and sound that are recorded

`byo-capture` takes pictures and videos of the screen (⇧⌘3 to ⇧⌘5), with `?screenshot` of the compositor and the program `ffmpeg`. Apps
can only ask for its bar, with `.show capture:capture mode=area`. `byo_capture::sound` records from microphones, also for
`byo-audio-recorder`. See [`services/capture/CAPTURE.md`](services/capture/CAPTURE.md).

`byo-camera` takes photos and videos with a camera. Whatever turns a camera on has a `camera-use` object for as long as it is on. See
[`apps/camera/CAMERA.md`](apps/camera/CAMERA.md).

### Components

Programs and data of others that something here needs, such as ffmpeg, are described in `services/components/list`, with one file for each. Apps
offer them with `byo_kit::component`. `byo-components` lists, installs and removes them for Settings > Components, together with what others say in
`installed-items` that they have. See
[`services/COMPONENTS.md`](services/COMPONENTS.md).

A distribution can come with them: `byo-components --packages apt` and `--download` say and get what there is, and our programs also look in `/usr/lib/byo`, with
`list::all_folders()`. So never only look in the folder of the user.

### The distribution, and its installer

`distro/build.sh` makes packages and a disc for Ubuntu, and others, in a container, so it also works on a Mac. All names and logos are in `distro/brand.conf`. See
[`distro/README.md`](distro/README.md). The disc starts a live system, where `byo_kit::live::is_live()` is true, see [`distro/LIVE.md`](distro/LIVE.md).
`byo-installer` puts it on a disk, with `byo-install-system` as root, see [`apps/installer/INSTALLER.md`](apps/installer/INSTALLER.md). If a program needs
another package of the system, add it to `services/components/list` if the program works without it, or else to `distro/ubuntu/desktop.list`. New programs also
have to be in `system/boot/install.sh`.

### Passwords

`byo-passwords` keeps them in encrypted files, which KeePass and its relatives can open, too, and asks for the password of
those itself. Only programs with the profile `passwords` get what is in them, with `?entries` and `?secret`. The app is
`byo-keyring`. See [`services/passwords/PASSWORDS.md`](services/passwords/PASSWORDS.md).

### Locking the screen, and logging in

`byo-lock` makes a `lock`, which hides everything else and gets all input, and asks PAM. With `--greeter`, it is the login screen
for greetd. A screen that is locked also opens with a PIN, a pattern, a fingerprint (fprintd), a security key (libfido2) or a face (`libs/faces`, which runs
models with `rten`), if someone has set that up. Signals from the system bus have to be checked with `bus::is_from`, as anyone can forge them. See [`services/lock/LOCK.md`](services/lock/LOCK.md).

### The browser

`byo-browser` shows websites with the engine of Ladybird, a separate download, which it talks to over a socket. All that is
around the pages is ours. See [`apps/browser/BROWSER.md`](apps/browser/BROWSER.md). `byo-webview` shows websites in other apps, as
`web-view`, also untrusted documents such as mail (`untrusted`) and pages that an app writes itself (`html`), and `byo-web-app` runs those that were installed as apps, with an `app-scope` that says
which pages belong to them. See
[`services/webview/WEBVIEW.md`](services/webview/WEBVIEW.md).

### Search

`byo-search` has an index of the names and contents of files, and finds them with `?search 0 search:files text=…`. `?search 0 search:everything` also finds
what apps have. Those say so with a `search-source` (`byo_kit::findable`), and are asked for `?changes`. Never have one for passwords, what was copied, or private
windows. Files are read in a process that can't do anything else. See [`services/search/SEARCH.md`](services/search/SEARCH.md).

### Who may do what

The orchestrator has rules for what each program may do to others, such as `deny event
*!keydown` or `allow claim button`, in profiles that `system.toml` gives to them. The last one that fits counts. Apps can't type
for others, see what they show, or claim types without a dot. A new daemon needs a rule for what
it claims there. See [`system/orchestrator/FIREWALL.md`](system/orchestrator/FIREWALL.md).

`byo-rules` (Firewall) shows these rules, tries them out, and shows what was blocked. People can add their own, in
`~/.config/byo-os/rules.toml`. Programs can only ask for that, and `byo-permissions` has someone agree. See
[`apps/rules/RULES.md`](apps/rules/RULES.md).

### The firewall for the network

`byo-rules` also shows what others can connect to, and what programs connect to. `byo-network-firewall` knows and changes that: with
firewalld, ufw, or as the window of OpenSnitch, whose questions it asks. On a Mac, it only shows the state of the firewall. See
[`services/network-firewall/NETWORK-FIREWALL.md`](services/network-firewall/NETWORK-FIREWALL.md).

### Permissions and sandboxes

Apps that aren't ours have to ask people for calendars, the screen and so on. The orchestrator holds back what they want, and
`byo-permissions` asks. Something that only people may press has the flag `only-people`. Apps that open no files can have a
sandbox (`X-BYO-Sandbox`). See [`PERMISSIONS.md`](system/orchestrator/PERMISSIONS.md) and
[`SANDBOX.md`](system/orchestrator/SANDBOX.md).

### Starting programs, and which apps there are

Programs with `profile = "launcher"` in `system.toml` can have the orchestrator start and end others,
with `?start` and `?end`, and give variables to them in `environment` objects. Others can attach themselves over a
socket with `byo-attach`. See
[`system/orchestrator/SESSION.md`](system/orchestrator/SESSION.md). `byo-apps` does that for
installed apps: each is an `application` object that takes `?launch`, and `?open` opens files and
URLs. An app is one thing, however many processes it has. Ours only have one: they make an `app`
object, and get `!activate`, `!open`, `!action` and `!quit` for it instead of being started again. See
[`services/apps/APPS.md`](services/apps/APPS.md). The number at its icon is its `badge`. Services that know it while the app is closed say it with
`byo_kit::apps::Badge`, and apps whose number stays add `badge-stays`.

### Terminals

What programs in a terminal write is data, never commands: it goes to an `interactive` `tty` with
`?write`, in base64. Never pass output of others on as it is. `byo-terminal` does this. See
[`system/compositor/TERMINAL.md`](system/compositor/TERMINAL.md).

Every app that was started from the desktop has a console, which its menu can show or hide: a
terminal for what it writes to stderr, or all of stdin and stdout, if it doesn't use the protocol.
See [`SESSION.md`](system/orchestrator/SESSION.md#consoles).

### Icons

Say what you mean with `+icon i name="sf:arrow.left fd:go-previous" size=22`, instead of reading files of themes. Names can also be those of Android (`md:arrow_back`) and
Windows (`fluent:Back`), which work everywhere, too.
`byo-icons` draws them, and says which there are with `?icons`, which `byo-icon-browser` shows. People choose those of apps and files
(`mime:`, `app:`) and symbols (`sf:`) separately. The `icon` of an `application` is such a name (`app:…`), never a picture, as
people can have all apps on tiles of one shape: draw it with `Page::any_icon`. Symbols can have the color of the text around them, so on a dark color of your own they need `class="text-white"`. See
[`services/icons/ICONS.md`](services/icons/ICONS.md).

### Fonts

`byo-fonts` knows which fonts there are, and installs those of the user: `?fonts 0 fonts:all category=serif`. A `font` object
shows a file that isn't installed, with `font-family="$font(id)"`. The app is `byo-font-book`. People choose fonts
with a `font-well`, which opens the `font-dialog`: one panel for each app, or a sheet with `modal`. See
[`services/fonts/FONTS.md`](services/fonts/FONTS.md).

### Input methods

`byo-input` has input methods for Korean, Japanese and Chinese, and U.S. International with accents, which people choose in the settings. `libs/conversion` finds
words for what was typed. Its dictionaries are a download of their own. See
[`services/input/INPUT_METHODS.md`](services/input/INPUT_METHODS.md).

### The keyboard on the screen

`byo-keyboard` is for phones and touchscreens. It is an ordinary client with a `keyboard` and an `ime`, comes when something that takes text has the
focus, and is a safe area, so what someone types into moves out of its way. On a desktop, it can be a panel with all keys of a computer keyboard.
It suggests and corrects words with `libs/words`. An app that knows what someone may write, such as answers or names, says so with `+typing-hints h for=<field> words=… phrases=…`. See [`services/keyboard/KEYBOARD.md`](services/keyboard/KEYBOARD.md).

### Controllers of games

`byo-controllers` is for gamepads and joysticks: real ones, one on the screen (docked, split or on top of the game), and phones with the app Trackpad. A game says what suits it
with `+game-controls pad for=<view> window=w kind=six-buttons { +game-control jump on=south label=Jump }`, can change labels and icons at any time, and gets `!game-input` with its own names, and
`!game-layout` with what is written on the buttons, the safe area and shapes. Buttons are called `south`, `east` and so on, as in Bevy, whatever is written on them. In Rust, use `byo_kit::controllers`. What can also be played with
fingers says `optional`. Without a game, a controller goes through everything like a console does, with a `keyboard` that is `directional`, so whatever can be clicked should be a
button or have `events=click`. Wayland and X11 apps see an ordinary controller. How it is laid out and drawn is in `libs/pads`. See [`services/controllers/CONTROLLERS.md`](services/controllers/CONTROLLERS.md).

### Dictionaries

`byo-dictionary` looks words up in dictionaries on this computer (WordNet, thesauri, FreeDict): `?define 0 dictionary:all text=dog`. “Look Up” in the
menu of text fields and ⌃⌘D show a small panel next to the word. The app is `byo-lexicon`, which also gets dictionaries. See
[`services/dictionary/DICTIONARY.md`](services/dictionary/DICTIONARY.md).

### Characters

`byo-characters` knows all characters of Unicode, and has a `character-view` of them for everyone. ⌃⌘Space opens a small one
where someone types. The app is `byo-character-map`. See [`services/characters/CHARACTERS.md`](services/characters/CHARACTERS.md).

### Files

`byo-files` has the views of folders (`file-view`, `file-browser`), file dialogs and icons of
files for everyone. `byo-preview` makes the pictures of what is in files (`thumbnail`,
`file-preview`). They only know each other by these types. A view that is `editable` can also change files, and
`byo-explorer` is a window with one. `byo-desktop` has one on the wallpaper. `byo-viewer` shows pictures and PDFs, with
`file-preview` for each page, and `byo-player` plays videos and
music. `byo-media` does the playing, as `media-view`, with libmpv, also in a `file-preview`, see
[`services/media/MEDIA.md`](services/media/MEDIA.md). See
[`services/files/FILES.md`](services/files/FILES.md).

Files can also be from a *source*: another program with a `file-source`, which `byo-files` asks for lists and copies, so
paths can be places such as `archive:/home/ana/a.zip/docs`. `byo-archives` is one, for zip, tar, 7z and rar. See “Sources” in
FILES.md and [`services/archives/ARCHIVES.md`](services/archives/ARCHIVES.md).

### Version control

`byo-versions` knows what Git, Jujutsu and Mercurial know about files: which have changed, on which branch, and what was in them before. It has the
window for that, too, and Files shows the rest. It runs these programs with everything off that a repository could start by its own config, so
nobody else should run them on folders of people. See [`services/versions/VERSIONS.md`](services/versions/VERSIONS.md).

### Connected devices

`byo-devices` connects own devices and those of friends, with keys instead of passwords. Others open streams with `byo_peers` (`?pass`, `?serve` to
`devices:link`), and never talk to the network themselves. What a device may do is decided by the one that gives it. See
[`services/devices/CONNECTED.md`](services/devices/CONNECTED.md) and [`DAEMON.md`](services/devices/DAEMON.md). The app Devices has the devices, and Settings the
account, family and people: `byo-devices-pages` draws all pages and sheets about them for both, see [`PAGES.md`](services/devices/pages/PAGES.md).

### Other computers

`byo-remote` connects to them over SSH. Their apps are ordinary `application` objects that `byo-remote-run` stands for, and their files are places such as
`remote://office/home/ana`. Whatever has a path or shared memory in it is translated or left out there, so new types with paths need to be looked at in
`translate.rs` and in the profile `remote`. The app is `byo-remote-apps`. `services/remote/helper` runs on other systems, and is built for them when
someone needs it, so it can't have any dependencies. See [`services/remote/REMOTE.md`](services/remote/REMOTE.md).

Linked devices are there by themselves, without addresses or passwords: `byo-remote-shell` starts an `sshd` for each stream of `byo-devices`. `byo-remote-host` also shows screens of this
computer on them, with `?show` to its `screen-host`.

What apps there draw into a `buffer` comes through `byo-buffer-feeds`, which runs around them, also for Wayland and X11 apps. Both sides have their own shared memory,
and `libs/remote-frames` sends what has changed as tiles, or as a video. See [`services/feeds/FEEDS.md`](services/feeds/FEEDS.md) and
[`REMOTE-FRAMES.md`](libs/remote-frames/REMOTE-FRAMES.md).

`byo-remote-desktop` shows whole screens of them, over SSH from `byo-remote-host`, which runs there: the one that people see (they are asked first), or a
session of its own with `byo-compositor --headless`. What both say to each other, with pictures in tiles, is in `libs/remote-frames`. It also shows VNC
servers, with `libs/rfb`. See [`apps/remote-desktop/REMOTE-DESKTOP.md`](apps/remote-desktop/REMOTE-DESKTOP.md).

A session of its own isn't sent as pictures: a second `byo-compositor --headless` on the computer of the viewer draws its objects, with `libs/remote-objects`. Increase
`VERSION` there whenever the compositor learns something that others count on, so that older viewers get pictures instead. The messages for those must stay as they are. See
[`REMOTE-OBJECTS.md`](libs/remote-objects/REMOTE-OBJECTS.md).

### Sending files, and shared folders

`byo-transfer` sends files, texts and links to connected devices: `?send transfer:files to=person:<id> paths=…`. Each transfer has a folder of its own until it is
complete, and goes on after a restart of either side. `?web-link` makes a link for any browser instead, or one for sending files here with `ask`. Devices with
LocalSend are there, too, as `localsend-device`. See [`services/transfer/TRANSFER.md`](services/transfer/TRANSFER.md).

`byo-folders` shares folders with devices, people and groups, as `shared-folder` objects. Each device opens them from afar (places such as `shared://…`), or
keeps a copy, which Syncthing synchronizes, a separate program that only talks through `byo-devices`. See
[`services/folders/FOLDERS.md`](services/folders/FOLDERS.md).

Whatever comes from another device gets its name from `byo_transfer::names`.

### Several devices as one

`byo-together` makes the clipboard, notifications, players, settings and printers of own devices appear on this one, as ordinary objects with
`from-device` or `remote`. What someone does in a window is an `activity` (`byo_kit::activity`): a `url`, a `document`, or a `type` and `state`. It is offered on
their other devices, and an app that goes on with it has the type in `X-BYO-Continue` and gets `!continue`. A `clipboard` with `remote` must only be asked for its data if
someone pastes. New settings need a class in `classes.rs`. See [`services/together/TOGETHER.md`](services/together/TOGETHER.md).

### Other devices as a keyboard, a trackpad and loudspeakers

`byo-reach` is about devices that are used together: a `remote-control` object is the pointer and keyboard of another one, or the controller of a game there (the app is `byo-trackpad`), a
`screen-neighbor` is a device next to a screen, which the pointer gets to over the edge, and a `sound-link` is sound that plays there. Input goes as
datagrams that say how things are, not what has happened, so nothing stays pressed if some are lost. See [`services/reach/REACH.md`](services/reach/REACH.md).

### Wayland and X11 apps

`byo-wayland` is a Wayland compositor to its clients, and an ordinary client of the
orchestrator otherwise: windows are `app-window`, what is in them is in `buffer` objects, and
input comes as events. X11 apps run in Xwayland, which it is the window manager of. See
[`services/wayland/WAYLAND.md`](services/wayland/WAYLAND.md).

### Phones

The same desktop and apps work on a phone: `appearance` says `device=phone`, and `./run.sh --phone` opens a window with the size of one. Most
things follow by themselves, such as windows that fill the screen, sizes for fingers, dialogs from below and going back from the left
edge. How much space there is decides about the layout, not the device, so begin with `navigation-view` and classes such as `@md:flex-row`. Only for
what is about fingers or a phone itself, there are classes such as `phone:hidden` and `desktop:flex`, and `byo_kit::device` in Rust. An app whose first page is a
sidebar needs `byo_kit::split::phone_bar` above it, as its title is nowhere else there. A sidebar with few entries can be tabs at the bottom, with `compact=tabs`. Look at
an app in both when you change it. The screen can also be on its side, which is only another size (`screens/turn.rs` of the compositor does the rest). See [`services/PHONES.md`](services/PHONES.md).

### Focus and keyboards

The focus belongs to a `seat`: a person with their keyboards and pointers. There can be
several, each with its own focus, which doesn't depend on what is on top. Other people can have a `pointer` with a seat of their own, and `screen-edge` says when
someone pushes against the edge of a screen. Input
methods are ordinary clients that make an `ime` object, and get keys before the app
does. Apps get text as `textinput`, wherever it comes from. The text daemon owns
`text-field` (with `multiline` and `rich`, too), with a caret, selection and undo history per seat, and edits it with verbs
like `.move` and `.delete`, which keys are only bound to. A `shortcut` object is a key that works
wherever the focus is. See
[`system/compositor/INPUT.md`](system/compositor/INPUT.md).

### Apps on other platforms

Our apps also run on their own on Linux, macOS, Windows, iOS, Android and the web, with the look of the platform or ours, see [`platforms/PLATFORMS.md`](platforms/PLATFORMS.md). There is
one version of each. `byo-native run gtk notes` builds and starts one, see [`TOOL.md`](platforms/tool/TOOL.md). All that there is to say about an app is in its `app.toml`, also which services it needs and
what a platform has to allow. The `.desktop` files are made from that with `byo-native entries`, so never change them by hand. See [`APPS.md`](platforms/tool/APPS.md).

### Parsing layering

- `byo` library: intercepts APC sequences, routes BYO/OS protocol messages
- `vte` crate: handles VT100 content within surfaces (text, colors, cursor)

## Directory Structure

```
libs/       — Shared libraries (byo escape code lib, `kit` for daemons and apps in Rust, `pointers` with the shapes of mouse pointers)
system/     — Core infrastructure (compositor, orchestrator)
services/   — System daemons (controls, text, windows, clipboard, files, icons, apps, Wayland, D-Bus)
apps/       — Userland applications (any language)
platforms/  — Our apps on their own on other platforms: hosts, and the tool that builds them
```

### Tier definitions

- **system/**: Core infrastructure the DE cannot function without
- **services/**: Daemons that enhance the experience; DE can boot without them
- **libs/**: Shared libraries across languages
- **apps/**: Userland applications in any language

## Package Naming

All Rust crates use the `byo-` prefix (e.g. `byo-compositor`, `byo-orchestrator`,
`byo-controls`), except the core library which is just `byo`.

## Key Design Principles

- **Language-agnostic**: Any language that can write to stdout is a first-class GUI citizen
- **Protocol-agnostic object model**: No hardcoded object types — `view`, `layer`, `window` are conventions, not protocol primitives
- **Zero-copy routing**: The orchestrator routes raw bytes without parsing content
- **Terminal-first**: The protocol IS the SDK — no separate framework needed
- **Compositor is a spoke**: Not a privileged monolith; multiple compositors can coexist
- **Daemons own rendering**: Controls daemon renders all buttons system-wide (consistency, a11y, theming)
