//! “Dock and Menu Bar”, which `byo-launcher` and `byo-panel` draw

use byo::Prop;
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::parts::{card, mark, picture, row, select, switch, wide_row};
use crate::settings::Settings;

/// The sides, what they are called, where that is in a small screen, and how large the dock is there
const SIDES: [(&str, &str, &str, &str); 3] = [
    ("left", "Left", "items-center justify-start", "w-[5px] h-6"),
    (
        "bottom",
        "Bottom",
        "items-end justify-center",
        "w-9 h-[5px]",
    ),
    ("right", "Right", "items-center justify-end", "w-[5px] h-6"),
];

pub fn draw(settings: &Settings, page: &mut Page) {
    card("dock", "Dock", page, |page| {
        wide_row("dock-position-r", "Position", "", page, |page| {
            page.view("dock-sides", "flex flex-row flex-wrap gap-3 pt-1", |page| {
                for (side, label, place, size) in SIDES {
                    let is_chosen = settings.get("dock-position") == side;
                    let id = format!("pick-dock-position-{side}");
                    let class = format!("{place} p-[3px]");
                    picture(&id, label, &class, is_chosen, page, |page| {
                        let class = "absolute left-0 top-0 w-full h-[4px] bg-fg-muted/50";
                        page.view(&format!("{id}-bar"), class, |_| ());
                        let class = format!("{size} rounded-full {}", mark(is_chosen));
                        page.view(&format!("{id}-dock"), &class, |_| ());
                    });
                }
            });
        });
        let note = "To show the dock, move the pointer to its edge of the screen";
        row(
            "dock-autohide-r",
            "Automatically hide the dock",
            note,
            page,
            |page| {
                switch("opt-dock-autohide", settings.is("dock-autohide"), page);
            },
        );
        let label = "Minimize windows into app icon";
        row("dock-minimize-r", label, "", page, |page| {
            let is_on = settings.is("dock-minimize-into-app");
            switch("opt-dock-minimize-into-app", is_on, page);
        });
        row("dock-background-r", "Show background", "", page, |page| {
            let is_on = settings.is("dock-background");
            switch("opt-dock-background", is_on, page);
        });
    });
    card("bar", "Menu bar", page, |page| {
        let hide = settings.get("panel-hide");
        let note = match hide {
            "never" => "",
            _ => "To show the menu bar, move the pointer to the top of the screen",
        };
        row(
            "bar-hide-r",
            "Automatically hide the menu bar",
            note,
            page,
            |page| {
                let options = "fullscreen=In full screen\nalways=Always\nnever=Never";
                select("opt-panel-hide", options, hide, page);
            },
        );
        row("bar-logo-r", "Show logo in color", "", page, |page| {
            switch("bar-logo", settings.get("panel-logo") == "color", page);
        });
        let note = "Used in Calendar and in the calendar of the menu bar";
        row("bar-week-r", "First day of the week", note, page, |page| {
            let options = "auto=Automatic\nmonday=Monday\nsunday=Sunday";
            let day = settings.get("calendar-week-starts-on");
            select("opt-calendar-week-starts-on", options, day, page);
        });
    });
}

/// The switch for the logo, as the setting is a word. Returns whether it was that.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    if (kind, id) != ("change", "bar-logo") {
        return false;
    }
    let is_on = get(props, "checked") == Some("true");
    settings.set("panel-logo", if is_on { "color" } else { "" }, out);
    true
}
