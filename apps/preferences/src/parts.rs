//! What pages are made of: cards with rows, and the controls in them.

use byo_kit::out::{flag, val};
use byo_kit::page::Page;

/// How wide menus are. Next to them, there has to be space for what they are about, also in a window
/// that is as narrow as it can be.
const WIDTH: &str = "w-[130px] @md:w-[180px]";

/// Some dark and some light behind the small pictures
const SCREEN: &str = "bg-sky-200 dark:bg-slate-800";

/// A card with a title
pub fn card(id: &str, title: &str, page: &mut Page, rows: impl FnOnce(&mut Page)) {
    page.text(&format!("{id}-t"), title, "text-sm font-semibold text-fg");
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
    id: &'static str,
    count: usize,
}

impl Rows {
    pub fn new(id: &'static str) -> Self {
        Self { id, count: 0 }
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

pub fn icon(id: &str, names: &str, page: &mut Page) {
    let props = [
        val("name", names),
        val("size", "24"),
        val("class", "flex-none"),
    ];
    page.put("icon", id, &props);
}

/// A row with a picture
pub fn thing(
    id: &str,
    names: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    rest: impl FnOnce(&mut Page),
) {
    let class = "w-full flex flex-row items-center gap-3";
    page.view(&format!("{id}-thing"), class, |page| {
        icon(&format!("{id}-icon"), names, page);
        page.view(
            &format!("{id}-rest"),
            "flex-1 min-w-0 flex flex-col",
            |page| {
                row(id, label, note, page, rest);
            },
        );
    });
}

pub fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", variant),
    ];
    page.put("button", id, &props);
}

pub fn switch(id: &str, is_on: bool, page: &mut Page) {
    let props = [val("checked", is_on.to_string()), val("events", "change")];
    page.put("switch", id, &props);
}

pub fn checkbox(id: &str, is_on: bool, page: &mut Page) {
    let props = [val("checked", is_on.to_string()), val("events", "change")];
    page.put("checkbox", id, &props);
}

/// `options` has a `value=label` in each line.
pub fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    select_as_wide(id, options, value, WIDTH, page);
}

/// The same with classes for how wide it is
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

/// `(from, to, step)`
pub fn slider(id: &str, range: (f64, f64, f64), value: f64, page: &mut Page) {
    let props = [
        val("min", range.0.to_string()),
        val("max", range.1.to_string()),
        val("step", range.2.to_string()),
        val("value", value.to_string()),
        val("events", "input,change"),
        flag("plain"),
    ];
    let class = "w-[110px] @md:w-[180px] shrink-0 flex flex-col";
    page.view(&format!("{id}-box"), class, |page| {
        page.put("slider", id, &props);
    });
}

/// Something round to choose a color with. `inside` is for what isn't a color.
pub fn swatch(
    id: &str,
    name: &str,
    color: &str,
    is_chosen: bool,
    page: &mut Page,
    inside: impl FnOnce(&mut Page),
) {
    let ring = match is_chosen {
        true => "border-fg",
        false => "border-transparent",
    };
    let props = [
        val(
            "class",
            format!("w-6 h-6 p-[2px] rounded-full shrink-0 border-2 {ring}"),
        ),
        val("events", "pointerdown"),
        val("cursor", "pointer"),
        val("aria-label", name),
    ];
    page.put_with("view", id, &props, |page| {
        if color.is_empty() {
            return inside(page);
        }
        let props = [
            val(
                "class",
                "w-full h-full rounded-full border border-line pointer-events-none",
            ),
            val("background-color", color),
        ];
        page.put("view", &format!("{id}-c"), &props);
    });
}

/// A small screen with something on it, to choose from several. What is in it is placed by `class`.
pub fn picture(
    id: &str,
    label: &str,
    class: &str,
    is_chosen: bool,
    page: &mut Page,
    inside: impl FnOnce(&mut Page),
) {
    let ring = match is_chosen {
        true => "border-accent",
        false => "border-line",
    };
    page.press(id, "flex flex-col items-center gap-1", |page| {
        let class = format!(
            "relative w-[76px] h-[50px] shrink-0 rounded-lg border-2 {ring} {SCREEN} \
             flex overflow-clip pointer-events-none {class}"
        );
        page.view(&format!("{id}-screen"), &class, inside);
        page.text(&format!("{id}-label"), label, "text-xs text-fg-muted");
    });
}

/// The class of what a picture is about, such as the dock in it
pub fn mark(is_chosen: bool) -> &'static str {
    match is_chosen {
        true => "bg-accent",
        false => "bg-fg-muted",
    }
}

/// A large screen, for something in its corners
pub fn screen(id: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let class = format!(
        "relative w-full max-w-[420px] h-[150px] shrink-0 self-center rounded-xl border-2 border-line \
         {SCREEN} flex flex-col justify-between p-2 overflow-clip"
    );
    page.view(id, &class, inside);
}
