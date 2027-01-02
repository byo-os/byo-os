<!-- org.byo.AccessibilityInspector | org.byo.AccessibilityInspector | accessibility, a11y, screen reader, aria, role, label, developer, audit, test -->
# Accessibility Inspector

See what an app is like for people who use a screen reader, and what is missing, without having to know how to use one.

## Inspect a window

1. Open the app that you want to inspect.
2. Choose its window in the sidebar. The list shows everything that the screen reader finds there, in the order in which it is read.
3. Select something to see what the screen reader says about it. It also gets a frame on the screen.

To find something that you see, press ⇧⌘I, and click it on the screen. The app doesn’t notice that click. Press Esc to cancel.

## Find problems

Choose *Problems* in the pop-up menu to only see those, or press ⌘G to go to the next one. At the right, you see what is wrong, and what to do about it.

To copy a list of all problems in the window, for example for a bug report, press ⇧⌘C. Names of things in the window are in it, so check it before you share it.

| Problem | Meaning |
|---|---|
| No name | People only hear “button”, and not what it does |
| Image without a description | Nobody hears what the image shows |
| The name is only a symbol | The screen reader has no word for it |
| No role | The screen reader has to guess what it is |
| Unknown role | The screen reader doesn’t know the role |
| No state | Nobody hears whether it is on |
| No value | Nobody hears how it is set |
| Skipped heading level | It seems that a heading is missing |

Not everything can be found automatically, such as names that are wrong, low contrast, or things that can’t be reached with the keyboard. Also [try the app with the screen reader](help:accessibility#try-out-an-app).

## If something is missing

- Passwords are never shown.
- The frame is on top of all windows. Put the windows next to each other to see what is in it.
- What is in a window of its own, such as an open menu, isn’t a part of the window that opened it.
- Apps for other desktops only show their contents if they support accessibility. Some have to be opened again after Accessibility Inspector.
