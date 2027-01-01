# Alerts

An `alert` asks something, or says that something went wrong. All of them look the same and have their buttons
in the same places, whatever app they are from.

```
+alert ask parent=w title="Delete “Plan”?" text="You can’t undo this action." buttons="delete=Delete\ncancel=Cancel" danger=delete
!press 0 ask button=cancel seat=compositor:seat
→ -alert ask
```

It makes its window itself, exactly as large as what is in it: 300 to 420 wide. The window comes once that is known. It stays
until the app destroys the alert, which is what it should do with every `!press`.

| Prop | Meaning |
|---|---|
| `title` | The question, in bold |
| `text` | What it means. It can have several lines |
| `parent` | The window that it is about. The alert is a modal [sheet](../windows/WINDOWS.md#sheets) of it then, and otherwise a small window. If a service asks something, that stays above the windows of apps, and isn't in the dock |
| `buttons` | One per line, as `name=Label`. Without any, there is “OK”, which is `ok` |
| `danger` | The names of those that destroy something, with spaces between |
| `default` | The name of the one that Enter means. If it doesn't say, it is the first one that is neither dangerous nor “Cancel”, or else “Cancel” |
| `cancel` | The name of the one that Escape means, if that isn't `cancel` |
| `icon` | Names of an [icon](../icons/ICONS.md) at the left |
| `field` | There is a field, with this in it. What is in it comes back as `text` |
| `placeholder`, `purpose` | Those of the [field](../../system/compositor/INPUT.md), such as `purpose=password` |
| `required` | The default button can only be used if there is something in the field |
| `check` | There is a checkbox with this label. The flag `checked` comes back if it is on |
| `checked` | It is on at first |
| `seat` | Who gets the focus, if not everybody |
| `app-id` | The app of the window. For what a service asks, it doesn't matter |
| `only-people` | Other programs can't answer it, see [PERMISSIONS.md](../../system/orchestrator/PERMISSIONS.md) |

Whatever is inside the alert is shown between the text and the field or buttons, and can be anything, such as a number to compare or
a picture. The alert gets as large as it needs:

```
+alert ask title="Add “Laptop” to your devices?" text="It has to show the same number." buttons="yes=Numbers Match\ncancel=Numbers Don’t Match" {
  +text ask-number content="123 456" class="w-full py-2 text-[40px] font-semibold text-fg text-center"
}
```

In Rust, that is `Alert::put_with`, or `number` for exactly this. An alert has to be at the top level, not in a view.

`title`, `text` and `buttons` can change while it is there, such as if a password was wrong.

## Where the buttons are

The app doesn't say, and the order in `buttons` only counts among those that are neither of these:

- The default one is at the far right, and “Cancel” left of it. The others are left of that. With `button-order=confirm-first` of the theme, the default one comes before the others, and “Cancel” is the last.
- A dangerous one is alone at the far left, with space between, so that nobody hits it instead of “Cancel”.
- If they don't fit next to each other, they are below each other, as wide as the alert: the default one first,
  then the others, dangerous ones, and “Cancel” last.

On a phone, an alert can be pulled down, which is the same as “Cancel” or the only button. One with several buttons and no
“Cancel” (see `cancel`) can't.

Sheets with more than one field are up to the apps, but their buttons belong to the same places. If there are several
steps, “Cancel” is alone at the left, as it throws away what was entered, and “Back” is next to “Continue”.

## Keys

Enter is the default button, Escape and ⌘. are “Cancel”, or the only one that there is. Tab, the arrows, and the first letter of a
label go to a button, which Enter and Space press then. Enter never means a dangerous one by itself, unless
`default` says so. A key that is still held from what opened the alert does nothing.
This doesn't depend on whether [keyboard navigation](CONTROLS.md#keys) is on.

## In Rust

`byo_kit::alert` has `Alert`, which writes one, and `Answer`, which reads what was chosen:

```rust
Alert::new("Delete it?").danger("delete", "Delete").cancel().parent("w").put("ask", &mut page);
// ("ask", "press")
page.remove("alert", "ask");
if Answer::of(props).button == "delete" { … }
```
