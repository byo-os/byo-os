//! “Dock and Menu Bar”, which `byo-launcher` and `byo-panel` draw

use byo::Prop;
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::matching::{self, DOCK_LOOK, DOCK_SIDE, LAUNCHER_LOOK};
use crate::parts::{card, mark, picture, row, select, switch, wide_row};
use crate::settings::Settings;

/// The sides, what they are called, where that is in a small screen, and how large the dock is there
const SIDES: [(&str, &str, &str, &str); 4] = [
    (
        "left",
        tr_later!("Left"),
        "items-center justify-start",
        "w-[5px] h-6",
    ),
    (
        "bottom",
        tr_later!("Bottom"),
        "items-end justify-center",
        "w-9 h-[5px]",
    ),
    (
        "right",
        tr_later!("Right"),
        "items-center justify-end",
        "w-[5px] h-6",
    ),
    // Not for the dock
    (
        "top",
        tr_later!("Top"),
        "items-start justify-center pt-[7px]",
        "w-9 h-[5px]",
    ),
];

/// `theme` is the one that is on, if any. It decides if nobody has chosen.
pub fn draw(theme: Option<&[Prop]>, settings: &Settings, page: &mut Page) {
    let effective = |key| matching::effective(key, theme, settings);
    let style = effective(DOCK_LOOK);
    let (is_taskbar, has_icons) = (style == "taskbar", style == "icons");
    let position = effective(DOCK_SIDE);
    card("dock", tr!("Dock"), page, |page| {
        row("dock-style-r", tr!("Style"), "", page, |page| {
            let options = &options(&[
                ("dock", tr!("Dock")),
                ("taskbar", tr!("Taskbar")),
                ("icons", tr!("Icons on desktop")),
            ]);
            select("opt-dock-style", options, style, page);
        });
        wide_row("dock-position-r", tr!("Position"), "", page, |page| {
            page.view("dock-sides", "flex flex-row flex-wrap gap-3 pt-1", |page| {
                let sides = SIDES
                    .iter()
                    .filter(|(side, ..)| is_taskbar || has_icons || *side != "top");
                for (side, label, place, size) in sides.copied() {
                    let label = tr_now!(label);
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
                tr!("Automatically hide the taskbar"),
                tr!("To show the taskbar, move the pointer to its edge of the screen"),
            ),
            false => (
                tr!("Automatically hide the dock"),
                tr!("To show the dock, move the pointer to its edge of the screen"),
            ),
        };
        row("dock-autohide-r", hides, note, page, |page| {
            switch("opt-dock-autohide", settings.is("dock-autohide"), page);
        });
        if is_taskbar {
            draw_taskbar(settings, page);
        } else {
            let label = tr!("Minimize windows into app icon");
            row("dock-minimize-r", label, "", page, |page| {
                let is_on = settings.is("dock-minimize-into-app");
                switch("opt-dock-minimize-into-app", is_on, page);
            });
            row(
                "dock-background-r",
                tr!("Show background"),
                "",
                page,
                |page| {
                    let is_on = settings.is("dock-background");
                    switch("opt-dock-background", is_on, page);
                },
            );
        }
        let label = tr!("Show window previews");
        let note = tr!("To see an app’s windows, hold the pointer over it");
        row("dock-previews-r", label, note, page, |page| {
            switch("opt-dock-previews", settings.is("dock-previews"), page);
        });
    });
    draw_launcher(effective(LAUNCHER_LOOK), settings, page);
    card("bar", tr!("Menu bar"), page, |page| {
        row("bar-menus-r", tr!("App menus"), "", page, |page| {
            let options = &options(&[
                ("global", tr!("Top of screen")),
                // Translators: Where the menu bar of apps is
                ("window", tr!("In windows")),
                ("vertical", trc!("menu", "Floating")),
            ]);
            select("bar-menus", options, effective("menu-bar"), page);
        });
        let label = tr!("Show app menus as a button");
        row("bar-menus-style-r", label, "", page, |page| {
            let is_on = effective("menu-bar-style") == "button";
            switch("bar-menus-style", is_on, page);
        });
        let hide = settings.get("panel-hide");
        let note = match hide {
            "never" => "",
            _ => tr!("To show the menu bar, move the pointer to the top of the screen"),
        };
        row(
            "bar-hide-r",
            tr!("Automatically hide the menu bar"),
            note,
            page,
            |page| {
                let options = &options(&[
                    ("fullscreen", tr!("In full screen")),
                    ("always", tr!("Always")),
                    ("never", tr!("Never")),
                ]);
                select("opt-panel-hide", options, hide, page);
            },
        );
        row("bar-logo-r", tr!("Show logo in color"), "", page, |page| {
            switch("bar-logo", settings.get("panel-logo") == "color", page);
        });
        let note = tr!("Used in Calendar and in the calendar of the menu bar");
        draw_week(note, settings, page);
    });
}

/// The menu with all apps, with a small picture of each style
fn draw_launcher(style: &str, settings: &Settings, page: &mut Page) {
    // What it is called, where it is on the screen, and the parts of it
    const STYLES: [(&str, &str, &str, &[&str]); 4] = [
        (
            "menu",
            tr_later!("Menu"),
            "items-end justify-center pb-[4px]",
            &["w-[8px] h-6", "w-[28px] h-6"],
        ),
        (
            "list",
            tr_later!("List"),
            "items-end justify-start pl-[3px] pb-[4px]",
            &["w-[16px] h-7"],
        ),
        (
            "two-columns",
            tr_later!("Two Columns"),
            "items-end justify-start pl-[3px] pb-[4px]",
            &["w-[17px] h-7", "w-[11px] h-7"],
        ),
        (
            "full-screen",
            tr_later!("Full Screen"),
            "items-center justify-center",
            &["w-[64px] h-[38px]"],
        ),
    ];
    card("launcher", tr!("All Apps"), page, |page| {
        wide_row("launcher-style-r", tr!("Style"), "", page, |page| {
            let class = "flex flex-row flex-wrap gap-3 pt-1";
            page.view("launcher-styles", class, |page| {
                for (name, label, place, parts) in STYLES {
                    let label = tr_now!(label);
                    let is_chosen = style == name;
                    let id = format!("pick-launcher-style-{name}");
                    let class = format!("{place} gap-[2px]");
                    picture(&id, label, &class, is_chosen, page, |page| {
                        for (i, size) in parts.iter().enumerate() {
                            let class = format!("{size} rounded-[2px] {}", mark(is_chosen));
                            page.view(&format!("{id}-{i}"), &class, |_| ());
                        }
                    });
                }
            });
        });
        let label = tr!("Show pinned apps on the desktop");
        let note = tr!("Files on the desktop are hidden");
        row("launcher-desktop-r", label, note, page, |page| {
            let is_on = settings.is("launcher-on-desktop");
            switch("opt-launcher-on-desktop", is_on, page);
        });
        row("launcher-reset-r", tr!("Pinned apps"), "", page, |page| {
            // Translators: A button that goes back to the defaults
            let mut props = vec![val("label", tr!("Reset")), val("size", "sm")];
            let is_usual = settings.get("launcher-pinned").is_empty();
            flag_if(&mut props, "disabled", is_usual);
            page.put("button", "launcher-reset", &props);
        });
    });
}

/// On a phone, this is on the page “Date and Time”, as it has no menu bar.
pub fn draw_week(note: &str, settings: &Settings, page: &mut Page) {
    row(
        "bar-week-r",
        tr!("First day of the week"),
        note,
        page,
        |page| {
            let options = &options(&[
                ("auto", tr!("Automatic")),
                ("monday", tr!("Monday")),
                ("sunday", tr!("Sunday")),
            ]);
            let day = settings.get("calendar-week-starts-on");
            select("opt-calendar-week-starts-on", options, day, page);
        },
    );
}

/// What a dock doesn't have
fn draw_taskbar(settings: &Settings, page: &mut Page) {
    row(
        "dock-group-r",
        tr!("Group windows by app"),
        "",
        page,
        |page| {
            let options = &options(&[
                ("auto", tr!("When the taskbar is full")),
                ("always", tr!("Always")),
                ("never", tr!("Never")),
            ]);
            let group = settings.get("dock-taskbar-group");
            select("opt-dock-taskbar-group", options, group, page);
        },
    );
    let label = tr!("Show apps kept in the taskbar");
    row("dock-pinned-r", label, "", page, |page| {
        let is_on = settings.is("dock-taskbar-pinned");
        switch("opt-dock-taskbar-pinned", is_on, page);
    });
}

/// What the settings that aren't the same words as here are set to: the switches, the place of the menus, and what is pinned.
/// Returns whether it was one of them.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    if (kind, id) == ("press", "launcher-reset") {
        // It can be undone, as everything here.
        settings.unset("launcher-pinned", out);
        return true;
    }
    if kind != "change" {
        return false;
    }
    let is_on = get(props, "checked") == Some("true");
    match id {
        "bar-logo" => settings.set("panel-logo", if is_on { "color" } else { "" }, out),
        "bar-menus" => {
            let place = get(props, "value").unwrap_or_default();
            settings.set("appearance-menu-bar", place, out);
        }
        "bar-menus-style" => {
            let style = if is_on { "button" } else { "titles" };
            settings.set("appearance-menu-bar-style", style, out);
        }
        _ => return false,
    }
    true
}
