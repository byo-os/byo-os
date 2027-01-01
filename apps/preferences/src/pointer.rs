//! “Mouse Pointer”, which is in the `appearance` object, too

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::looks::percent;
use crate::parts::{card, row, slider, swatch, switch, wide_row};

pub const SIZES: (f64, f64, f64) = (1.0, 4.0, 0.25);

/// Without a color, it is black.
const COLORS: [(&str, &str); 6] = [
    ("", tr_later!("Black")),
    ("#ffffff", tr_later!("White")),
    ("#ef4444", tr_later!("Red")),
    ("#f59e0b", tr_later!("Orange")),
    ("#22c55e", tr_later!("Green")),
    ("#3b82f6", tr_later!("Blue")),
];
const BLACK: &str = "#18181b";

pub fn draw(look: &[Prop], page: &mut Page) {
    let get = |name| get(look, name).unwrap_or_default();
    card("pointer", tr!("Mouse pointer"), page, |page| {
        let is_ours = get("pointer-theme") != "system";
        // Those of the system are as they are.
        if is_ours {
            let size = get("pointer-size").parse().unwrap_or(1.0);
            row("pointer-size", tr!("Size"), &percent(size), page, |page| {
                slider("pointer-size", SIZES, size, page);
            });
            let chosen = get("pointer-color");
            let name = COLORS.iter().find(|(c, _)| *c == chosen);
            let name = name.map_or(chosen, |(_, name)| tr_now!(name));
            wide_row("pointer-color-r", tr!("Color"), name, page, |page| {
                page.view("pointer-colors", "flex flex-row gap-2", |page| {
                    for (i, (color, name)) in COLORS.iter().enumerate() {
                        let fill = if color.is_empty() { BLACK } else { color };
                        let id = format!("pointer-color-{i}");
                        swatch(&id, tr_now!(name), fill, *color == chosen, page, |_| ());
                    }
                });
            });
        }
        let note = tr!("Quickly move the pointer back and forth to make it larger");
        row(
            "pointer-shake-r",
            tr!("Shake to locate"),
            note,
            page,
            |page| {
                switch("pointer-shake", get("pointer-shake") != "off", page);
            },
        );
        let note = tr!("Their size and color can’t be changed");
        let label = tr!("Use system pointers");
        row("pointer-theme-r", label, note, page, |page| {
            switch("pointer-theme", !is_ours, page);
        });
    });
}

/// What to change in the `appearance` object
pub fn event(kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> Option<Prop> {
    let value = get(props, "value").unwrap_or_default();
    let is_checked = get(props, "checked") == Some("true");
    match (kind, id) {
        ("pointerdown", id) => {
            let i: usize = id.strip_prefix("pointer-color-")?.parse().ok()?;
            let (color, _) = COLORS.get(i)?;
            Some(match color.is_empty() {
                true => Prop::remove("pointer-color"),
                false => val("pointer-color", *color),
            })
        }
        ("input", "pointer-size") => {
            let percent = percent(value.parse().unwrap_or(1.0));
            out.batch(|em| {
                em.patch("slider", "pointer-size", &[val("value", value)])?;
                em.patch("form-row", "pointer-size-row", &[val("note", percent)])
            });
            Some(val("pointer-size", value))
        }
        ("change", "pointer-size") => Some(val("pointer-size", value)),
        ("change", "pointer-shake") => {
            Some(val("pointer-shake", if is_checked { "on" } else { "off" }))
        }
        ("change", "pointer-theme") => Some(match is_checked {
            true => val("pointer-theme", "system"),
            false => Prop::remove("pointer-theme"),
        }),
        _ => None,
    }
}
