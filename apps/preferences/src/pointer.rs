//! “Mouse pointer”, which is in the `appearance` object, too

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::looks::percent;
use crate::parts::{Rows, card, row, slider, swatch, switch, wide_row};

const SIZES: (f64, f64, f64) = (1.0, 4.0, 0.25);

/// Without a color, it is black.
const COLORS: [(&str, &str); 6] = [
    ("", "Black"),
    ("#ffffff", "White"),
    ("#ef4444", "Red"),
    ("#f59e0b", "Orange"),
    ("#22c55e", "Green"),
    ("#3b82f6", "Blue"),
];
const BLACK: &str = "#18181b";

pub fn draw(look: &[Prop], page: &mut Page) {
    let get = |name| get(look, name).unwrap_or_default();
    card("pointer", "Mouse pointer", page, |page| {
        let mut rows = Rows::new("pointer");
        let is_ours = get("pointer-theme") != "system";
        // Those of the system are as they are.
        if is_ours {
            rows.next(page);
            let size = get("pointer-size").parse().unwrap_or(1.0);
            row("pointer-size", "Size", &percent(size), page, |page| {
                slider("pointer-size", SIZES, size, page);
            });
            rows.next(page);
            let chosen = get("pointer-color");
            let name = COLORS.iter().find(|(c, _)| *c == chosen);
            let name = name.map_or(chosen, |(_, name)| name);
            wide_row("pointer-color-r", "Color", name, page, |page| {
                page.view("pointer-colors", "flex flex-row gap-2", |page| {
                    for (i, (color, name)) in COLORS.iter().enumerate() {
                        let fill = if color.is_empty() { BLACK } else { color };
                        let id = format!("pointer-color-{i}");
                        swatch(&id, name, fill, *color == chosen, page, |_| ());
                    }
                });
            });
        }
        rows.next(page);
        let note = "It gets larger if you move it back and forth quickly";
        row("pointer-shake-r", "Shake to find", note, page, |page| {
            switch("pointer-shake", get("pointer-shake") != "off", page);
        });
        rows.next(page);
        let note = "They don't have other sizes and colors";
        let label = "Pointers of the system";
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
                em.patch("text", "pointer-size-note", &[val("content", percent)])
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
