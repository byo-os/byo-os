# Agents

`byo-agents` talks to coding agents that run as programs on this computer: Claude Code, Codex, Antigravity (`agy`),
Grok Build, OpenCode, and any other that speaks the [Agent Client Protocol](https://agentclientprotocol.com) (ACP). The client is
[`byo-assistant`](../../services/assistant/ASSISTANT.md#sessions), a service, so sessions go on without this app. It starts the agent, and both send
JSON-RPC over stdin and stdout, one message per line. The app shows what there is, and says what someone wants.

(This file isn't called `AGENTS.md`, as tools would read that as instructions.)

## How agents are started

The first command whose program is installed counts. `npx` gets the package from npm if it isn't here yet, and the
sheet for a new session says so and shows the command before anything starts.

| Agent | Commands | From |
|---|---|---|
| Claude Code | `claude-agent-acp`, or `npx -y @agentclientprotocol/claude-agent-acp` | [README of the adapter](https://github.com/agentclientprotocol/claude-agent-acp) |
| Codex | `codex-acp`, or `npx -y @agentclientprotocol/codex-acp` | [README of the adapter](https://github.com/agentclientprotocol/codex-acp) |
| Antigravity | `agy acp` | [its documentation](https://antigravity.google/docs/cli/acp) |
| Grok Build | `grok agent stdio`, or `npx -y @xai-official/grok agent stdio` | [its documentation](https://docs.x.ai/build/cli/headless-scripting), and the registry for `npx` |
| OpenCode | `opencode acp` | [its documentation](https://opencode.ai/docs/acp/) |

These are from their documentation in December 2026. None of them was started with this app yet.

Programs are looked for in `PATH`, and then where installers put them, such as `~/.local/bin` and
`/opt/homebrew/bin`, as an app that was started from the desktop often doesn't have those.

*Agent › Add Agent…* takes a name, a command and variables. *Add from Registry…* loads
[the list of the protocol](https://agentclientprotocol.com/get-started/registry) with `curl`, when someone opens it, and
shows those that `npx` or `uvx` can start. Others are archives with programs, which this app doesn't install.

## What it has of the protocol

Version 1, from [the specification](https://agentclientprotocol.com/protocol/v1/overview) and
[its schema](https://raw.githubusercontent.com/agentclientprotocol/agent-client-protocol/main/schema/v1/schema.json).

- `initialize`, `authenticate`, `logout`, and signing in within a terminal
- `session/new`, `load`, `resume`, `list`, `close`, `prompt`, `cancel`, `set_mode` and `set_config_option`
- all of `session/update`: messages, thoughts, tools, plans, commands, modes, options, titles and usage
- `session/request_permission`, `fs/*`, `terminal/*`, and `elicitation/create` with forms and addresses

There is one process for each agent, for all of its sessions. It ends when no session needs it, or the app is closed and none is working.

Below the text field are the options that the agent has, such as the model and how much effort it takes. What was chosen last for each agent is used for new sessions, too, except for
the mode, as that can say that an agent may do everything.

Agents also get MCP servers of ours, with which they can see and use apps, draw on the screen, arrange windows, change settings and show windows of their own, once someone has
allowed it. See [Tools for agents](../../services/assistant/ASSISTANT.md#tools-for-agents).

Not there: deleting sessions at the agent, sound, and version 2, which is a draft.

## Without the window

Closing the window or quitting doesn't stop agents. While one works, there is a task for its session in the panel, where it can be stopped, and once it is done, has failed or waits for an
answer, there is a notification. Both open the session when clicked. If the service ends, such as when someone logs out, agents end, too. Their
sessions are still in the list, and say so.

## From other apps

What is shared with Agents (`?share` to its `application`) goes into the message of the session that is open. With a folder in `paths` and a `text`, the sheet for a
new session in that folder opens instead, and the text is its first message once someone has started it. They see it and send it, nothing else does. Translations
hands over a file this way.

## What is allowed

These checks are done by the service, whether the app is there or not. Without anyone to answer, a question waits.

An agent is a program with all rights of the person who starts it. We can only decide about what the agent asks it
for, and says so when a session begins.

- What it asks permission for is shown completely: the command, files, changes, and whatever else it was given. Its own
  title is marked as its own words. Characters that one can't see are shown as `⟨U+202E⟩`. Nothing is answered by itself.
  If the agent offers "always", it remembers that itself. No key allows something, and no other program can press these buttons.
- It can read and write files in the folder of the session. Everything else is asked about, and links count as what they
  point to. Files that say what programs may do, such as `.git`, `.vscode` or `.envrc`, can only be written after asking.
- Commands that it has us run are asked about, unless someone has just allowed exactly the same one, in the folder and
  without variables. "Allow Command for This Session" is for that session only, and isn't saved.
- What commands write only goes to a `tty`, with `?write`. What such a terminal answers, or wants to copy, is ignored.
- Links are shown completely before they open, and only `http` and `https` do. Pictures from the web aren't loaded.

Signing in is up to the agent. Variables that look like keys can't be saved with an agent, and neither messages nor what
agents write to stderr is logged.

## What is saved

In `$XDG_DATA_HOME/byo-os/agents`, or `~/.local/share/byo-os/agents`: `agents.json` has the agents that someone has added,
`sessions.json` which sessions there were, with their titles, and `options.json` which model and effort were chosen for each agent. What was said is only with the agent, which tells it
again if it can. Text that wasn't sent is in `state` objects, so it survives a crash, and the service keeps it while the app is closed.

## Settings

*Settings…* (Ctrl+,), in the [domain](../../services/settings/SETTINGS.md) `agents`:

| Key | Without it | |
|---|---|---|
| `agent` | | the ID of the agent for new sessions. If it is empty, it is the one of the last session |
| `folder` | | the folder for them, in the same way |
| `thoughts` | `false` | whether what agents think is shown at once |
| `notify` | `true` | whether there is a notification if an agent is done or waits for an answer, and its session can't be seen |
| `computer-use`, `drawing`, `desktop-control`, `custom-ui` | `true` | which [tools](../../services/assistant/ASSISTANT.md#tools-for-agents) new sessions get |
| `blocked-apps` | | IDs of apps that agents never see, separated by spaces |

Nothing here can allow an agent something. With tools, it can only ask.

## The code

The parts without a window are in `libs/acp`, which `byo-assistant` uses, too:

| File | |
|---|---|
| `engine.rs`, `news.rs` | All sessions, tasks and notifications, and what the app is told |
| `rpc.rs` | JSON-RPC with a process |
| `link.rs` | What agents want, and what we want from them |
| `session.rs` | A conversation, from its updates |
| `asks.rs` | Permissions and forms |
| `mcp.rs`, `tools.rs` | MCP servers, and what someone has allowed our tools |
| `paths.rs`, `words.rs`, `compose.rs` | Files and text |
| `pty.rs` | Commands in terminals |
| `agents.rs`, `store.rs` | Which agents there are, and what is saved |

Here:

| File | |
|---|---|
| `main.rs` | What someone does, and asking the service |
| `stage.rs`, `draw.rs`, `markdown.rs` | What it looks like. `byo_kit::diff` finds the changes |
| `tests.rs` | The whole app with a small agent, which is the test program itself |
