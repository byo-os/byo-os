# Dialogs

A `dialog` is what is in a sheet or another window that asks for something: a title, the content, and buttons. The app says what each button
is for, and the controls daemon puts it where people expect that. For a question with a few buttons, use an [`alert`](ALERTS.md), which also makes its window.

```
+app-window new parent=w sheet modal fixed fit-height width=440 {
  +view new-body class="w-full h-full flex-col gap-3 p-dialog skin-window-content skin-dialog rounded-concentric overflow-clip" {
    +dialog new-dialog title="New Folder" actions="cancel=Cancel\nconfirm=Create" {
      +text-field name
      ::cancel  { +button no label=Cancel }
      ::confirm { +button yes label=Create variant=primary }
    }
  }
}
```

What the dialog consists of is directly in the view around it, which says the gaps and the space around it.

## Slots

| Slot        | What for                                                       | On a computer                     | On a phone                 |
|-------------|----------------------------------------------------------------|-----------------------------------|----------------------------|
| `::_`       | The content                                                    | In the middle, and scrolls        | The same                   |
| `::confirm` | What the dialog is for, or Done                                | At the right                      | At the right of the bar    |
| `::cancel`  | Leaves it, and nothing happens                                 | Before `confirm`                  | At the left of the bar     |
| `::also`    | Something else to do with it, such as Copy or Print            | Before `cancel`                   | Below the content          |
| `::danger`  | What nobody should hit by accident                             | Far left                          | Below everything           |
| `::extra`   | Something about the dialog itself, such as “Restore Defaults” or a `help-button` | At the left, after `danger`       | Below the content          |
| `::note`    | A few words, such as the size of a file                        | Between those at both sides       | Below the content          |

A theme with `button-order=confirm-first` has `cancel` after `confirm` in a row, as in Windows. With `dialog-buttons=bar`, all is as on a phone, as in GNOME.

A `help-button` for a page about the dialog is in `::extra`, with the label `?` in `actions`. In Rust, that is `Actions::help`, and `byo_kit::help` opens the page.

They are ordinary buttons of the app, which gets `!press` from them. They stay the same objects if the window goes from a computer to a phone.

## Props

- `title`
- `actions` has a line for each thing in a slot other than `::_`, with the slot and the label: `cancel=Cancel`. The daemon isn't told what is in slots, but has
  to know how many buttons there are and how long they are. Without this prop, there is a row with a place for each at the bottom, also on a phone.
  If it is empty, there is no row.
- `fills`: the content isn't put into something that scrolls, as it has a list or so that does. It should have something with `flex-1`.
- `title-in-bar`: on a computer, there is no title, because the content or the window has one.
- `question`: the buttons stay below the content on a phone, too, as those of an `alert` do. Also for windows that aren't sheets, as they have a title of their own there.
- `cancel-apart`: Cancel is far left on a computer, because it would throw away a lot.
- `edge=plain` or `edge=line`: there is no space around the dialog, so the buttons have their own, with a line in the latter case.

## On a phone

There is a bar at the top with Cancel, the title and the button that confirms, if

- there is at most one `cancel` and one `confirm`, and at least one of them,
- both labels have at most 20 characters together, and
- it isn't a `question`.

Otherwise, the buttons are in a row at the bottom, as on a computer, with several lines if needed. The title is in the bar if its length and twice that of the longer
button are at most 32 characters, as it is in the middle. If not, it is below the bar.

## In Rust

`byo_kit::page::Sheet` makes the window and what is in it:

```rust
let actions = Actions::new()
    .danger("sheet-delete", "Delete")
    .cancel("sheet-no", "Cancel")
    .confirm("sheet-yes", "Save")
    .disabled_if(!can_save);
Sheet::new(APP, "Edit", 440).draw(page, content, actions);
```

`byo_kit::dialog::Dialog` is only the dialog, for windows that are made in another way, and has a `part` for those that are drawn with `Parts`.
