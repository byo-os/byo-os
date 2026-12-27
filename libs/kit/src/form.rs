//! What people set things with: groups with rows, and the controls in them. The Settings and those of apps look
//! the same this way, as the controls daemon draws them, see `CONTROLS.md`.

use crate::out::val;
use crate::page::Page;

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
    let mut props = vec![val("class", "w-full shrink-0 mb-3")];
    if !title.is_empty() {
        props.push(val("title", title));
    }
    if !note.is_empty() {
        props.push(val("note", note));
    }
    page.put_with("form-group", id, &props, rows);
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

/// A menu. `options` has a `value=label` in each line, and `width` classes for how wide it is.
pub fn select_as_wide(id: &str, options: &str, value: &str, width: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("value", value),
        val("placeholder", "Choose…"),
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
