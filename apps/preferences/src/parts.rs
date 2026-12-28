//! What pages are made of: cards with rows, and the controls in them.

pub use byo_kit::form::{
    card, card_with_note, label, plain_row, row, row_with_icon, select_as_wide, switch, wide_row,
    with_own,
};
use byo_kit::out::{flag, val};
use byo_kit::page::Page;

/// How wide menus are. Next to them, there has to be space for what they are about, also in a window
/// that is as narrow as it can be.
const WIDTH: &str = "w-[130px] @md:w-[180px]";

/// Some dark and some light behind the small pictures
const SCREEN: &str = "bg-sky-200 dark:bg-slate-800";

pub fn icon(id: &str, names: &str, page: &mut Page) {
    let props = [
        val("name", names),
        val("size", "24"),
        val("class", "flex-none"),
    ];
    page.put("icon", id, &props);
}

/// That of an app, whose name is that of its `application` object
pub fn app_icon(name: &str) -> String {
    format!("app:{name} sf:app.fill fd:application-x-executable")
}

pub fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", variant),
    ];
    page.put("button", id, &props);
}

/// A row that leads to another page, whose name is that of a `Place`. `value` is what is chosen there, or nothing.
pub fn link(name: &str, icons: &str, label: &str, value: &str, page: &mut Page) {
    let id = format!("link-{name}");
    plain_row(&format!("{id}-row"), page, |page| {
        // It is as large as the row, and below what is in it, which lets everything through.
        let class = "absolute -left-2 -right-2 inset-y-0 w-auto h-auto";
        let props = [
            val("aria-label", label),
            val("variant", "ghost"),
            val("class", class),
        ];
        page.put("button", &id, &props);
        let class = "relative w-full flex flex-row items-center gap-3 pointer-events-none";
        page.view(&format!("{id}-in"), class, |page| {
            icon(&format!("{id}-icon"), icons, page);
            let class = "flex-1 min-w-0 text-sm skin-form-label truncate";
            page.text(&format!("{id}-label"), label, class);
            if !value.is_empty() {
                let class = "shrink-0 max-w-1/2 text-sm text-fg-muted truncate";
                page.text(&format!("{id}-value"), value, class);
            }
            // Lines and not an icon, as those have a color that is for what can be pressed alone.
            page.view(&format!("{id}-more"), "relative flex-none w-3 h-3", |page| {
                let class = "absolute left-0 top-[2px] w-2 h-2 border-t-[1.5px] border-r-[1.5px] \
                             border-fg-faint rotate-45";
                page.view(&format!("{id}-more-line"), class, |_| ());
            });
        });
    });
}

/// `options` has a `value=label` in each line.
pub fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    select_as_wide(id, options, value, WIDTH, page);
}

/// The same with a line for the icon of each, see `CONTROLS.md`
pub fn select_with_icons(id: &str, options: &str, icons: &str, value: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("icons", icons),
        val("value", value),
        val("placeholder", "Choose…"),
        val("class", WIDTH),
        val("events", "change"),
    ];
    page.put("select", id, &props);
}

/// `(from, to, step)`
pub fn slider(id: &str, range: (f64, f64, f64), value: f64, page: &mut Page) {
    slider_with_mark(id, range, value, None, page);
}

/// The same with a line at the value that is recommended, which is easy to hit
pub fn slider_with_mark(
    id: &str,
    range: (f64, f64, f64),
    value: f64,
    mark: Option<f64>,
    page: &mut Page,
) {
    let mut props = vec![
        val("min", range.0.to_string()),
        val("max", range.1.to_string()),
        val("step", range.2.to_string()),
        val("value", value.to_string()),
        val("events", "input,change"),
        flag("plain"),
    ];
    props.extend(mark.map(|mark| val("mark", mark.to_string())));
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
            format!("w-6 h-6 phone:w-9 phone:h-9 p-[2px] rounded-full shrink-0 border-2 {ring}"),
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

/// The border of one of several pictures to choose from
pub fn ring(is_chosen: bool) -> &'static str {
    match is_chosen {
        true => "skin-picture-chosen",
        false => "skin-picture",
    }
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
    let border = ring(is_chosen);
    page.press(id, "flex flex-col items-center gap-1", |page| {
        let class = format!(
            "relative w-[76px] h-[50px] shrink-0 rounded-lg border-2 {border} {SCREEN} \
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
