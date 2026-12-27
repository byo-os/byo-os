//! “Dock and Menu Bar”, which `byo-launcher` and `byo-panel` draw

use byo::Prop;
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::parts::{card, mark, picture, row, select, switch, wide_row};
use crate::settings::Settings;

/// The sides, what they are called, where that is in a small screen, and how large the dock is there
const SIDES: [(&str, &str, &str, &str); 4] = [
    ("left", "Left", "items-center justify-start", "w-[5px] h-6"),
    (
        "bottom",
        "Bottom",
        "items-end justify-center",
        "w-9 h-[5px]",
    ),
    ("right", "Right", "items-center justify-end", "w-[5px] h-6"),
    // Not for the dock
    (
        "top",
        "Top",
        "items-start justify-center pt-[7px]",
        "w-9 h-[5px]",
    ),
];

/// The choice that leaves it to the theme, where the setting is empty
const THEME: &str = "theme";

/// `look` has the props of the `appearance`, as the theme decides if nobody has chosen.
pub fn draw(look: &[Prop], settings: &Settings, page: &mut Page) {
    let style = settings.get("dock-style");
    let shown = match style {
        "auto" => get(look, "dock-look").unwrap_or_default(),
        style => style,
    };
    let (is_taskbar, has_icons) = (shown == "taskbar", shown == "icons");
    let position = match settings.get("dock-position") {
        "auto" => get(look, "dock-side").unwrap_or("bottom"),
        position => position,
    };
    card("dock", "Dock", page, |page| {
        row("dock-style-r", "Style", "", page, |page| {
            let options = "auto=Based on theme\ndock=Dock\ntaskbar=Taskbar\nicons=Icons on desktop";
            select("opt-dock-style", options, style, page);
        });
        wide_row("dock-position-r", "Position", "", page, |page| {
            page.view("dock-sides", "flex flex-row flex-wrap gap-3 pt-1", |page| {
                let sides = SIDES
                    .iter()
                    .filter(|(side, ..)| is_taskbar || has_icons || *side != "top");
                for (side, label, place, size) in sides.copied() {
                    let is_chosen = position == side;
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
        // They are always there, and never in front of anything.
        if has_icons {
            return;
        }
        let (hides, note) = match is_taskbar {
            true => (
                "Automatically hide the taskbar",
                "To show the taskbar, move the pointer to its edge of the screen",
            ),
            false => (
                "Automatically hide the dock",
                "To show the dock, move the pointer to its edge of the screen",
            ),
        };
        row("dock-autohide-r", hides, note, page, |page| {
            switch("opt-dock-autohide", settings.is("dock-autohide"), page);
        });
        if is_taskbar {
            draw_taskbar(settings, page);
        } else {
            let label = "Minimize windows into app icon";
            row("dock-minimize-r", label, "", page, |page| {
                let is_on = settings.is("dock-minimize-into-app");
                switch("opt-dock-minimize-into-app", is_on, page);
            });
            row("dock-background-r", "Show background", "", page, |page| {
                let is_on = settings.is("dock-background");
                switch("opt-dock-background", is_on, page);
            });
        }
        let label = "Show window previews";
        let note = "To see an app’s windows, hold the pointer over it";
        row("dock-previews-r", label, note, page, |page| {
            switch("opt-dock-previews", settings.is("dock-previews"), page);
        });
    });
    card("bar", "Menu bar", page, |page| {
        row("bar-menus-r", "App menus", "", page, |page| {
            let options =
                "theme=Based on theme\nglobal=Top of screen\nwindow=In windows\nvertical=Floating";
            let place = match settings.get("appearance-menu-bar") {
                "" => THEME,
                place => place,
            };
            select("bar-menus", options, place, page);
        });
        let label = "Show app menus as a button";
        row("bar-menus-style-r", label, "", page, |page| {
            let is_on = get(look, "menu-bar-style") == Some("button");
            switch("bar-menus-style", is_on, page);
        });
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
        draw_week(note, settings, page);
    });
}

/// On a phone, this is on the page “Date and Time”, as it has no menu bar.
pub fn draw_week(note: &str, settings: &Settings, page: &mut Page) {
    row("bar-week-r", "First day of the week", note, page, |page| {
        let options = "auto=Automatic\nmonday=Monday\nsunday=Sunday";
        let day = settings.get("calendar-week-starts-on");
        select("opt-calendar-week-starts-on", options, day, page);
    });
}

/// What a dock doesn't have
fn draw_taskbar(settings: &Settings, page: &mut Page) {
    row("dock-group-r", "Group windows by app", "", page, |page| {
        let options = "auto=When the taskbar is full\nalways=Always\nnever=Never";
        let group = settings.get("dock-taskbar-group");
        select("opt-dock-taskbar-group", options, group, page);
    });
    let label = "Show apps kept in the taskbar";
    row("dock-pinned-r", label, "", page, |page| {
        let is_on = settings.is("dock-taskbar-pinned");
        switch("opt-dock-taskbar-pinned", is_on, page);
    });
}

/// What the settings that aren't the same words as here are set to: the switches, and what is up to the theme.
/// Returns whether it was one of them.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    if kind != "change" {
        return false;
    }
    let is_on = get(props, "checked") == Some("true");
    match id {
        "bar-logo" => settings.set("panel-logo", if is_on { "color" } else { "" }, out),
        "bar-menus" => {
            let place = get(props, "value").filter(|place| *place != THEME);
            settings.set("appearance-menu-bar", place.unwrap_or_default(), out);
        }
        "bar-menus-style" => {
            let style = if is_on { "button" } else { "titles" };
            settings.set("appearance-menu-bar-style", style, out);
        }
        _ => return false,
    }
    true
}
