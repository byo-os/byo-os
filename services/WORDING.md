# Words in the interface

How our apps, menus, settings and messages are worded. The model is macOS: standard terms, few words, and no explanations of
what one can see anyway.

## Principles

1. **Label, don't describe.** A control is called what it does or controls: “Scroll bars”, “Restore Defaults”. Not “When there are
   scroll bars” or “As usual”.
2. **Use the established term**, if there is one on macOS, Windows or GNOME. The [table](#terms) has those that we use. People
   shouldn't have to learn ours.
3. **Hints only where they help:** a consequence, a limit or something one can't guess. One short sentence. If the hint only repeats
   the label, leave it out.
4. **Say who or what.** No “it”, “they”, “then”, “there”, “that”, “someone” or “others” without what is meant being right next to
   it. Name the app, file, device or person.
5. **Buttons are verbs** that say what happens: “Delete”, “Replace”, “Don't Save”. Not “Yes”, “OK” for a choice, or “Do it”.
6. **Address people as “you”, sparingly.** The computer has no wishes: “requires a certificate”, not “wants a certificate”. No “we”, and no
   “please”, “sorry”, “oops” or exclamation marks.
7. **American English**, active voice, present tense, contractions as in speech (“can't”, “isn't”).

## Capitals and punctuation

| Where | How |
|---|---|
| Menus and menu items, buttons, tabs, toolbar items and their tooltips, window titles, items in sidebars, names of apps | Title Case: “New Private Window”, “Show in Files”, “Don't Allow” |
| Labels of settings and fields, choices in a pop-up button, checkboxes, headings of sections, columns, hints, placeholders, messages, alerts | Sentence case: “Show the battery percentage”, “When scrolling” |

- Title Case: all words, except articles, “and”, “or”, “but”, and prepositions of up to four letters (“in”, “to”, “with”, “from”). The first and
  last word always. “Is” and “It” are capitalized.
- A period only after whole sentences in messages and hints with more than one sentence. None after labels, hints that are one phrase, buttons, headings and
  titles of alerts, but a question mark if they ask.
- “…” (one character, no space) if something has to be entered or chosen before anything happens: “Save As…”, “Delete Account…”. Not for
  a mere confirmation, and not for opening a window: “Show Info”. Also for something that is going on: “Connecting…”.
- Quotes are “ ”, apostrophes ’ in what people read. A name of a file or item is in quotes in a sentence.
- Numbers as digits, with the right plural: “1 item”, “2 items”. A space before units: “12 MB”; none before %. “Wi-Fi”, “Bluetooth”, “email”.
- Don't write “click” or “tap”: “choose”, “select” and “press” are right with a mouse and with a finger.
- No trademarks of others for things of ours, also not in identifiers and names of programs: “Continue on Other Devices” (not Handoff), “Workspaces”
  (not Spaces), “Show Screen” (not AirPlay), “Send” (not AirDrop), “Backups” (not Time Machine), “Search” (not Spotlight). Apple has
  [a list](https://www.apple.com/legal/intellectual-property/trademark/appletmlist.html). Naming what others make is fine: “an AirPrint printer”.
- No colon after labels. No “e.g.”, “etc.” or slashes for “or”. Only the example of a name in an empty field has “e.g.”, so that nobody takes it for
  what is in there: “e.g. Ana Silva”.

## Messages

**Errors** say what couldn't be done, then why or what helps. Never only “That didn't work” or the text of a library. Technical details may follow at
the end, if someone needs them for a search.

| Not | But |
|---|---|
| That isn't the password | Incorrect password |
| It didn't answer | “Office” isn't responding |
| It wants a name and a certificate, which isn't possible here yet | This network requires a certificate, which isn't supported yet |
| This folder can't be read: Permission denied | You don't have permission to open “Projects” |

**Questions** (`alert`): the title is the question, with the name of what it is about, and the button repeats its verb. The text says what happens, if it
isn't obvious, and whether it can be undone.

> **Delete “Holiday.zip”?**
> This item will be deleted immediately. You can't undo this action.
> [Cancel] [Delete]

**Permissions**: “Allow “Maps” to use your location?”, with what it is used for if known. Buttons: “Don't Allow”, “Allow Once”, “Allow”.

**Empty places**: what is missing, and how to add it, if that isn't obvious: “No Notes” / “Create a note to see it here.” Searches: “No results for “abc””.

**Consent to go online** says which data goes to whom: “To search for places, your search text is sent to OpenStreetMap (nominatim.openstreetmap.org).”
Shorten these, but keep every fact: who, what, when.

**Something has to be installed**: say what people get, not what is missing: “Install QEMU to run virtual machines”, with one button. Everything
else, such as the license and the command for a terminal, is behind “More Info”.

**Empty pages** have a title, at most one short sentence, and at most two buttons. Paths, error codes and names of processes don't belong there.

**Progress**: “Copying “a.zip” to “Documents””, “3 of 12”, “About 5 minutes remaining”. Done: “Copied 12 items”.

## Terms

| Use | Not |
|---|---|
| Restore Defaults | As usual, Like before |
| Default, Automatic | As usual, As usual here |
| Now Playing | What is playing |
| Appearance: Light, Dark, Auto | Dark or light |
| Do Not Disturb | Do not disturb |
| Menu bar, dock, desktop, window, sidebar, toolbar, tab, space | bar, side |
| Text cursor (in text), pointer (of the mouse) | caret, arrow |
| Overscroll: Bounce, Stretch, Glow, None | At the end when scrolling |
| Trackpad, scroll wheel, keyboard shortcut | touchpad, wheel, key for |
| Open, Close, Quit | End, Leave |
| Force Quit | End at once, Kill |
| Delete (gone), Move to Trash (can be put back), Remove (from a list, the thing itself stays) | Throw away, Take out |
| Rename, Duplicate, Show in Files, Show Info, Quick Look | Another name, Copy of it, Look at |
| Undo, Redo, Cut, Copy, Paste, Paste and Match Style, Select All | |
| Find…, Find Next, Find Previous, Replace…, Search (in a field) | Look for |
| Sign In, Sign Out (accounts), Log Out, Lock Screen, Restart, Shut Down (computer) | Leave |
| Connect, Disconnect, Forget This Network, Pair, Unpair | Known, Near |
| My devices, Nearby devices; Known networks, Other networks | Near |
| Ethernet | Cable |
| Install, Uninstall, Update | |
| Show, Hide, Only when needed | |
| Actual Size, Zoom In, Zoom Out, Zoom to Fit, Enter Full Screen, Exit Full Screen | |
| Settings…, About <App> | Preferences, Options |
| Export…, Import…, Share…, Print…, Page Setup… | |
| Capture Entire Screen, Capture Selected Window, Capture Selected Portion, Record … | Capture a part of the screen |
| New Folder, Untitled, Untitled Folder | |
| Extract, Compress | Unpack, Pack |
| Spreadsheet, Presentation, Document, Image, Video, Audio, Application | Table, Slides, Program |
| Events (in a calendar) | Appointments |
| Notifications, tasks | Messages, things that take long |
| Power: Low Power, Balanced, High Performance | Saving, Fast |
| Strong copyleft, Weak copyleft, Permissive | |

## Finding things by other words

The command palette and the search in Settings have lists of words that aren't shown. If a label changes, keep the old words there, and add those that
other systems use.

## For the code

Comments and documents may explain in whole sentences as before. Names of commands, kinds and settings (`tray-icons=needed`) are not text for people
and don't change with the wording.
