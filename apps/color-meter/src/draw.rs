//! What the window looks like.

use byo_kit::device;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::{Page, Part, flag_if};

use super::{APP, Meter};
use crate::notation::{self, Color, contrast, readable};
use crate::pixels::{APERTURES, ENLARGED, SIZE};

/// A name, a label and keys for each item of the menu bar. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
pub const MENUS: [(&str, &[Item]); 3] = [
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
            ("copy", "Copy Color as Text", "Ctrl+C"),
            ("copy-picture", "Copy Color as Image", "Ctrl+Alt+C"),
            ("-", "", ""),
            ("clear", "Clear Held Colors", ""),
        ],
    ),
    (
        "Color",
        &[
            ("hold", "Hold Color", "Space"),
            ("colors", "Show Colors", "Ctrl+Shift+C"),
            ("contrast", "Contrast", "Ctrl+K"),
            ("-", "", ""),
            ("lock", "Lock Position", "Ctrl+L"),
            ("lock-x", "Lock X", "Ctrl+Alt+X"),
            ("lock-y", "Lock Y", "Ctrl+Alt+Y"),
            ("-", "", ""),
            ("larger", "Larger Aperture", "Ctrl++"),
            ("smaller", "Smaller Aperture", "Ctrl+-"),
        ],
    ),
];

type Write = fn(Color) -> String;

/// How colors can be written
pub const NOTATIONS: [(&str, &str, Write); 6] = [
    ("hex", "Hex", notation::hex),
    ("rgb", "RGB", notation::rgb),
    ("hsl", "HSL", notation::hsl),
    ("hsb", "HSB", notation::hsb),
    ("cmyk", "CMYK", notation::cmyk),
    ("parts", "0 to 1", notation::parts),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Color Meter"),
        val("app-id", APP),
        val("width", "340"),
        val("height", "400"),
        flag("keep-size"),
        val("min-width", "320"),
        val("min-height", "230"),
        val("max-width", "480"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col skin-window-content rounded-b-concentric overflow-clip",
        ),
        val("events", "keydown,pointerdown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |_| ());
    });
}

pub fn menus(app: &Meter) -> Vec<Part> {
    let menu = |(menu, items): &(&'static str, &[Item])| {
        let id = format!("bar-{}", menu.to_lowercase());
        Part::new("menu-item", id, |id, page| {
            page.put_with("menu-item", id, &[val("label", *menu)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("{id}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    if let Some(is_on) = app.is_on(name) {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !app.can(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    };
    MENUS.iter().map(menu).collect()
}

pub fn body(app: &Meter, magnified: Option<&Image>) -> Vec<Part> {
    let mut parts = vec![now(app, magnified), controls(app), held(app)];
    if app.has_contrast {
        parts.push(contrasts(app));
    }
    parts
}

/// The pixels, and what is in the middle
fn now(app: &Meter, magnified: Option<&Image>) -> Part {
    Part::new("view", "now", |id, page| {
        page.view(id, "w-full flex-row gap-3 p-3 shrink-0", |page| {
            let side = (SIZE * ENLARGED).to_string();
            let mut props = vec![
                val(
                    "class",
                    "shrink-0 rounded-card border border-line bg-control",
                ),
                val("width", &*side),
                val("height", side),
                val("label", "Area around the pointer"),
            ];
            props.extend(magnified.map(|image| image.prop("background-image")));
            page.put("view", "magnified", &props);
            let class = "flex-1 min-w-0 flex-col gap-1.5";
            page.view("about", class, |page| {
                let mut props = vec![val(
                    "class",
                    "w-full flex-1 min-h-0 rounded-card border border-line",
                )];
                props.extend(app.color.map(|c| val("background-color", notation::hex(c))));
                page.put("view", "color", &props);
                let text = app.color.map_or_else(|| "–".to_owned(), |c| app.write(c));
                let class = "text-sm text-fg font-mono w-full truncate";
                page.text("value", &text, class);
                page.text(
                    "place",
                    &app.about(),
                    "text-xs text-fg-muted w-full truncate",
                );
                page.view("buttons", "w-full flex-row gap-1.5 pt-0.5", |page| {
                    let label = if app.copied { "Copied" } else { "Copy" };
                    for (name, label) in [("copy", label), ("hold", "Hold")] {
                        let mut props = vec![val("label", label), val("class", "flex-1")];
                        flag_if(&mut props, "disabled", app.color.is_none());
                        page.put("button", &format!("do-{name}"), &props);
                    }
                });
            });
        });
    })
}

fn controls(app: &Meter) -> Part {
    Part::new("view", "controls", |id, page| {
        let class =
            "w-full flex-row items-center gap-2 px-3 pb-3 shrink-0 border-b border-line-faint";
        page.view(id, class, |page| {
            let options = APERTURES.map(|n| match n {
                1 => "1=1 pixel\n".to_owned(),
                n => format!("{n}={n} × {n} pixels\n"),
            });
            let props = [
                val("options", options.concat()),
                val("value", app.aperture.to_string()),
                val("label", "Aperture"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", "aperture", &props);
            let options = NOTATIONS.map(|(name, label, _)| format!("{name}={label}\n"));
            let props = [
                val("options", options.concat()),
                val("value", &*app.notation),
                val("label", "Format"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("select", "notation", &props);
            let props = [
                val("label", "Colors"),
                val("tooltip", "Show Colors"),
                val("class", "shrink-0"),
            ];
            page.put("button", "do-colors", &props);
        });
    })
}

/// The colors that were held, the last one first
fn held(app: &Meter) -> Part {
    Part::new("scroll-view", "held", |id, page| {
        let class = [val("class", "w-full flex-1 min-h-0")];
        page.put_with("scroll-view", id, &class, |page| {
            page.view("held-all", "w-full flex-col p-1.5", |page| {
                if app.held.is_empty() {
                    let class = "text-sm text-fg-muted text-center w-full p-4";
                    let text = match device::is_phone("w") {
                        true => "Choose Hold to keep a color",
                        false => "Press Space to hold a color",
                    };
                    page.text("held-none", text, class);
                }
                for held in app.held.iter().rev() {
                    let n = held.number;
                    let class =
                        "w-full h-8 phone:h-11 px-1.5 flex-row items-center gap-2.5 shrink-0";
                    page.view(&format!("held-{n}"), class, |page| {
                        let props = [
                            val("class", "w-9 h-5 shrink-0 rounded-sm border border-line"),
                            val("background-color", notation::hex(held.color)),
                        ];
                        page.put("view", &format!("held-color{n}"), &props);
                        let class = "flex-1 min-w-0 truncate text-sm text-fg font-mono";
                        page.text(&format!("held-text{n}"), &app.write(held.color), class);
                        for (name, label, about) in
                            [("copy", "Copy", "Copy Color"), ("drop", "×", "Remove")]
                        {
                            let props = [
                                val("label", label),
                                val("tooltip", about),
                                val("size", "sm"),
                                val("variant", "ghost"),
                            ];
                            page.put("button", &format!("{name}-{n}"), &props);
                        }
                    });
                }
            });
        });
    })
}

/// How well one can read one of them on another
fn contrasts(app: &Meter) -> Part {
    Part::new("view", "contrast", |id, page| {
        let class = "w-full flex-col gap-2 p-3 shrink-0 border-t border-line-faint";
        page.view(id, class, |page| {
            let Some((text, below)) = app.pair() else {
                let class = "text-sm text-fg-muted w-full";
                page.text("contrast-none", "Hold two colors to compare their contrast", class);
                return;
            };
            let options: String = app.held.iter().rev().fold(String::new(), |all, held| {
                format!("{all}{}={}\n", held.number, app.write(held.color))
            });
            page.view("pair", "w-full flex-row items-center gap-2", |page| {
                for (name, label, held) in [("text", "Text", text), ("below", "Background", below)] {
                    let props = [
                        val("options", &*options),
                        val("value", held.number.to_string()),
                        val("label", label),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("select", &format!("pair-{name}"), &props);
                }
                let props = [val("label", "⇄"), val("tooltip", "Swap Colors")];
                page.put("button", "do-swap", &props);
            });
            let contrast = contrast(text.color, below.color);
            page.view("sample-row", "w-full flex-row items-center gap-3", |page| {
                let props = [
                    val(
                        "class",
                        "w-20 h-8 shrink-0 items-center justify-center rounded-card border border-line-faint",
                    ),
                    val("background-color", notation::hex(below.color)),
                ];
                page.put_with("view", "sample", &props, |page| {
                    let class =
                        format!("text-sm font-semibold text-[{}]", notation::hex(text.color));
                    page.text("sample-text", "Text", &class);
                });
                let about = format!("{contrast:.1} : 1");
                page.text("sample-contrast", &about, "shrink-0 text-sm text-fg");
                let class = "flex-1 min-w-0 truncate text-sm text-fg-muted";
                page.text("sample-means", readable(contrast), class);
            });
        });
    })
}
