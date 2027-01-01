---
title: Commands
description: Every kind of command in the protocol, on one page.
---
Commands are between `ESC _ B` and `ESC \`. All in one sequence are one batch. Spaces and line breaks between them don’t matter, and `//` begins a comment. The [grammar](/developers/reference/grammar/) is the formal version of this page.

## Objects

| Command | |
|---|---|
| `+type id props` | Create an object, or replace all of its props |
| `@type id props` | Change only these props. `~name` removes one |
| `-type id` | Remove an object with everything in it |
| `{ … }` | After `+` or `@`: what is in it |
| `::name { … }` | In such a block: for a slot of a control |

```byo
+view sidebar class="w-64" order=0
@view sidebar order=1 hidden
@view sidebar ~hidden
-view sidebar
```

- `+` can be sent again at any time, with the same result.
- `_` instead of an ID is for something that is never mentioned again.
- At the top level, `+` leaves an existing object where it is. In a block, it moves it there.
- Children get the order in which a block mentions them. Those that aren’t mentioned stay.

## Names

| | Pattern | Examples |
|---|---|---|
| Type | `[a-zA-Z][a-zA-Z0-9._-]*` | `view`, `org.example.badge` |
| ID | `[a-zA-Z][a-zA-Z0-9_-]*` | `save`, `item1-label` |
| ID of another program | `client:id` | `notes:save` |
| Prop | `[a-zA-Z][a-zA-Z0-9_-]*` | `class`, `translate-x` |

Types and events without a dot are reserved for BYO/OS.

## Values

`key=value`, or only `key` for a flag. A value needs quotes if it has spaces, commas or any of `{ } = " ' ~ \ ! ?` in it. `"` and `'` are the same. In quotes, `\n`, `\t`, `\e`, `\"`, `\'` and `\\` have their usual meanings.

## Events

| Command | |
|---|---|
| `!kind number id props` | Something has happened |
| `!ack kind number handled=true` | The answer. With `false`, it goes on to what is around the object |
| `!ping number _` | From the orchestrator. Answer with `!ack ping number` |

Numbers count separately for each kind, and for each direction.

Built-in kinds include `click`, `keydown`, `keyup`, `pointer`, `scroll`, `pinch`, `focus`, `blur`, `resize`, `textinput`, `composition`, `dragover`, `dragleave`, `drop` and `dragend`. Controls add theirs, such as `press` and `change`.

## Requests, answers and messages

| Command | |
|---|---|
| `?kind number id props` | Ask an object something |
| `.kind number props` | The answer |
| `.kind id props` | Tell an object something. There is no answer |
| `?expand number id kind=type props` | To a daemon: what does this consist of? |
| `.expand number { … }` | Its answer |

If nobody can answer, `error=unhandled` comes back.

## Pragmas

They say what a program wants to hear. There is no answer.

| Command | |
|---|---|
| `#claim type,…` | Own types, and draw them for everyone |
| `#observe type,…` | Get all objects of these types, as they are in the end |
| `#handle type?request,…` | Answer these requests |
| `#tap type!event,…` | Get copies of these events |
| `#redirect id` | Send ordinary text to this `tty`. `_` throws it away |

`#unclaim`, `#unobserve`, `#unhandle`, `#untap` and `#unredirect` end them.

## Images

`ESC _ G … ESC \` is the Kitty graphics protocol. It goes to the compositor as it is. What was sent with `i=1` is `$img(1)` in props.

## Saved state

```byo
+state draft for=notes:title text="Shopping li"
```

A `state` object isn’t shown anywhere. If the program crashes, the next one of the same name gets it back.
