# Firewall

`byo-rules` has two parts, one below the other in the sidebar. **Network** is about connections: what others can connect to on this
computer, and what apps connect to. [`byo-network-firewall`](../../services/network-firewall/NETWORK-FIREWALL.md) knows and changes that,
as this app is in a sandbox without a network or other programs. The rest of this page is about **Desktop Protocol**.

This part shows what programs may do to each other, and lets people change it. What rules are, how they work and why this app can't
change any by itself is in [`FIREWALL.md`](../../system/orchestrator/FIREWALL.md#rules-of-people).

The orchestrator has the rules. The app gets them with `?rules`, and uses the same parser (`byo-orchestrator` as a library) to check
what someone writes. It works only if it is started as an app, as programs from a terminal don't have its profile.

## The window

| In the sidebar | |
|---|---|
| Activity | What was blocked, the last on top. “Include allowed actions” also shows the rest. “Allow…” makes the narrowest rule that allows the selected one, “Deny…” the opposite. The list begins with what the orchestrator still knows: the last 500 different ones |
| Test | Which rule decides about something. Changes that aren't applied yet count, too |
| Running, Not Running | Each program with all rules that it has |
| Profiles | Each profile, and who has it |

In the orchestrator, the last rule that fits counts. Here, it is the first one, as people read from the top. Rules of people have a
switch and a menu to edit, duplicate, move and delete them. They can only be moved among those for the same thing, as the others have
a fixed place. Rules from `system.toml` can't be changed here, but one of people that is above them counts more.

What is changed is only a draft, with undo and redo, until “Apply”. Then `byo-permissions` asks. The draft is kept in a
`state` object, so it is there again after a crash.

## The code

| File | |
|---|---|
| `model.rs` | Which rules a program has, in which order, and names to suggest |
| `draft.rs` | The rules as someone has changed them |
| `fields.rs` | The form, which works both ways: fields and text |
| `words.rs` | Rules, mistakes and answers in words |
| `draw.rs`, `main.rs` | The window, and what happens in it |
| `network.rs`, `network_draw.rs` | The part about the network |
