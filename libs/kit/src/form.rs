//! What people set things with: cards with rows, and the controls in them. The Settings and the
//! sheets of apps look the same this way.

use crate::out::val;
use crate::page::Page;

/// A card with a title, if that isn't empty
pub fn card(id: &str, title: &str, page: &mut Page, rows: impl FnOnce(&mut Page)) {
    if !title.is_empty() {
        page.text(&format!("{id}-t"), title, "text-sm font-semibold text-fg");
    }
    let class =
        "w-full shrink-0 flex flex-col rounded-xl bg-raised border border-line px-4 py-1 mb-3";
    page.view(id, class, rows);
}

fn label_of(id: &str, class: &str, label: &str, note: &str, page: &mut Page) {
    page.view(&format!("{id}-what"), class, |page| {
        page.text(&format!("{id}-label"), label, "text-sm text-fg");
        if !note.is_empty() {
            page.text(&format!("{id}-note"), note, "text-xs text-fg-muted");
        }
    });
}

/// What it is about, and what changes it
pub fn row(id: &str, label: &str, note: &str, page: &mut Page, control: impl FnOnce(&mut Page)) {
    let class = "relative w-full flex flex-row items-center gap-4 py-2 min-h-[48px]";
    page.view(&format!("{id}-row"), class, |page| {
        label_of(id, "flex-1 min-w-0 flex flex-col", label, note, page);
        control(page);
    });
}

/// The same for something wide, which goes below the label if there isn't enough space
pub fn wide_row(
    id: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    control: impl FnOnce(&mut Page),
) {
    let class = "relative w-full flex flex-col gap-2 py-2 min-h-[48px] \
                 @md:flex-row @md:items-center @md:gap-4";
    page.view(&format!("{id}-row"), class, |page| {
        let class = "w-full flex flex-col @md:w-auto @md:flex-1 @md:min-w-0";
        label_of(id, class, label, note, page);
        control(page);
    });
}

pub fn line(id: &str, page: &mut Page) {
    page.view(id, "w-full h-px bg-line", |_| ());
}

/// Rows with a line between each two of them
pub struct Rows {
    id: String,
    count: usize,
}

impl Rows {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            count: 0,
        }
    }

    /// Another one comes.
    pub fn next(&mut self, page: &mut Page) {
        if self.count > 0 {
            line(&format!("{}-{}", self.id, self.count), page);
        }
        self.count += 1;
    }

    /// How many there are, for the ID of the last one
    pub fn count(&self) -> usize {
        self.count
    }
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
