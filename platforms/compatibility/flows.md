# First acceptance checks per app

These are proposed tests, grouped by crate name to match the [inventory](apps.md).
A working fallback must complete the user operation and report real failures.
A displayed shell, a stubbed response or an explicit denial is insufficient to pass a successful flow.
Use test data and isolated test accounts. Exercise cancellation and denied access separately.
When adding tests, link the evidence from this table and distinguish simulated services from live ones.

| App | First operation to exercise | Candidate web implementation and boundary |
| --- | --- | --- |
| about | Read the running build's name and version | Embed build metadata. Identify the browser environment honestly. |
| agenda | Create and edit an event, then reload its day. [Apple check](../apple/CalendarChecks.swift) uses the local BYO calendar provider with temporary storage and also searches and reopens the event. | IndexedDB calendar with iCalendar interchange. Account sync needs a provider. |
| agents | Start a conversation and receive streamed output | An authorized agent service must run external agents. |
| audio-recorder | Record, trim and play a sample | MediaRecorder and Web Audio after microphone permission. Use a local codec module for missing formats. |
| backup | Back up a test folder and restore a copy | Archive selected files with a local WASM library. System snapshots need a host service. |
| browser | Follow a link, then navigate Back. The [Apple check](../apple/BrowserChecks.swift) follows an in-page link in WebKit and navigates back and forward. It also verifies tab restoration, private browsing exclusions, history titles and startup preferences. | Browser navigation for external content. Cross-origin content may forbid embedding or inspection. |
| calculator | Calculate, reuse history and toggle a bit. The [Apple check](../apple/embedded-test.sh) reuses a result after relaunch. | [Chromium checks](../web/test.cjs) exercise the embedded controller, with mock clipboard and sharing. |
| camera | Capture a photo and export it | getUserMedia with explicit camera permission and canvas encoding. |
| character-map | Search for a character and copy it. The [Apple check](../apple/CharacterChecks.swift) verifies the private pasteboard and restores a favorite after relaunch. | [Offline Chromium checks](../web/characters.test.cjs) exercise the embedded controller, Unicode search, mock clipboard and favorite persistence. |
| chat | Read a conversation and send a test message. The [Apple check](../apple/ReactionChecks.swift) opens a conversation from a local stand-in for the messaging service, finds an emoji in the reaction panel and verifies the outgoing reaction. Sending a message remains untested. | Authenticated messaging service with a test recipient. |
| clipboard-history | Reuse an earlier copy. [Apple check](../apple/ClipboardChecks.swift) | Keep app-local history with consent. System clipboard monitoring is outside a page's reach. |
| color-meter | Sample a known color and copy its value | EyeDropper when supported, or sample an imported image. [Apple sampling check](../apple/PixelChecks.swift) |
| commands | Find and execute a registered command | Index the active app's menu actions within the mount. |
| config-editor | Change and reload a setting | Scoped settings store. System settings need a host adapter. |
| contacts | Import a vCard, edit it and export it. The [Apple check](../apple/ContactChecks.swift) checks field visibility and draft isolation, then reads the export from a temporary file. | Contact records in IndexedDB and user-selected files. |
| containers | List test containers and inspect one | Authorized container service. An isolated WASM process cannot manage host containers. |
| desktop | Browse a chosen folder and change the background | Directory picker or imported workspace and a page-local desktop. |
| device-info | Show device and software details. The [Apple check](../apple/DeviceChecks.swift) covers screen dimensions, device class, hardware subscriptions and conditional battery visibility. Software inventory remains unverified. | Distinguish browser-reported values from hardware requiring host access. |
| devices | Pair a test peer and list its offered services | Explicit pairing with a compatible peer and signaling service. |
| disk-usage | Scan a folder and verify its total against a fixture. The [Apple check](../apple/PreviewChecks.swift) verifies the folder and file sizes against allocated blocks, opens a Unicode text preview and closes the sheet. It also checks category navigation on iPhone. | Sum selected file sizes in a worker. Do not interpret browser quota as disk usage. |
| disk-utility | Inspect partitions of a disposable disk image | A read-only WASM image parser for imports. Physical disk operations require a host. |
| editor | Edit a selected text file, save and reopen it. The [Apple check](../apple/WrapChecks.swift) toggles wrapping, scrolls both ways, checks undo and saves a Unicode edit. It compares the UTF-8 bytes on disk and opens the file again after closing its tab. | File input and download or a user-granted file handle. Test metadata and rich text separately. |
| explorer | Navigate folders and rename a test file. The [Apple check](../apple/FileChecks.swift) also verifies duplication, external changes, filtering and selection across four view modes. | Origin-private file system or a writable directory handle. |
| feedback | Compose and export a report | Download a redacted report. Sending needs a configured endpoint and confirmation. |
| font-book | Preview a chosen font. The [Apple check](../apple/FontChecks.swift) selects bundled Inter, checks the mounted specimen and compares glyph outlines after changing the weight. | FontFace for page-local fonts. System installation needs a host. |
| forecast | Find a place and show its forecast | Fetch from an approved forecast provider with location chosen by the user. |
| help | Search an app guide and follow a link. The [Apple check](../apple/ProseChecks.swift) finds the sharing guide, clicks a character in its Clipboard link, verifies the destination and checks heading positions from Contents. | Bundle help pages and index. Supply pre-rendered manuals instead of calling man. |
| icon-browser | Find and preview an icon | Embed icon catalog and licensed assets. |
| keyring | Unlock a test vault and read a test entry | A trusted vault service with explicit permission. Never substitute plain browser storage. |
| launcher | Find and open an app | On macOS and iOS, each app is a bundle of its own that the system opens. The web host still needs its own navigation. |
| lexicon | Look up a known word | Bundled dictionary indexed by a worker or an authorized dictionary provider. |
| licenses | Search packages and open a license | Bundle notices and package metadata at build time. |
| machines | Boot a test image and show its console | Authorized VM service or a browser-compatible emulator. Host virtualization needs a host. |
| mail | Read a test message and save a draft. Apple checks cover [account setup and cancellation](../apple/MailChecks.swift) and [marking mail as read, archiving, undoing the archive and saving a draft](../apple/DraftChecks.swift). | Authorized mail provider and sanitized message display. |
| maps | Pan a map and search for a place | Fetch permitted map tiles and provider data. Use canvas or WebGPU for drawing. |
| minefield | Reveal and flag cells and restart. [Apple check](../apple/PointerChecks.swift) uses the game controller with synthetic AppKit mouse events and injected UIKit touch samples. | Shared game logic and browser timers, with a deterministic board for tests. |
| mixer | Adjust a stream's volume and verify gain | Web Audio for streams owned by the app. System mixing requires host access. |
| notes | Edit a note in a folder and reopen it | IndexedDB records with import and export. |
| paint | Draw a stroke, undo it and export the image. [Apple check](../apple/PaintChecks.swift) | Canvas and a downloadable image. |
| panel | Show the clock and switch between running apps | App registry inside a web workspace. OS status needs a host. |
| photos | Import images, open an album and inspect a photo. The [Apple check](../apple/GridChecks.swift) scans a temporary Pictures folder, exercises grid selection, opens a photo, checks zoom, pan and reset in the native scroll view and plays a silent movie. Import and albums remain untested. | File selection, local thumbnails and a browser-owned index. |
| player | Open a media file, play, pause and seek | HTML media elements with codec detection and local decoding where feasible. |
| podcasts | Add a feed and play an episode | Fetch CORS-enabled feeds and use browser media playback. |
| preferences | Change a theme and restore it on reload | Mount-scoped preferences. System changes need a host service. |
| reader | Import a book and restore reading position. [Apple check](../apple/ReaderChecks.swift) and [EPUB fixture](../apple/reader-test.sh) | Local format decoder and IndexedDB bookmarks. |
| reminders | Complete a task and reload its list. The [Apple check](../apple/ReminderChecks.swift) flags a reminder, completes a tagged task, relaunches the app, checks the Flagged list and restores the completed task. | IndexedDB lists. Background alerts depend on browser support and permission. |
| remote-apps | List the apps a paired test computer offers | Authenticated remote host protocol over a browser-compatible transport. |
| remote-desktop | Display a paired test screen and send input | Permissioned remote endpoint with streaming video and input. |
| rules | Inspect the active policy and a test rule | Authorized policy service. A local page cannot enforce an OS firewall. |
| screenshot | Capture and export one selected surface. The [iOS check](../apple/ScreenshotChecks.swift) captures a BYO window, validates the PNG, and opens the Files exporter. | getDisplayMedia with the browser's chooser and prompt track shutdown. |
| solitaire | Deal cards, move one and undo | Shared game state, pointer handling and a canvas or DOM renderer. |
| stocks | Create a watchlist and refresh a quote | Local watchlist and provider-approved market data. |
| task-manager | List a running app and stop a test task | Track workspace workers. Other processes require host integration. |
| terminal | Run a bundled command and show its output | Worker-hosted WASI or WASIX guest with explicit virtual files and streams. No host shell access. |
| torrents | Open a test torrent and inspect its contents | Parse metadata locally. Transfer needs compatible browser peers or an authorized service. |
| trackpad | Send a gesture to a paired test receiver | Pointer events and a mutually authorized remote input service. |
| translate | Translate a phrase using a selected language pair | Browser translation API if available, local model or configured provider. |
| video-editor | Trim a short user-selected clip and play the export | WebCodecs and a muxer or a bundled codec module in a worker. |
| viewer | Open an image or PDF and change magnification | Browser image decoder or bundled PDF renderer. |
| web-app | Open an installed web app at its start URL. The [Apple check](../apple/SiteChecks.swift) installs from a regular browser tab, verifies the name and icon, and loads the manifest start URL in WebKit. | Browser navigation and app manifest. Arbitrary external sites cannot always be embedded. |
