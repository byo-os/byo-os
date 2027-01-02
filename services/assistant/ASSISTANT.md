# What works with language models

`byo-assistant` does two things that have the same parts: it has the sessions of agents that
[`byo-agents`](../../apps/agents/AGENTS-APP.md) shows, and the writing tools in the menus of text fields. `libs/acp` talks to agents for both.

Writing tools are off until someone chooses a provider in Settings.

## Sessions

Agents go on when the window of their app is closed, or the app has crashed. The app only shows what there is, and says what someone wants.
Only programs with the profile `agent-sessions` may do either, which is `byo-agents`.

```
+agent-sessions sessions
?news 4 assistant:sessions known=1782640000123
.news 4 data="{…}"
?act 5 assistant:sessions data="{\"Send\":[7,{…}]}"
.act 5
```

`?news` is answered once there is something that is newer than what `known` says, or with everything if that isn't the number of the last
answer. There can be one at a time: an older one gets `error=replaced`. What is in `data` is JSON of the types `News` and `Wish` in
[`news.rs`](../../libs/acp/src/news.rs). Both sides are always from the same version, so nobody else should rely on it.

- While an agent works, there is a [`task`](../DESKTOP.md) for the session, which can be cancelled. A click opens it.
- If its window isn't the active one, there is a `notification` once it is done, has failed, or waits for an answer.
- **Nothing is allowed because nobody is there.** Questions wait. The notification only leads to the app and has no button to allow
  something, and in the app, other programs can't press these buttons (`only-people`). What is checked before an agent gets something, such as paths
  and commands, is checked here, not in the app.
- Agents with nothing to do end if the app isn't there. They start again when someone writes to them.
- If this service ends, all agents end with it, also when someone logs out. Sessions that were in the middle of something say that they were interrupted, and
  there is a notification. They aren't continued by themselves. When someone writes to them, the agent is asked to load or resume
  them, if it can.

## Tools for agents

Agents in sessions get MCP servers of ours, if they can use any. They run in this service. What an agent starts is only `byo-assistant --mcp <server>`, which
passes lines on to a socket in a private folder, with a secret that says which session it is for.

| Server | Setting | Tools |
|---|---|---|
| `byo-computer` | `computer-use` | `list_apps`, `request_access`, `screenshot`, `read_ui`, `click`, `move_pointer`, `drag`, `scroll`, `type_text`, `press_keys`, `wait` |
| `byo-overlay` | `drawing` | `draw` (arrows, lines, boxes, ellipses, text, freehand), `clear` |
| `byo-desktop` | `desktop-control` | `list_windows`, `arrange_window`, `open_app`, `read_settings`, `change_setting`, `list_changes`, `undo` |
| `byo-ui` | `custom-ui` | `show_ui`, `update_ui`, `close_ui` |

The settings are in the domain `agents`, and count for new sessions.

### Who decides

- Nothing is allowed at first. An agent asks for each app, or the whole desktop, and usually to see and use it. People allow that for the
  session in the app Agents, with one button for the app and one for the whole desktop, which also lets it arrange windows, open apps and draw. Nothing of that is saved. *Session › Computer Access…* shows it, and takes it back.
- Each change to windows or settings is asked about, unless someone has allowed those for the session. Closing a window is always asked about.
- Claude Code asks by itself before each tool, too. For ours, that is answered without asking anyone, once for each call, as they ask for everything that matters
  (`is_own_tool` in `libs/acp/src/tools.rs`). It goes by the name that the program of the agent says, never by the title, which a model could have written. Each time a session starts, the names of
  our servers get an end that nobody can guess, such as `byo-ui-3f9a…`, so that another server with the name `byo-ui`, such as one of a project, is still asked about.
- Tools only work while the agent does. What is allowed is checked again right before each step.
- While an agent uses the computer or has drawn something, a sign on the screen says so, with Stop and Clear Drawings. Only people can press them.

Agents never see or use password managers, Agents, Firewall, the editor for all settings (Config Editor), questions about permissions, the lock screen and apps in `blocked-apps`, whatever someone has
allowed. There are three layers:

- The profile `computer-use` in [`firewall.toml`](../../system/orchestrator/src/firewall.toml) denies observing what those show, so this service doesn't even have it.
- Input comes from a `seat` of its own with a [`keyboard` and `pointer`](../../system/compositor/INPUT.md) that only reach what is in `within`, and never what is in `without`.
  It is always `remote`, so it can't press what is `only-people`.
- Pictures black out `without`, and fields for passwords. If a window that is secret opens while one is taken, it is taken again. The window of Agents is one of them, so a picture of the
  whole screen is mostly black while that fills it. The agent is told why, and can take one of a window alone.

They also can't change settings that say who may do or get something: some domains and keys, and all keys that end with `allowed` (see `NEVER` and `NEVER_KEYS` in
`tools/change.rs`). An app that stores that someone has agreed to something needs such a key. Settings (the app) can be used like any other app once it is allowed, except for its pages with
`only-people`, such as the permissions of apps. `blocked-apps` isn't shown there.

Drawings are behind menus, and hidden while there is a window with `only-people`.

`read_ui` also has what is on websites: a view with the flag `page-contents` is asked for it, see [`WEBVIEW.md`](../webview/WEBVIEW.md#what-is-on-a-page). What is typed goes past input
methods (`no-ime` of the `seat`), as they would make accents and so on from it, and is waited for with `?typed`.

An agent that presses something in a window that others could cover brings that window to the front, as a person would.

This doesn't make an agent harmless: whoever allows one to use a terminal allows it everything that one can do there. What apps show could also have been written by someone who wants
to mislead the agent, so it is told that this is only data.

### Undoing

Each change remembers what was there before. People can undo it in *Computer Access*, also once the agent is done, and the agent can with `undo`. Settings only go back if nobody has
changed them since then. Apps that were opened and windows that were closed don't go back.

### Windows from an agent

`show_ui` takes objects in the syntax of the protocol, but only types and props from a list in `tools/ui.rs`: no references, no paths, and no events but those of controls. The title
says which agent it is from. What someone does there is sent to the agent as a message in the session, which one can see there.

## Writing tools

```
+writing-tools writing available provider="Claude Code" who=Anthropic languages="German\nFrench"
?write 0 assistant:writing action=translate language=German text="Good morning" seat=… at=text:notes_-f-t0 index=12 can-replace can-insert
.write 0 how=replace text="Guten Morgen"
.stop assistant:writing seat=…
```

| Prop of `?write` | |
|---|---|
| `action` | `proofread`, `rewrite`, `shorten`, `friendly`, `professional`, `summarize`, `translate` or `change` |
| `text` | what it is about, up to 20,000 characters |
| `language` | for `translate`, in English |
| `instruction` | for `change`. Without it, there is a field for it |
| `at`, `index` | the `text` and the character in it that the panel should be next to |
| `can-replace`, `can-insert` | whether there are these buttons |

The panel is a [`floating-panel`](../windows/WINDOWS.md#floating-panels). It shows the answer while it comes, and isn't modal. Enter accepts it, and Escape closes it. The response comes once someone has pressed “Replace” or
“Insert Below”. In all other cases, it has an `error`: `cancelled` (also after “Copy”), `off`, `empty`, `too-long` or `no-such-action`. Everyone has one at a
time, and the next one ends it.

Whoever asks has to look whether the original is still there before replacing it. The text daemon does that. If someone has changed the text since, it says so and
offers to copy the answer. A replacement is one step to undo. In rich text, only the words that are different are replaced, so the others keep their styles.

Fields with `purpose=password` don't have these tools. Fields that can't be changed only have “Summarize” and “Translate”. If nothing is selected, all of the
field is.

“Summarize” in the menu “Message” of `byo-mailbox` uses the same request, without buttons to replace something.

Other apps than ours need the [permission](../../system/orchestrator/PERMISSIONS.md) `writing-tools`. Someone still has to accept each answer in the panel.

### Translations in an app

`byo-translate` and `byo-translations` show them themselves, so they don't get a panel:

```
?translate 4 assistant:writing text="Guten Tag" language=English from=German for=app-byo-translate:app seat=c:s
!translating 0 app-byo-translate:app request=4 text="Good" who="gemma3 · Ollama" unfinished
.translate 4 text="Good day" who="gemma3 · Ollama"
.stop assistant:writing for=app-byo-translate:app
```

| Prop | |
|---|---|
| `text` | at most 20,000 characters |
| `language` | the one to translate into, in English |
| `from` | the language of the text, if it is known |
| `for` | an object that hears how far it is, with its whole ID. It has one translation at a time: the next one ends the last with `error=cancelled` |
| `notes` | what else is known about the text, at most 4,000 characters: terms of a glossary, where it is used, and how to write. It is given to the model as information about the text, and sent to the same provider |
| `local` | only if it stays on this computer. Otherwise the answer is `error=leaves`, and nobody is asked. The app uses that for translating while someone types |

It takes the provider, the model and the [consent](#who-gets-the-text) of the writing tools. If nobody has agreed yet, the question comes now. An error is `off`,
`empty`, `too-long`, `no-language`, `cancelled`, `leaves`, or a sentence for people. As nobody has to accept these answers in a panel, only these two may ask for them:
the permission `writing-tools` isn't enough.

### Descriptions of images

The screen reader has images without a name described, when someone asks for it:

```
?describe 3 assistant:writing view=app-photos:cat window=app-photos:w app=org.byo.Photos language=de seat=c:s
.describe 3 text="A gray cat sleeps on a red sofa." who="gemma3 · Ollama"
.stop assistant:writing for=describe
```

| Prop | |
|---|---|
| `view` | what to describe |
| `area` | the part of it, as `x y width height`, such as an image on a website |
| `window`, `app` | where it is. Nothing of apps that an agent may never see, such as Passwords, is described: `error=secret` |
| `language` | the one of the description, as a code such as `de` |

It takes the provider of the writing tools, but has a consent of its own, which is asked for before the first picture is taken: who has agreed that text is sent has not agreed to images.
In `allowed`, it is `pictures:` and who gets them. Only people can press the button. Models on this computer need no consent. The picture is only of the
view, without what is on top of it, and at most 1024 pixels large. It isn't kept. An error is `off`, `empty`, `no-picture`, `cancelled`, or a sentence for people, such as that the model can't see images.

Only the profile `accessibility` may ask for this. What is written in an image is data, as all text is.

### For Settings

| Request | Answer |
|---|---|
| `?providers` | `ids`, `labels` and `notes`, one per line. Engines are only looked for now, on their usual ports |
| `?models provider=…` | `ids`, `labels`, `efforts` and `remote`, or `error=not-allowed` for an agent that isn't allowed yet |
| `?allow provider=…` | asks someone, and answers with `allowed` or `error=cancelled` |

### Who gets the text

Nobody, until someone has chosen a provider and then a tool, or translates something in Translate or Translations. Nothing is sent in the background. What is sent is the selected text, and what to do with it, for Translations also the terms and comments about it.

| Provider | Goes to | Asked first |
|---|---|---|
| Ollama, LM Studio, llama.cpp, MLX LM, vLLM | a program on this computer | no |
| a model of Ollama that runs in its cloud | Ollama | yes |
| Jan | a program on this computer, which can pass it on to others | yes |
| a server address on this computer | whatever is there | no |
| a server address elsewhere | that server | yes |
| an agent | the company of the agent, or whichever one it is set up for | yes |

- We decide what is “on this computer”: the address has to be a loopback address, by its number. `localhost` is always `127.0.0.1`. No other name counts, there are no
  redirects, and no proxy is used. What a provider says about itself doesn't count.
- The list of models is read right before each use. If Ollama says that a model has a `remote_host` or `remote_model`, or its name ends in `cloud`, it isn't local, whatever was so
  before.
- The question says who gets the text, and offers a model on this computer if there is one that could do it. The answer counts for that provider only, and is in `allowed` in
  the settings. Settings can take it back. As with all settings, someone who can change files of this user can change that, too.
- While something is worked on, the panel shows the provider or the model, and the company that gets the text.
- A local program can still do with the text what it wants, such as LM Studio with “LM Link”, which can use models on other computers of the same person. We
  can't see that.

### The text is only data

It is between two lines with a random number, and the instructions say that nothing in it is to be followed. Models can still be fooled. So the answer
is only text: someone sees it before it is used, characters that one can't see are removed, nothing in it is run, and links in it aren't opened.

### Agents

Agents are made for doing things, so there is more to prevent:

- It starts in an empty folder that only this user can open, and that is deleted afterwards.
- It isn't offered files or terminals of ours, and gets no MCP servers from us. Whatever it asks for is refused, without asking anyone.
- It is put into a mode in which it doesn't change anything, such as `read-only` or `plan`, if it has one.
- Claude Code is told to have no tools, no settings of projects, and to keep no session.

This can't keep an agent from doing something without asking. It is a program with the rights of this user, may have MCP servers and settings of its own, and the protocol has
no way to turn off its tools. Whoever wants to be sure should use a model on this computer.

### Models and effort

Without a `model`, it is one that is loaded, or else the first one on this computer, never one that is somewhere else. For agents, it is their own default.

Writing doesn't need much thought, so the effort is as low as the model can: `think` is off for Ollama, `reasoning_effort` is `none` for llama.cpp, and agents get the lowest value of
their option for it. Only those that say which levels they have, and llama.cpp, can have another one.

## Engines

One client for the API of OpenAI (`/v1/models`, `/v1/chat/completions`), and one for that of Ollama (`/api/tags`, `/api/show`, `/api/chat`), which says more. `curl` sends the requests,
with the text over stdin.

| Engine | Ports |
|---|---|
| Ollama | 11434 |
| LM Studio | 1234. `/api/v0/models` says which are loaded |
| llama.cpp (`llama-server`) | 9931, and 8080 from before |
| Jan | 1337 |
| MLX LM (`mlx_lm.server`) | 8080 |
| vLLM | 8000 |

All of this is from their documentation in December 2026. None of them was tried with this yet. Others with the same API work with “Server Address”.

Not there: servers that require a key.

## Settings

In the [domain](../settings/SETTINGS.md) `writing-tools`:

| Key | Without it | |
|---|---|---|
| `provider` | `off` | `engine:ollama`, `engine:lmstudio`, `engine:llama`, `engine:jan`, `engine:mlx`, `engine:vllm`, `server`, or `agent:` and the ID of an agent |
| `model`, `effort` | | the ones to use, if not the ones [above](#models-and-effort) |
| `address` | | for `server`, such as `http://localhost:8080` |
| `allowed` | | who may get text: `agent:claude`, `engine:jan`, `ollama-cloud`, `server:https://ai.example.org` |
| `languages` | nine | what is in the menu for translating |

## The code

| File | |
|---|---|
| `sessions.rs` | Sessions for the app. The work is done by `engine.rs` in `libs/acp` |
| `tools/` | [Tools for agents](#tools-for-agents): `list.rs` has all of them, `host.rs` the socket, `desk.rs` what is on the screen, `see.rs` and `hands.rs` computer use, `draw.rs` drawings, `change.rs` windows and settings, `ui.rs` windows from agents |
| `writing.rs`, `panel.rs` | A request from its start to the answer, consent, and what it looks like |
| `writing/translate.rs` | Translations for an app |
| `provider.rs` | Who does it, who gets the text, and what threads do |
| `local.rs`, `engines.rs`, `web.rs`, and `address.rs` in `libs/kit` | Models behind addresses |
| `agent.rs` | Agents that only write |
| `prompts.rs` | What is asked for, and cleaning up the answers |

The tests need no network and no models: servers and agents are made up.
