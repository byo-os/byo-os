//! What people set things with: groups with rows, and the controls in them. The Settings and those of apps look
//! the same this way, as the controls daemon draws them, see `CONTROLS.md`.

use byo::Prop;

use crate::out::{flag, val};
use crate::page::Page;
use crate::props::get;
use crate::tr;

/// A group with a title, if that isn't empty. All in it has to be in rows, which have lines between them.
pub fn card(id: &str, title: &str, page: &mut Page, rows: impl FnOnce(&mut Page)) {
    card_with_note(id, title, "", page, rows);
}

/// The same with an explanation of all of it, below the title
pub fn card_with_note(
    id: &str,
    title: &str,
    note: &str,
    page: &mut Page,
    rows: impl FnOnce(&mut Page),
) {
    let more = [("title", title), ("note", note)];
    let more = more.into_iter().filter(|(_, value)| !value.is_empty());
    let mut props = vec![val("class", "w-full shrink-0 mb-3")];
    props.extend(more.map(|(name, value)| val(name, value)));
    page.put_with("form-group", id, &props, rows);
}

/// The same with rows that people can put into another order. `order` has the IDs that these were made with, and in the
/// end those that stay there. All others come first.
pub fn card_in_order(
    id: &str,
    title: &str,
    order: &[String],
    page: &mut Page,
    rows: impl FnOnce(&mut Page),
) {
    let order: Vec<_> = order.iter().map(|id| format!("{id}-row")).collect();
    let props = [
        val("class", "w-full shrink-0 mb-3"),
        val("title", title),
        val("order", order.join("\n")),
    ];
    page.put_with("form-group", id, &props, rows);
}

/// Whether a row of [`card_in_order`] can be moved
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moves<'a> {
    No,
    Yes,
    /// Only together with the row of this ID
    With(&'a str),
}

/// A [`row_with_icon`] in [`card_in_order`]
pub fn movable_row(
    id: &str,
    moves: Moves,
    (icon, label, note): (&str, &str, &str),
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    let mut props = vec![val("label", label)];
    let more = [("note", note), ("icon", icon)];
    let more = more.into_iter().filter(|(_, value)| !value.is_empty());
    props.extend(more.map(|(name, value)| val(name, value)));
    match moves {
        Moves::No => {}
        Moves::Yes => props.push(flag("movable")),
        Moves::With(other) => props.push(val("with", format!("{other}-row"))),
    }
    page.put_with("form-row", &format!("{id}-row"), &props, control);
}

/// A cross in a row that takes something away. `what` is its name, for screen readers and hints.
pub fn remove(id: &str, what: &str, is_disabled: bool, page: &mut Page) {
    remove_as(id, &tr!("Remove {what}", what), is_disabled, page);
}

/// The same with all of the label, for what has no name of its own: “Remove Bookmark”
pub fn remove_as(id: &str, label: &str, is_disabled: bool, page: &mut Page) {
    let mut props = vec![
        val("sign", "close"),
        val("label", label),
        val("variant", "ghost"),
        val("size", "sm"),
        val("class", "shrink-0"),
    ];
    props.extend(is_disabled.then(|| flag("disabled")));
    page.put("button", id, &props);
}

/// What `!reorder` says: the IDs of rows in their new order, and that of the one that was moved
pub fn reordered(props: &[Prop]) -> (Vec<String>, String) {
    let id = |row: &str| row.strip_suffix("-row").unwrap_or(row).to_owned();
    let order = get(props, "order").unwrap_or_default().lines();
    let item = get(props, "item").unwrap_or_default();
    (order.map(id).collect(), id(item))
}

/// What it is about, and what changes it
pub fn row(id: &str, label: &str, note: &str, page: &mut Page, control: impl FnOnce(&mut Page)) {
    put_row(
        id,
        label,
        [("note", note), ("icon", ""), ("stacked", "")],
        page,
        control,
    );
}

/// The same for something wide, which goes below the label if there isn't enough space
pub fn wide_row(
    id: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    put_row(
        id,
        label,
        [("note", note), ("icon", ""), ("stacked", "auto")],
        page,
        control,
    );
}

/// The same for what always needs all of the width, such as a gallery
pub fn stacked_row(
    id: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    put_row(
        id,
        label,
        [("note", note), ("icon", ""), ("stacked", "true")],
        page,
        control,
    );
}

/// A [`row`] with the names of an icon, as in `ICONS.md`
pub fn row_with_icon(
    id: &str,
    icon: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    put_row(
        id,
        label,
        [("note", note), ("icon", icon), ("stacked", "")],
        page,
        control,
    );
}

fn put_row(
    id: &str,
    label: &str,
    more: [(&str, &str); 3],
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    let mut props = vec![val("label", label)];
    let more = more.into_iter().filter(|(_, value)| !value.is_empty());
    props.extend(more.map(|(name, value)| val(name, value)));
    page.put_with("form-row", &format!("{id}-row"), &props, control);
}

/// A row for something else, which has all of the width
pub fn plain_row(id: &str, page: &mut Page, content: impl FnOnce(&mut Page)) {
    page.put_with("form-row", id, &[], content);
}

/// The label of a [`plain_row`], if it can't be that of a [`row`]
pub fn label(id: &str, label: &str, note: &str, page: &mut Page) {
    page.view(
        &format!("{id}-what"),
        "flex-1 min-w-0 flex flex-col",
        |page| {
            page.text(&format!("{id}-label"), label, "text-sm skin-form-label");
            if !note.is_empty() {
                page.text(&format!("{id}-note"), note, "text-xs skin-form-note");
            }
        },
    );
}

pub fn switch(id: &str, is_on: bool, page: &mut Page) {
    let props = [val("checked", is_on.to_string()), val("events", "change")];
    page.put("switch", id, &props);
}

/// Gray out a [`row`] and its control, which has this type and ID, as something else makes it useless for now.
pub fn gray_out(row: &str, (kind, id): (&str, &str), page: &mut Page) {
    page.patch("form-row", &format!("{row}-row"), &[flag("disabled")]);
    page.patch(kind, id, &[flag("disabled")]);
}

/// A menu. `options` has a `value=label` in each line, and `width` classes for how wide it is.
pub fn select_as_wide(id: &str, options: &str, value: &str, width: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("value", value),
        val("placeholder", tr!("Choose…")),
        val("class", width),
        val("events", "change"),
    ];
    page.put("select", id, &props);
}

/// Someone can have written something else into a file. It is there as well then, to be seen.
pub fn with_own(options: &str, value: &str, label: impl FnOnce() -> String) -> String {
    let mut values = options.lines().filter_map(|l| l.split_once('='));
    match values.any(|(v, _)| v == value) {
        true => options.to_owned(),
        false => format!("{options}\n{value}={}", label()),
    }
}
