# First acceptance checks per app

Each row identifies the first operation to exercise for an app in the [inventory](apps.md).
A working fallback must complete the user operation and report real failures.
A displayed shell, a stubbed response or an explicit denial is insufficient to pass a successful flow.
Use test data and isolated test accounts. Exercise cancellation and denied access separately.
The [standalone WASIX suite][wasix] checks startup separately from the operations below.
Entries linked to the suite describe the tested subset. Unlinked entries are proposed fallbacks.
Each app has its own private session. Where a check reloads saved data, it first saves
an explicit IndexedDB snapshot unless it downloads and reopens a file.

| App | First operation to exercise | Candidate web implementation and boundary |
| --- | --- | --- |
| about | Read the running build's name and version | Checks the version label. [Test][wasix] |
| agenda | Create and edit an event, then reload its day | Creates and renames a local event and checks the restored day after reload. [Test][wasix] |
| agents | Start a conversation and receive streamed output | An authorized agent service must run external agents. |
| audio-recorder | Record, trim and play a sample | Uses a synthetic microphone stream, tests denial, trims and plays a sample, then checks the downloaded WAV length. [Test][wasix] |
| backup | Back up a test folder and restore a copy | Archive selected files with a local WASM library. System snapshots need a host service. |
| browser | Follow a link, then navigate Back | Follows a link to an intercepted test page and returns with Back. [Test][wasix] |
| calculator | Calculate, reuse history and toggle a bit | Calculates 15, clears the display, reuses history and toggles the low bit to get 14. [Chromium checks](../web/test.cjs) exercise the embedded controller, with mock clipboard and sharing. [Test][wasix] |
| camera | Capture a photo and export it | Tests denial and captures a PNG from a synthetic stream. [Test][wasix] |
| character-map | Search for a character and copy it | Searches for a snowman and checks the mock clipboard. [Offline Chromium checks](../web/characters.test.cjs) exercise the embedded controller, Unicode search, mock clipboard and favorite persistence. [Test][wasix] |
| chat | Read a conversation and send a test message | Authenticated messaging service with a test recipient. |
| clipboard-history | Reuse an earlier copy | Adds two clips to a private session and copies the first to a mock clipboard. No system monitoring. [Test][wasix] |
| color-meter | Sample a known color and copy its value | Samples an imported PNG and checks the mock clipboard for #123456. [Test][wasix] |
| commands | Find and execute a registered command | Searches for Open Calculator and verifies its window. [Test][wasix] |
| config-editor | Change and reload a setting | Adds a text key with the local settings service and reads it after reload. [Test][wasix] |
| contacts | Import a vCard, edit it and export it | Imports a test vCard and checks that an edited name appears in the downloaded vCard. [Test][wasix] |
| containers | List test containers and inspect one | Authorized container service. An isolated WASM process cannot manage host containers. |
| desktop | Browse a chosen folder and change the background | Directory picker or imported workspace and a page-local desktop. |
| device-info | Show device and software details | Checks WASIX and wasm32 in the overview. Hardware details are outside the sandbox. [Test][wasix] |
| devices | Pair a test peer and list its offered services | Explicit pairing with a compatible peer and signaling service. |
| disk-usage | Scan a folder and verify its total against a fixture | Checks the total for a simulated directory picker with a 2 KiB file. [Test][wasix] |
| disk-utility | Inspect partitions of a disposable disk image | Finds a partition in an imported MBR fixture. Physical disk operations require a host. [Test][wasix] |
| editor | Edit a selected text file, save and reopen it | Checks the bytes of a downloaded edit and reopens them after reload. [Test][wasix] |
| explorer | Navigate folders and rename a test file | Uses a simulated directory picker, opens a subfolder, renames a session copy and checks the downloaded bytes. [Test][wasix] |
| feedback | Compose and export a report | Checks the description in a downloaded report. No report is sent. [Test][wasix] |
| font-book | Preview a chosen font | Checks that a chosen TTF loads as a browser font and styles visible preview text. [Test][wasix] |
| forecast | Find a place and show its forecast | Fetch from an approved forecast provider with location chosen by the user. |
| help | Search an app guide and follow a link | Finds Notes and opens its bundled guide from the results. Links within the guide are untested. [Test][wasix] |
| icon-browser | Find and preview an icon | Filters for the left chevron and checks for a visible icon. [Test][wasix] |
| keyring | Unlock a test vault and read a test entry | A trusted vault service with explicit permission. Never substitute plain browser storage. |
| launcher | Find and open an app | Searches for and launches Calculator. [Test][wasix] |
| lexicon | Look up a known word | Looks up “sandbox” in a bundled computing glossary. [Test][wasix] |
| licenses | Search packages and open a license | Searches the WASIX dependency catalog for serde_json and checks for license text. [Test][wasix] |
| machines | Boot a test image and show its console | Authorized VM service or a browser-compatible emulator. Host virtualization needs a host. |
| mail | Read a test message and save a draft | Authorized mail provider and sanitized message display. |
| maps | Pan a map and search for a place | Fetch permitted map tiles and provider data. Use canvas or WebGPU for drawing. |
| minefield | Reveal and flag cells and restart | Flags and reveals cells, then restarts the game. [Test][wasix] |
| mixer | Adjust a stream's volume and verify gain | Web Audio for streams owned by the app. System mixing requires host access. |
| notes | Edit a note in a folder and reopen it | Toggles lists, adds a link and restores the formatted note from IndexedDB after reload. Folder changes are untested. [Test][wasix] |
| paint | Draw a stroke, undo it and export the image | Draws, undoes and redoes a stroke, then checks the PNG signature. [Test][wasix] |
| panel | Show the clock and switch between running apps | App registry inside a web workspace. OS status needs a host. |
| photos | Import images, open an album and inspect a photo | Imports a simulated folder and opens an image. Album creation is untested. [Test][wasix] |
| player | Open a media file, play, pause and seek | Plays, pauses and seeks an imported WAV with browser controls. [Test][wasix] |
| podcasts | Add a feed and play an episode | Fetch CORS-enabled feeds and use browser media playback. |
| preferences | Change a theme and restore it on reload | Chooses Paper, keeps existing settings and checks the theme after reload. [Test][wasix] |
| reader | Import a book and restore reading position | Imports a generated two-chapter EPUB and reopens it in the second chapter after reload. [Test][wasix] |
| reminders | Complete a task and reload its list | Adds and completes a reminder and checks the Completed list after reload. [Test][wasix] |
| remote-apps | List the apps a paired test computer offers | Authenticated remote host protocol over a browser-compatible transport. |
| remote-desktop | Display a paired test screen and send input | Permissioned remote endpoint with streaming video and input. |
| rules | Inspect the active policy and a test rule | Authorized policy service. A local page cannot enforce an OS firewall. |
| screenshot | Capture and export one selected surface | Checks PNG download and track shutdown on a simulated display stream. [Test][wasix] |
| solitaire | Deal cards, move one and undo | Draws from the stock on the initial deal, undoes the move and checks Redo becomes available. [Test][wasix] |
| stocks | Create a watchlist and refresh a quote | Local watchlist and provider-approved market data. |
| task-manager | List a running app and stop a test task | Track workspace workers. Other processes require host integration. |
| terminal | Run a bundled command and show its output | Runs echo in the guest shell and verifies output. No host shell access. [Test][wasix] |
| torrents | Open a test torrent and inspect its contents | Parse metadata locally. Transfer needs compatible browser peers or an authorized service. |
| trackpad | Send a gesture to a paired test receiver | Pointer events and a mutually authorized remote input service. |
| translate | Translate a phrase using a selected language pair | Browser translation API if available, local model or configured provider. |
| video-editor | Trim a short user-selected clip and play the export | WebCodecs and a muxer or a bundled codec module in a worker. |
| viewer | Open an image or PDF and change magnification | Opens a PNG and checks the 125% zoom label. [Test][wasix] |
| web-app | Open an installed web app at its start URL | Checks browser navigation with an intercepted page. Installation is unavailable. [Test][wasix] |

[wasix]: ../web/wasix/test.cjs
