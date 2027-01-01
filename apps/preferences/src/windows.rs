//! “Windows”: their buttons, and what the corners of the screen do, which `byo-windows` reads. The shelf is
//! here, too, for `byo-shelf`.

use byo::Prop;
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::{tr, tr_later, tr_now};

use crate::matching::{self, BUTTONS, SIDES};
use crate::parts::{
    card, card_with_note, later, mark, picture, plain_row, row, screen, select, select_as_wide,
    wide_row,
};
use crate::settings::Settings;

const ACTIONS: [(&str, &str); 8] = [
    ("none", tr_later!("None")),
    ("-", ""),
    ("windows", tr_later!("All windows")),
    ("app-windows", tr_later!("App windows")),
    ("desktop", tr_later!("Show desktop")),
    ("-", ""),
    ("screensaver", tr_later!("Start screen saver")),
    ("display-off", tr_later!("Turn display off")),
];

/// The corners at the top and bottom: their names, and what a mark there looks like
const CORNERS: [[(&str, &str); 2]; 2] = [
    [
        ("top-left", "left-0 top-0 rounded-br-2xl"),
        ("top-right", "right-0 top-0 rounded-bl-2xl"),
    ],
    [
        ("bottom-left", "left-0 bottom-0 rounded-tr-2xl"),
        ("bottom-right", "right-0 bottom-0 rounded-tl-2xl"),
    ],
];

/// Returns what to change in the `appearance` object.
pub fn event(kind: &str, id: &str, settings: &mut Settings, out: &SharedOut) -> Option<Prop> {
    let name = id.strip_prefix("window-side-")?;
    let (side, _) = SIDES.iter().find(|(side, _)| *side == name)?;
    if kind != "pointerdown" {
        return None;
    }
    // GTK and others read this one.
    if matches!(*side, "left" | "right") {
        settings.set("windows-buttons", side, out);
    }
    Some(val(BUTTONS, *side))
}

/// `theme` is the one that is on, if any.
pub fn draw(theme: Option<&[Prop]>, settings: &Settings, page: &mut Page) {
    card("frames", "", page, |page| {
        wide_row(
            "window-buttons-r",
            tr!("Button position"),
            "",
            page,
            |page| {
                page.view(
                    "window-sides",
                    "flex flex-row flex-wrap gap-3 pt-1",
                    |page| {
                        let chosen = matching::effective(BUTTONS, theme, settings);
                        let wanted = matching::recommended(BUTTONS, theme);
                        for (side, label) in SIDES {
                            let is_chosen = chosen == side;
                            // The others only fit to some themes.
                            let is_plain = matches!(side, "left" | "right")
                                || (side == "split" && theme.is_some());
                            if !is_plain && !is_chosen && wanted != side {
                                continue;
                            }
                            let id = format!("window-side-{side}");
                            picture(&id, tr_now!(label), "p-1.5", is_chosen, page, |page| {
                                window(&id, side, mark(is_chosen), page);
                            });
                        }
                    },
                );
            },
        );
        let note =
            tr!("In full screen, swipe it up to show all windows, or sideways to switch spaces");
        row("window-handle-r", tr!("Gesture bar"), note, page, |page| {
            let options = &options(&[
                ("auto", tr!("On touchscreens")),
                ("always", tr!("Always")),
                ("never", tr!("Never")),
            ]);
            let handle = settings.get("windows-handle");
            select("opt-windows-handle", options, handle, page);
        });
    });
    let note = tr!("What happens when you move the pointer to a corner of the screen");
    card_with_note("corners", tr!("Hot corners"), note, page, |page| {
        plain_row("corners-r-row", page, |page| {
            page.view("corners-all", "w-full flex flex-col", |page| {
                draw_corners(settings, page);
            });
        });
    });
    let note = tr!("Drop something on the shelf to hold it there, and drag it on later");
    // Translators: A small panel that holds files while they are dragged from one place to another
    card_with_note("shelf", tr!("Shelf"), note, page, |page| {
        let note = tr!("At the edge, or when you shake what you’re dragging");
        row("shelf-show-r", tr!("Show the shelf"), note, page, |page| {
            let options = &options(&[
                ("edge", tr!("When dragging to the edge")),
                ("always", tr!("Whenever you drag")),
                ("never", tr!("Never")),
            ]);
            let shows = settings.get("shelf-show");
            select("opt-shelf-show", options, shows, page);
        });
        row("shelf-side-r", tr!("Position"), "", page, |page| {
            let options = &options(&[
                ("auto", tr!("Automatic")),
                ("left", tr!("Left")),
                ("right", tr!("Right")),
            ]);
            let side = settings.get("shelf-side");
            select("opt-shelf-side", options, side, page);
        });
    });
}

/// A window with its three buttons at one side, or the first one at the other. Some have only one or two.
fn window(id: &str, side: &str, color: &str, page: &mut Page) {
    let place = if side == "right" { "justify-end" } else { "" };
    let count = match side {
        "menu-only" => 1,
        "split-minimize" | "split-zoom" => 2,
        _ => 3,
    };
    let class = "w-full h-full rounded border border-line bg-surface flex flex-col overflow-clip";
    page.view(&format!("{id}-window"), class, |page| {
        let class = format!(
            "w-full h-[10px] shrink-0 bg-titlebar flex flex-row items-center gap-[2px] px-1 {place}"
        );
        page.view(&format!("{id}-title"), &class, |page| {
            for i in 0..count {
                let class = format!("w-1 h-1 rounded-full {color}");
                page.view(&format!("{id}-dot{i}"), &class, |_| ());
                if (side.starts_with("split") || side == "menu") && i == 0 {
                    page.view(&format!("{id}-space"), "flex-1", |_| ());
                }
            }
        });
    });
}

fn draw_corners(settings: &Settings, page: &mut Page) {
    screen("corners-screen", page, |page| {
        for (i, side) in CORNERS.iter().enumerate() {
            for (corner, class) in side {
                let is_used = settings.get(&format!("windows-corner-{corner}")) != "none";
                if is_used {
                    let class = format!("absolute w-10 h-10 bg-accent pointer-events-none {class}");
                    page.view(&format!("corner-{corner}-mark"), &class, |_| ());
                }
            }
            let class = "w-full flex flex-row justify-between";
            page.view(&format!("corners-{i}"), class, |page| {
                for (corner, _) in side {
                    let name = format!("windows-corner-{corner}");
                    let value = settings.get(&name);
                    // Two have to fit next to each other.
                    let width = "w-[110px] @md:w-[160px]";
                    select_as_wide(&format!("opt-{name}"), &later(&ACTIONS), value, width, page);
                }
            });
        }
    });
}
