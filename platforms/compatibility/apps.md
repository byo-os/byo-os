# BYO application requirements

Static evidence from **60 app crates**. See the [method and browser fallback plan](README.md).
A match means the app mentions a capability. A blank means no match. Neither represents a passing test.
Run `python3 platforms/compatibility/inventory.py --app editor` for source locations and message names.

## Controls and other daemon expansions

Counts are distinct app crates. No credit is assigned for rendering a placeholder.

| Kind | Daemon | Apps |
| --- | --- | ---: |
| app-window | windows | 55 |
| button | controls | 55 |
| toolbar | controls | 51 |
| text-field | text | 42 |
| icon | icons | 39 |
| scroll-view | controls | 38 |
| alert | controls | 35 |
| select | controls | 33 |
| list-item | controls | 32 |
| file-dialog | files | 31 |
| share | share | 31 |
| toolbar-space | controls | 31 |
| toolbar-item | controls | 30 |
| source-item | controls | 27 |
| source-list | controls | 27 |
| list-view | controls | 26 |
| button-group | controls | 22 |
| navigation-view | controls | 20 |
| form-group | controls | 19 |
| form-row | controls | 19 |
| segmented | controls | 19 |
| progress-bar | controls | 12 |
| switch | controls | 12 |
| checkbox | controls | 10 |
| thumbnail | preview | 8 |
| grid-view | controls | 7 |
| slider | controls | 7 |
| document-title | windows | 5 |
| media-view | media | 5 |
| tab | controls | 4 |
| tab-view | controls | 4 |
| color-well | pickers | 3 |
| file-icon | files | 3 |
| file-preview | preview | 3 |
| file-view | files | 3 |
| stepper | controls | 3 |
| character-view | characters | 2 |
| font-dialog | fonts | 2 |
| print-dialog | pickers | 2 |
| radio-group | controls | 2 |
| share-bar | controls | 2 |
| web-view | webview | 2 |
| annotation-view | pickers | 1 |
| color-dialog | pickers | 1 |
| file-browser | files | 1 |
| image-picker | pickers | 1 |
| window-sample | windows | 1 |
| code-scanner | pickers | 0 |
| color-crayons | pickers | 0 |
| color-picker | pickers | 0 |
| color-slider | pickers | 0 |
| color-spectrum | pickers | 0 |
| color-swatches | pickers | 0 |
| color-wheel | pickers | 0 |
| floating-panel | windows | 0 |
| font-view | fonts | 0 |
| font-well | fonts | 0 |
| scrollbar | controls | 0 |
| tabs | controls | 0 |
| toolbar-separator | controls | 0 |

## App inventory

Requests include literal `ask` wrapper candidates. Dynamic names need manual tracing.
The JSON output separates wrapper calls, requests, messages, observations and named targets.

| App | Objects | Requests | Observes or targets | Tools | Host signals |
| --- | --- | --- | --- | --- | --- |
| [about](../../apps/about) | app-window, button | launch |  | /usr/sbin/sysctl | files, images, process, threads |
| [agenda](../../apps/agenda) | app-window, button, button-group, file-dialog, menu, menu-item, navigation-view, notification, popup, scroll-view, segmented, select, setting, share, source-item, source-list, switch, text-field, toolbar, toolbar-item | (dynamic), create, event, events, import, put, remove | calendar, calendars |  | threads |
| [agents](../../apps/agents) | app-window, button, checkbox, clipboard, file-dialog, icon, list-item, list-view, menu, menu-item, notification, scroll-view, select, state, switch, text-field, toolbar, tty | (dynamic), act, news, open, paste, text-hit, write | clipboard, opener |  | images, threads |
| [audio-recorder](../../apps/audio-recorder) | app-window, button, button-group, clipboard, document-title, file-dialog, icon, list-item, list-view, media-view, menu, menu-item, popup, scroll-view, select, share, task, text-field, toolbar, toolbar-item, toolbar-space | launch | clipboard | (dynamic), ffmpeg | files, process, threads |
| [backup](../../apps/backup) | alert, app-window, button, file-dialog, file-view, form-group, form-row, menu, menu-item, navigation-view, print-dialog, progress-bar, scroll-view, select, slider, source-item, source-list, switch, toolbar, toolbar-space | (dynamic) | backup:backups, devices:link, opener, storage |  | files, images, process, threads |
| [browser](../../apps/browser) | app-window, buffer, button, button-group, clipboard, file-dialog, icon, list-item, list-view, media-player, menu, menu-item, notification, popup, scroll-view, share, tab, tab-view, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), entries, initialize, measure, open, paste, secret, share, unlock, write | appearance, clipboard, key-bindings, opener, skin, theme |  | files, images, process, threads |
| [calculator](../../apps/calculator) | app-window, button, checkbox, clipboard, list-item, list-view, menu, menu-item, popup, segmented, select, share, state, toolbar, toolbar-item, toolbar-space | paste | clipboard |  | files |
| [camera](../../apps/camera) | app-window, buffer, button, clipboard, icon, menu, menu-item, popup, segmented, select, thumbnail, toolbar, toolbar-item | (dynamic), frame | screen | ffmpeg | files, process, threads |
| [character-map](../../apps/character-map) | app-window, button, character-view, menu, menu-item, scroll-view, share, source-item, source-list, text-field, toolbar, toolbar-item | (dynamic), categories, character | characters |  | threads |
| [chat](../../apps/chat) | alert, app-window, button, character-view, clipboard, file-dialog, file-icon, form-group, form-row, icon, list-item, list-view, menu, menu-item, popup, scroll-view, share, state, switch, text-field, thumbnail, toolbar | (dynamic), edit, files, find, launch, messages, open, paste, text-hit, write | clipboard, conversation, messages, messages:all, opener |  | files, threads |
| [clipboard-history](../../apps/clipboard-history) | alert, app-window, button, list-view, menu, menu-item, popup, select, setting, share, text-field, toolbar, toolbar-space | (dynamic), entries, entry | clipboard-history, key-bindings |  | images, threads |
| [color-meter](../../apps/color-meter) | app-window, button, clipboard, color-dialog, menu, menu-item, scroll-view, select, setting, share, state | pixels | capture-tool, clipboard |  | images, threads |
| [commands](../../apps/commands) | icon, layer, setting, shortcut, text-field | launch, search | application, command, commands, key-bindings, menu, menu-item, search-all, window-info |  |  |
| [config-editor](../../apps/config-editor) | alert, app-window, button, button-group, clipboard, file-dialog, icon, list-item, list-view, menu, menu-item, notification, popup, segmented, select, setting, source-item, source-list, state, switch, text-field, toolbar, toolbar-item | (dynamic), edit, launch, open, read | application, clipboard, opener, settings, settings-domain |  | files, threads |
| [contacts](../../apps/contacts) | app-window, button, clipboard, file-dialog, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, scroll-view, select, share, source-item, source-list, state, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), contact, contacts, duplicates, export, import, merge, photo, put, remove, rename-group | address-book, contacts, opener |  | images, threads |
| [containers](../../apps/containers) | alert, app-window, button, checkbox, clipboard, file-dialog, form-group, form-row, icon, list-item, list-view, menu, menu-item, notification, popup, scroll-view, segmented, source-item, source-list, task, text-field, toolbar, toolbar-item, toolbar-space, tty | (dynamic), open, paste, selection, write | clipboard, opener | (dynamic), colima, container, docker, docker-compose, podman, ssh, systemctl | files, process, sockets, threads |
| [desktop](../../apps/desktop) | alert, file-view, menu, menu-item, notification, setting | (dynamic), open | appearance, opener, reserve, screen, window-manager |  | files, images, threads |
| [device-info](../../apps/device-info) | app-window, button, clipboard, file-dialog, icon, list-item, list-view, menu, menu-item, notification, progress-bar, share, source-item, source-list, text-field, toolbar, toolbar-item |  |  | (dynamic) | files, process, threads |
| [devices](../../apps/devices) | app-window, button, menu, menu-item, navigation-view, scroll-view, source-item, source-list, toolbar, toolbar-space |  | link-account, opener |  | threads |
| [disk-usage](../../apps/disk-usage) | alert, app-window, buffer, button, button-group, clipboard, file-dialog, file-preview, form-group, form-row, icon, list-item, list-view, menu, menu-item, popup, progress-bar, scroll-view, source-item, source-list, task, toolbar | (dynamic), launch, open | appearance, opener |  | files, images, threads |
| [disk-utility](../../apps/disk-utility) | alert, app-window, button, file-dialog, form-group, form-row, icon, menu, menu-item, notification, popup, progress-bar, scroll-view, select, share-bar, source-item, source-list, task, text-field, toolbar |  |  | (dynamic), /usr/libexec/authopen, /usr/sbin/diskutil | files, process, threads |
| [editor](../../apps/editor) | alert, app-window, button, button-group, checkbox, file-dialog, font-dialog, list-item, menu, menu-item, popup, setting, share, tab, tab-view, task, text-field, toolbar, toolbar-space | paste |  |  | files, threads |
| [explorer](../../apps/explorer) | alert, app-window, file-browser, menu, menu-item, notification, setting, tab, tab-view | open | opener |  | files |
| [feedback](../../apps/feedback) | alert, app-window, button, file-dialog, form-group, form-row, icon, menu, menu-item, scroll-view, select, text-field, thumbnail | (dynamic), launch, open, output | application, crash, opener, orchestrator:session |  | files, threads |
| [font-book](../../apps/font-book) | alert, app-window, button, button-group, clipboard, file-dialog, grid-view, list-item, menu, menu-item, navigation-view, popup, scroll-view, segmented, select, setting, share, slider, source-item, source-list, text-field, toolbar | (dynamic), font, fonts, glyphs, install, open, remove, restore | font-library, opener |  | threads |
| [forecast](../../apps/forecast) | app-window, button, form-group, form-row, icon, menu, menu-item, navigation-view, notification, popup, scroll-view, share, source-item, source-list, text-field, toolbar, toolbar-space | (dynamic), add-place, allow, arrange, find-place, forecast, refresh, remove-place | opener, weather, weather-place |  | threads |
| [help](../../apps/help) | app-window, button, button-group, clipboard, icon, list-item, list-view, menu, menu-item, scroll-view, select, source-item, source-list, text-field, toolbar, toolbar-item | (dynamic), measure, open, text-hit | opener | (dynamic), man, manpath | files, process, threads |
| [icon-browser](../../apps/icon-browser) | app-window, button, button-group, clipboard, file-dialog, grid-view, icon, list-item, menu, menu-item, navigation-view, notification, popup, scroll-view, select, share, source-item, source-list, switch, text-field, thumbnail, toolbar, toolbar-item | (dynamic), icon, icons, launch, open, picture | application, clipboard, icons, opener |  | files, threads |
| [keyring](../../apps/keyring) | alert, app-window, button, file-dialog, icon, list-item, list-view, menu, menu-item, notification, popup, scroll-view, select, share, text-field, toolbar | (dynamic), add, change-password, code, copy, create, entries, entry, generate, import, lock, open, put, remove, restore, secret, unlock | opener, vault, vaults |  | threads |
| [launcher](../../apps/launcher) | button, button-group, drag, file-icon, file-view, grid-view, icon, layer, list-item, list-view, menu-item, popup, scroll-view, segmented, setting, shortcut, text-field | console, launch, measure, more, open, quit, search | action, appearance, application, console, continue-item, desktop-picture, key-bindings, opener, reserve, screen, search, search-all, space, system-menu, task, window-info, window-manager |  | files, images, threads |
| [lexicon](../../apps/lexicon) | alert, app-window, button, button-group, clipboard, form-group, form-row, menu, menu-item, navigation-view, scroll-view, share, source-item, source-list, switch, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), define, dictionaries, remove, words | dictionary |  | process, threads |
| [licenses](../../apps/licenses) | app-window, button, clipboard, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, scroll-view, share-bar, source-item, source-list, task, text-field, toolbar, toolbar-item | (dynamic), launch, open | application, clipboard, opener |  | files, threads |
| [machines](../../apps/machines) | alert, app-window, buffer, button, clipboard, file-dialog, form-group, form-row, icon, list-item, list-view, menu, menu-item, progress-bar, scroll-view, segmented, select, stepper, switch, task, text-field, toolbar | (dynamic), launch, paste | clipboard | (dynamic), qemu-img, qemu-system-* | files, images, process, sockets, threads |
| [mail](../../apps/mail) | alert, app-window, button, button-group, checkbox, clipboard, file-dialog, file-icon, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, scroll-view, select, share, source-item, source-list, state, text-field, toolbar, toolbar-item, toolbar-space, web-view | (dynamic), account, attach, attachment, begin, delete, detach, draft, drafts, list, mark, message, move, put-draft, remove-draft, search, send, summaries, sync, thread, undo, unlock, unsend | contacts, mail, mail-account, mail-folder, opener, writing-tools |  | threads |
| [maps](../../apps/maps) | app-window, buffer, button, clipboard, form-group, form-row, icon, list-item, list-view, menu, menu-item, navigation-view, popup, radio-group, segmented, setting, share, text-field, toolbar, toolbar-space | buffer-formats, frame, open | appearance, opener, theme | curl | files, gpu, images, process, threads |
| [minefield](../../apps/minefield) | alert, app-window, button, menu, menu-item, select, stepper, toolbar, toolbar-item, toolbar-space |  | appearance |  | files, threads |
| [mixer](../../apps/mixer) | app-window, buffer, button, form-group, form-row, icon, menu, menu-item, popup, scroll-view, select, slider, toolbar, toolbar-item | frame, level |  |  | threads |
| [notes](../../apps/notes) | alert, app-window, button, button-group, file-dialog, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, share, source-item, source-list, state, text-field, toolbar, toolbar-item, toolbar-space | paste |  |  | files, threads |
| [paint](../../apps/paint) | alert, app-window, buffer, button, button-group, checkbox, clipboard, color-well, document-title, file-dialog, font-dialog, icon, menu, menu-item, popup, scroll-view, segmented, setting, share, task, text-field, toolbar, toolbar-item | paste | clipboard |  | files, images, threads |
| [panel](../../apps/panel) | popup, setting, shortcut | (dynamic), end, launch, open, quit, start | action, appearance, application, audio-device, audio-stream, backlight, battery, bluetooth-device, calendar, calendars, camera-use, capture-tool, desktop-picture, device-use, locker, media-player, menu, menu-item, network, notification, orientation-sensor, power-profile, process, radio, reserve, screen, screen-settings, space, status-area, task, tray-item, weather, window-info, window-manager |  | threads |
| [photos](../../apps/photos) | alert, app-window, buffer, button, button-group, drag, file-dialog, file-preview, form-group, form-row, grid-view, icon, list-item, media-view, menu, menu-item, navigation-view, notification, popup, scroll-view, segmented, select, share, slider, source-item, source-list, text-field, thumbnail, toolbar, toolbar-item, toolbar-space | open | appearance, opener | (dynamic), ffmpeg | files, images, process, threads |
| [player](../../apps/player) | app-window, button, file-dialog, icon, list-item, list-view, media-player, media-view, menu, menu-item, popup, share, toolbar, toolbar-space |  | appearance |  | files |
| [podcasts](../../apps/podcasts) | alert, app-window, button, file-dialog, form-group, form-row, icon, list-item, media-player, media-view, menu, menu-item, navigation-view, notification, popup, progress-bar, scroll-view, segmented, share, slider, source-item, source-list, text-field, thumbnail, toolbar, toolbar-space | open, text-hit | opener | curl | files, images, process, threads |
| [preferences](../../apps/preferences) | alert, app-window, button, checkbox, color-well, file-dialog, form-group, form-row, icon, menu, menu-item, navigation-view, progress-bar, scroll-view, segmented, select, setting, slider, source-item, source-list, text-field, thumbnail, timer, toolbar, window-sample | (dynamic), allow, apps, arrange, components, configure, connect, decide, import, launch, level, models, next, open, providers, set-default, settings, use | action, app-sandbox, appearance, application, components, desktop-theme, dictation, display, input-methods, key-bindings, link-account, opener, orchestrator:session, permission, permission-choice, reach-device, screen, screen-neighbor, search-index, speech, wallpaper, wallpapers, window-manager, writing-tools |  | files, images, process, threads |
| [reader](../../apps/reader) | alert, app-window, button, clipboard, file-dialog, form-group, form-row, grid-view, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, scroll-view, select, share, source-item, source-list, text-field, toolbar, toolbar-item, toolbar-space | open, text-hit | opener |  | files, images, threads |
| [reminders](../../apps/reminders) | app-window, button, checkbox, file-dialog, icon, list-item, list-view, menu, menu-item, navigation-view, notification, popup, scroll-view, setting, share, source-item, source-list, state, switch, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), arrange, complete, create-list, import-reminders, put-reminder, reminder, reminders, remove-list, remove-reminder | calendars, reminder-list |  | threads |
| [remote-apps](../../apps/remote-apps) | alert, app-window, button, form-group, form-row, menu, menu-item, navigation-view, scroll-view, source-item, source-list, text-field, toolbar, toolbar-space | (dynamic) | opener |  | threads |
| [remote-desktop](../../apps/remote-desktop) | alert, app-window, buffer, button, button-group, clipboard, document-title, form-group, form-row, grid-view, icon, list-item, menu, menu-item, popup, progress-bar, select, switch, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), paste, reach | clipboard | hostname, ssh | files, images, process, sockets, threads |
| [rules](../../apps/rules) | alert, app-window, button, button-group, checkbox, form-group, form-row, icon, list-item, list-view, menu, menu-item, popup, progress-bar, scroll-view, segmented, select, source-item, source-list, state, switch, text-field, toolbar, toolbar-item, toolbar-space | (dynamic), change-rules, refused, rules, try-rule | application, network-firewall:main, orchestrator:session, process | (dynamic) | process, threads |
| [screenshot](../../apps/screenshot) | notification |  | capture-tool |  | threads |
| [solitaire](../../apps/solitaire) | alert, app-window, buffer, button, button-group, grid-view, list-item, menu, menu-item, select, setting, toolbar, toolbar-space | frame | appearance |  | files, threads |
| [stocks](../../apps/stocks) | alert, app-window, button, form-group, form-row, icon, menu, menu-item, navigation-view, notification, popup, scroll-view, segmented, select, source-item, source-list, text-field, toolbar, toolbar-space | open | opener |  | files, images, threads |
| [task-manager](../../apps/task-manager) | alert, app-window, button, button-group, icon, list-item, list-view, menu, menu-item, notification, popup, progress-bar, scroll-view, segmented, select, setting, text-field, toolbar, toolbar-item, toolbar-space | (dynamic) | app, application, process, task, window-info | (dynamic), sysctl | files, images, process, threads |
| [terminal](../../apps/terminal) | alert, app-window, button, clipboard, icon, menu, menu-item, popup, share, tab, tab-view, task, toolbar, toolbar-item, tty | (dynamic), output, paste, selection, write | appearance, clipboard, key-bindings, orchestrator:session | (dynamic) | files, process, threads |
| [torrents](../../apps/torrents) | alert, app-window, button, checkbox, clipboard, file-dialog, icon, list-item, list-view, menu, menu-item, notification, popup, progress-bar, scroll-view, segmented, select, share, text-field, toolbar | (dynamic), launch, open, paste | opener | (dynamic), transmission-daemon | files, process, sockets, threads |
| [trackpad](../../apps/trackpad) | app-window, button, menu, menu-item, select, setting, text-field, toolbar, toolbar-item, toolbar-space |  | key-bindings, reach-device |  | threads |
| [translate](../../apps/translate) | alert, app-window, button, clipboard, file-dialog, menu, menu-item, navigation-view, segmented, select, share, source-item, source-list, text-field, toolbar, toolbar-item, toolbar-space | open, translate | dictionary, speech, writing-tools |  | files, threads |
| [video-editor](../../apps/video-editor) | alert, app-window, button, button-group, document-title, file-dialog, icon, media-view, menu, menu-item, notification, progress-bar, radio-group, scroll-view, segmented, select, setting, share, slider, stepper, switch, task, toolbar, toolbar-item, toolbar-space | launch, paste |  | (dynamic), ffmpeg, ffprobe | files, images, process, threads |
| [viewer](../../apps/viewer) | alert, annotation-view, app-window, button, button-group, clipboard, color-well, document-title, file-dialog, file-preview, icon, image-picker, list-item, list-view, menu, menu-item, print-dialog, scroll-view, select, share, state, thumbnail, toolbar, toolbar-item, toolbar-space | frame, save | appearance |  | files |
| [web-app](../../apps/web-app) | alert, app-window, button, button-group, menu, menu-item, share, text-field, toolbar, toolbar-space, web-view | (dynamic), forget, launch, open | appearance, opener |  | files, threads |
