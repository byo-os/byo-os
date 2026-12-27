//! “Windows”: their buttons, and what the corners of the screen do. `byo-windows` reads that.

use byo_kit::page::Page;

use crate::parts::{card, mark, picture, plain_row, row, screen, select, select_as_wide, wide_row};
use crate::settings::Settings;

const ACTIONS: &str = "none=Nothing\nwindows=All windows\napp-windows=App windows\ndesktop=Desktop";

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

pub fn draw(settings: &Settings, page: &mut Page) {
    card("frames", "Windows", page, |page| {
        wide_row("window-buttons-r", "Buttons", "", page, |page| {
            page.view(
                "window-sides",
                "flex flex-row flex-wrap gap-3 pt-1",
                |page| {
                    let sides = [
                        ("left", "Left", "justify-start"),
                        ("right", "Right", "justify-end"),
                    ];
                    for (side, label, place) in sides {
                        let is_chosen = settings.get("windows-buttons") == side;
                        let id = format!("pick-windows-buttons-{side}");
                        picture(&id, label, "p-1.5", is_chosen, page, |page| {
                            window(&id, place, mark(is_chosen), page);
                        });
                    }
                },
            );
        });
        let note = "To move them with a finger";
        row("window-handle-r", "Bar at the bottom", note, page, |page| {
            let options = "auto=With touch\nalways=Always\nnever=Never";
            let handle = settings.get("windows-handle");
            select("opt-windows-handle", options, handle, page);
        });
    });
    card("corners", "Corners of the screen", page, |page| {
        plain_row("corners-r-row", page, |page| {
            page.view("corners-all", "w-full flex flex-col gap-2", |page| {
                let text = "What the pointer does when it gets there";
                page.text("corners-r-label", text, "text-xs skin-form-note");
                draw_corners(settings, page);
            });
        });
    });
}

/// A window with its three buttons at one side
fn window(id: &str, place: &str, color: &str, page: &mut Page) {
    let class = "w-full h-full rounded border border-line bg-surface flex flex-col overflow-clip";
    page.view(&format!("{id}-window"), class, |page| {
        let class = format!(
            "w-full h-[10px] shrink-0 bg-titlebar flex flex-row items-center gap-[2px] px-1 {place}"
        );
        page.view(&format!("{id}-title"), &class, |page| {
            for i in 0..3 {
                let class = format!("w-1 h-1 rounded-full {color}");
                page.view(&format!("{id}-dot{i}"), &class, |_| ());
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
                    select_as_wide(&format!("opt-{name}"), ACTIONS, value, width, page);
                }
            });
        }
    });
}
