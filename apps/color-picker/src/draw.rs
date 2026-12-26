//! What the window looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};

use super::{APP, Colors};
use crate::notation::{self, Color, contrast, readable};

/// A name, a label and keys for each item of the menu bar. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
pub const MENUS: [(&str, &[Item]); 2] = [
    (
        "File",
        &[
            ("share", "Share…", ""),
            ("-", "", ""),
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("hex", "Copy", "Ctrl+C"),
            ("-", "", ""),
            ("rgb", "Copy as RGB", "Ctrl+Shift+C"),
            ("hsl", "Copy as HSL", "Ctrl+Alt+C"),
            ("hsb", "Copy as HSB", ""),
            ("cmyk", "Copy as CMYK", ""),
            ("parts", "Copy as numbers from 0 to 1", ""),
        ],
    ),
];

type Write = fn(Color) -> String;

/// How the color can be copied
pub const NOTATIONS: [(&str, &str, Write); 6] = [
    ("hex", "Hex", notation::hex),
    ("rgb", "RGB", notation::rgb),
    ("hsl", "HSL", notation::hsl),
    ("hsb", "HSB", notation::hsb),
    ("cmyk", "CMYK", notation::cmyk),
    ("parts", "0 to 1", notation::parts),
];

pub fn window(app: &Colors, page: &mut Page) {
    let window = [
        val("title", "Color Picker"),
        val("app-id", APP),
        val("width", "700"),
        val("height", "620"),
        val("min-width", "330"),
        val("min-height", "400"),
    ];
    let body = [
        val(
            "class",
            "@container w-full h-full flex flex-col overflow-y-scroll bg-surface rounded-b-concentric",
        ),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full flex-col @xl:flex-row items-center @xl:items-start gap-6 p-5 shrink-0";
            page.view("columns", class, |page| {
                let color = [val("value", notation::hex(app.color)), flag("alpha")];
                page.put("color-picker", "color", &color);
                page.view("side", "flex-1 min-w-[260px] flex-col gap-5", |_| ());
            });
        });
    });
    page.put_with("menu", "bar", &[val("window", "w")], |page| {
        for (menu, items) in MENUS {
            let id = format!("bar-{}", menu.to_lowercase());
            page.put_with("menu-item", &id, &[val("label", menu)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("{id}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        }
    });
}

pub fn side(app: &Colors) -> Vec<Part> {
    let color = app.color;
    let notations = Part::new("view", "notations", |id, page| {
        page.view(id, "w-full flex-col gap-2", |page| {
            for (name, label, write) in NOTATIONS {
                page.view(
                    &format!("row-{name}"),
                    "w-full flex-row items-center gap-3",
                    |page| {
                        let class = "w-12 shrink-0 text-sm text-fg-muted";
                        page.text(&format!("label-{name}"), label, class);
                        let class = "flex-1 min-w-0 truncate text-xs text-fg font-mono";
                        page.text(&format!("value-{name}"), &write(color), class);
                        let label = match app.copied == Some(name) {
                            true => "Copied",
                            false => "Copy",
                        };
                        let props = [val("label", label), val("size", "sm")];
                        page.put("button", &format!("copy-{name}"), &props);
                    },
                );
            }
        });
    });
    // Text is only readable or not on something that one can't see through.
    let solid = [color[0], color[1], color[2], 255];
    let hex = notation::hex(solid);
    let samples = Part::new("view", "samples", |id, page| {
        page.view(id, "w-full flex-col gap-2", |page| {
            page.text("samples-title", "Contrast", "text-sm font-semibold text-fg");
            let samples = [
                ("on-white", &*hex, "#ffffff", [255; 4]),
                ("on-black", &*hex, "#000000", [0, 0, 0, 255]),
                ("white-on", "#ffffff", &*hex, [255; 4]),
                ("black-on", "#000000", &*hex, [0, 0, 0, 255]),
            ];
            for (name, text, below, other) in samples {
                let contrast = contrast(solid, other);
                page.view(&format!("{name}-row"), "w-full flex-row items-center gap-3", |page| {
                    let class = "w-20 h-8 shrink-0 items-center justify-center rounded-lg border border-line-faint";
                    let props = [val("class", class), val("background-color", below)];
                    page.put_with("view", name, &props, |page| {
                        let class = format!("text-sm font-semibold text-[{text}]");
                        page.text(&format!("{name}-text"), "Text", &class);
                    });
                    let about = format!("{contrast:.1} : 1");
                    let class = "w-16 shrink-0 text-sm text-fg";
                    page.text(&format!("{name}-contrast"), &about, class);
                    let class = "flex-1 min-w-0 text-sm text-fg-muted";
                    page.text(&format!("{name}-means"), readable(contrast), class);
                });
            }
        });
    });
    vec![notations, samples]
}
