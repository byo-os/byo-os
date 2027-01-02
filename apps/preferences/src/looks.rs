//! “Appearance”: what everything looks like. It is in the `appearance` object of `byo-settings`.

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, options, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_later, tr_now};

use crate::devices;
use crate::matching::{self, APP_ACCENTS, ICON_SHAPE, SYMBOLS};
use crate::parts::{
    card, later, ring, row, select, slider, slider_with_mark, stacked_row, swatch, switch, wide_row,
};
use crate::settings::Settings;
use crate::themes::{Themes, accents};

/// Close to those of others, so that apps that only know a few find the right one. The first isn't a color: things keep their own.
const ACCENTS: [(&str, &str); 9] = [
    ("multicolor", tr_later!("Multicolor")),
    ("#3b82f6", tr_later!("Blue")),
    ("#8b5cf6", tr_later!("Purple")),
    ("#ec4899", tr_later!("Pink")),
    ("#ef4444", tr_later!("Red")),
    ("#f97316", tr_later!("Orange")),
    ("#eab308", tr_later!("Yellow")),
    ("#22c55e", tr_later!("Green")),
    ("#71717a", tr_later!("Gray")),
];

/// How large text can be
const SCALES: (f64, f64, f64) = (0.8, 1.6, 0.1);

/// Those that someone can choose: their folder, and what they are called
pub fn icon_themes() -> Vec<(String, String)> {
    let mut found = Vec::new();
    for folder in byo_kit::types::data_folders() {
        let entries = std::fs::read_dir(folder.join("icons"));
        for entry in entries.into_iter().flatten().flatten() {
            let Ok(index) = std::fs::read_to_string(entry.path().join("index.theme")) else {
                continue;
            };
            let value = |name: &str| {
                let mut lines = index.lines().filter_map(|l| l.split_once('='));
                lines.find(|(n, _)| *n == name).map(|(_, v)| v.trim())
            };
            // Some only have cursors.
            let has_icons = value("Directories").is_some_and(|d| !d.is_empty());
            if value("Hidden") == Some("true") || !has_icons {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let name = value("Name").unwrap_or(&id).to_owned();
            if id != "hicolor" && !found.iter().any(|(i, _)| *i == id) {
                found.push((id, name));
            }
        }
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

/// All hues, around a circle. It ends with the first one, so that one can't see where.
const WHEEL: &str = "conic-gradient(#ff4d4d, #ff9f1a, #ffe11a, #4cd964, #1ac6e6, #4d7dff, \
                     #b04dff, #ff4da6, #ff4d4d)";

fn multicolor(id: &str, page: &mut Page) {
    let class = "w-full h-full rounded-full border border-line pointer-events-none";
    let props = [val("class", class), val("background-gradient", WHEEL)];
    page.put("view", id, &props);
}

/// A small window with the colors of a scheme
fn preview(scheme: &str, label: &str, is_chosen: bool, page: &mut Page) {
    let (back, window, bar, text) = match scheme {
        "dark" => ("bg-slate-800", "bg-zinc-900", "bg-zinc-700", "bg-zinc-500"),
        _ => ("bg-sky-200", "bg-zinc-50", "bg-zinc-200", "bg-zinc-400"),
    };
    let border = ring(is_chosen);
    let part = |name: &str| format!("{scheme}-{name}");
    page.press(
        &format!("scheme-{scheme}"),
        "flex flex-col items-center gap-1",
        |page| {
            let class =
                format!("flow-horizontal w-[96px] h-[60px] {border} {back} p-2 overflow-clip");
            page.view(&part("back"), &class, |page| {
                let class = format!("w-full h-full rounded {window} flex flex-col overflow-clip");
                page.view(&part("window"), &class, |page| {
                    page.view(&part("bar"), &format!("w-full h-2 {bar}"), |_| ());
                    page.view(&part("a"), &format!("w-10 h-1 m-1 rounded {text}"), |_| ());
                    page.view(&part("b"), "w-6 h-2 mx-1 rounded bg-accent", |_| ());
                });
            });
            page.text(&part("label"), label, "text-xs text-fg-muted");
        },
    );
}

pub fn percent(share: f64) -> String {
    formats::percent(share)
}

/// How something is made: what that is called in the `appearance` object, its label, and its values with theirs.
/// The first one is that without a theme.
pub type Made = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);
pub static MADE: [Made; 7] = [
    (
        "scroll-bars",
        tr_later!("Scroll bars"),
        &[
            ("overlay", tr_later!("When scrolling")),
            ("always", tr_later!("Always")),
        ],
    ),
    (
        "overscroll",
        tr_later!("Overscroll"),
        &[
            // Translators: What happens when scrolling past the end
            ("on", tr_later!("Bounce")),
            ("stretch", tr_later!("Stretch")),
            ("glow", tr_later!("Glow")),
            ("off", tr_later!("None")),
        ],
    ),
    (
        "titlebars",
        tr_later!("Title bars"),
        &[
            ("auto", tr_later!("Only when needed")),
            ("always", tr_later!("Always")),
        ],
    ),
    (
        "toolbar-look",
        tr_later!("Toolbars"),
        &[
            ("icons", tr_later!("Icons only")),
            ("labels", tr_later!("Icons and text")),
        ],
    ),
    (
        "window-animation",
        tr_later!("Window animations"),
        &[
            ("zoom", tr_later!("Fade and zoom")),
            // Translators: An animation: windows fade in and out
            ("fade", tr_later!("Fade")),
            ("glass", tr_later!("Fade and tilt")),
            ("outlines", tr_later!("Outlines")),
            ("minimize-outlines", tr_later!("Outlines when minimizing")),
            ("title", tr_later!("Moving title bar")),
            ("none", tr_later!("None")),
        ],
    ),
    (
        "window-drag",
        tr_later!("Moving windows"),
        &[
            ("live", tr_later!("Show content")),
            ("outline", tr_later!("Show outline")),
            ("frame", tr_later!("Show frame")),
        ],
    ),
    (
        "window-zoom",
        tr_later!("Maximize button"),
        &[
            ("full", tr_later!("Full Screen")),
            ("fill", tr_later!("Maximize")),
            ("fit", tr_later!("Fit Content")),
        ],
    ),
];

/// Whether nobody has chosen one color for everything. `own` is the ID of one that a theme has.
pub fn is_multicolor(theme: Option<&[Prop]>, accent: &str, own: &str) -> bool {
    let accents = theme.map(accents).unwrap_or_default();
    match theme.is_some_and(|t| has(t, "accent")) {
        _ if !accents.is_empty() => accents.iter().all(|a| a[0] != own),
        has_accent => !has_accent && accent == ACCENTS[0].0,
    }
}

/// `theme` is the one that is on, if any.
fn made(theme: Option<&[Prop]>, settings: &Settings, page: &mut Page) {
    for (name, label, values) in &MADE {
        // Windows fill the screen there, without any of this.
        if devices::on_phone()
            && matches!(
                *name,
                "titlebars" | "toolbar-look" | "window-animation" | "window-drag" | "window-zoom"
            )
        {
            continue;
        }
        let chosen = matching::effective(name, theme, settings);
        row(&format!("{name}-r"), tr_now!(label), "", page, |page| {
            select(name, &later(values), chosen, page);
        });
    }
}

pub fn draw(
    look: &[Prop],
    themes: &Themes,
    icons: &[(String, String)],
    settings: &Settings,
    page: &mut Page,
) {
    // A theme can decide about some of it.
    let theme = themes.of(look);
    let name = theme.map_or("", |t| get(t, "name").unwrap_or_default());
    let only = theme.and_then(|t| get(t, "schemes"));
    let only = only.filter(|s| matches!(*s, "light" | "dark"));
    let has_accent = theme.is_some_and(|t| has(t, "accent"));
    // Those are instead of ours.
    let own = theme.map(accents).unwrap_or_default();
    let get = |name| get(look, name).unwrap_or_default();
    card("looks", "", page, |page| {
        if !themes.is_empty() {
            themes.draw(look, page);
        }
        if let Some(theme) = theme {
            crate::colors::draw(theme, themes.swatches(), page);
        }
        let note = only.map_or(String::new(), |only| {
            // Translators: {name} is a theme.
            let light = tr!("{name} only has a light appearance", name);
            // Translators: {name} is a theme.
            let dark = tr!("{name} only has a dark appearance", name);
            if only == "light" { light } else { dark }
        });
        wide_row("scheme", tr!("Appearance"), &note, page, |page| {
            if only.is_some() {
                return;
            }
            let is_light = get("color-scheme") == "light";
            page.view("schemes", "flex flex-row gap-3 pt-1", |page| {
                preview("light", tr!("Light"), is_light, page);
                preview("dark", tr!("Dark"), !is_light, page);
            });
        });
        let accent = get("accent");
        let color = ACCENTS.iter().find(|(a, _)| *a == accent);
        let color = color.map_or(accent, |(_, color)| tr_now!(color));
        let chosen = own.iter().position(|a| a[0] == get("theme-accent"));
        let is_multicolor = is_multicolor(theme, accent, get("theme-accent"));
        let note = match chosen.map(|i| own[i]) {
            Some([_, _, color]) => color.to_owned(),
            None if !own.is_empty() => tr_now!(ACCENTS[0].1).to_owned(),
            None if has_accent => tr!("Set by {name}", name),
            None => color.to_owned(),
        };
        wide_row("accent", tr!("Accent color"), &note, page, |page| {
            if has_accent && own.is_empty() {
                return;
            }
            // Many of them are two rows, so that there is space for the text next to them.
            let width = if own.len() > 10 { "max-w-[256px]" } else { "" };
            let class = format!("flex flex-row flex-wrap justify-end gap-2 {width}");
            page.view("accents", &class, |page| {
                if !own.is_empty() {
                    let id = "theme-accent-multicolor";
                    swatch(id, tr_now!(ACCENTS[0].1), "", is_multicolor, page, |page| {
                        multicolor(&format!("{id}-c"), page);
                    });
                }
                for (i, [_, color, name]) in own.iter().enumerate() {
                    let id = format!("theme-accent-{i}");
                    swatch(&id, name, color, Some(i) == chosen, page, |_| ());
                }
                if !own.is_empty() {
                    return;
                }
                for (i, (color, name)) in ACCENTS.iter().enumerate() {
                    let fill = if *color == "multicolor" { "" } else { color };
                    let id = format!("accent-{i}");
                    swatch(&id, tr_now!(name), fill, *color == accent, page, |page| {
                        multicolor(&format!("{id}-c"), page);
                    });
                }
            });
        });
        // With an accent color, all have that one.
        if is_multicolor && settings.chosen("appearance-app-accents") != Some("on") {
            let options = later(matching::values(APP_ACCENTS));
            row(
                "app-accents-r",
                tr!("App accent colors"),
                "",
                page,
                |page| {
                    let chosen = matching::effective(APP_ACCENTS, theme, settings);
                    select(APP_ACCENTS, &options, chosen, page);
                },
            );
        }
        if !icons.is_empty() {
            let options = icons.iter().map(|(id, name)| format!("{id}={name}"));
            let options = options.collect::<Vec<_>>().join("\n");
            let note = tr!("Reopen apps to see the new icons");
            row("icons", tr!("App and file icons"), note, page, |page| {
                select("icon-theme", &options, get("icon-theme"), page);
            });
        }
        draw_tiles(get("app-icon-background"), theme, settings, page);
        let note = tr!("Such as Calendar with the day on it");
        row("live-icons-r", tr!("Live app icons"), note, page, |page| {
            switch(
                "opt-widgets-live-icons",
                settings.is("widgets-live-icons"),
                page,
            );
        });
        let options = later(matching::values(SYMBOLS));
        row("symbols", tr!("Toolbar icons"), "", page, |page| {
            let chosen = matching::effective(SYMBOLS, theme, settings);
            select(SYMBOLS, &options, chosen, page);
        });
        // Without an accent color, they always are, and those of one color never.
        let is_monochrome = matching::effective(SYMBOLS, theme, settings) == "NudgeMonochrome";
        if !is_multicolor && !is_monochrome {
            let is_on = settings.get("appearance-icon-colors") == "own";
            row(
                "icon-colors-r",
                tr!("Colorful toolbar icons"),
                "",
                page,
                |page| {
                    switch("icon-colors", is_on, page);
                },
            );
        }
        made(theme, settings, page);
    });
    reading(look, page);
}

/// What is behind icons of apps, if anything is. `back` is the color, if someone has chosen one.
fn draw_tiles(back: &str, theme: Option<&[Prop]>, settings: &Settings, page: &mut Page) {
    let shapes = later(matching::values(ICON_SHAPE));
    let shape = matching::effective(ICON_SHAPE, theme, settings);
    row("icon-shape-r", tr!("App icon shape"), "", page, |page| {
        select(ICON_SHAPE, &shapes, shape, page);
    });
    if shape == "none" {
        return;
    }
    let is_color = back.starts_with('#');
    row(
        "icon-back-r",
        tr!("App icon background"),
        "",
        page,
        |page| {
            if is_color && !BACKS.iter().any(|(color, _)| *color == back) {
                let props = [
                    val("label", tr!("App icon background")),
                    val("value", back),
                    val("size", "sm"),
                    flag("popover"),
                ];
                page.put("color-well", "icon-back-well", &props);
            }
            let known = BACKS.iter().find(|(color, _)| *color == back);
            let chosen = known.map_or(if is_color { CUSTOM } else { "auto" }, |(color, _)| *color);
            let line = ("-", "");
            let mut all = vec![("auto", tr!("Based on icon")), line];
            all.extend(BACKS.iter().map(|(color, name)| (*color, tr_now!(name))));
            all.extend([line, (CUSTOM, tr!("Custom"))]);
            let options = options(&all);
            select("icon-back", &options, chosen, page);
        },
    );
    let of_theme = theme.and_then(|t| get(t, "app-icon-shading"));
    let own = settings.chosen("appearance-app-icon-shading");
    let is_on = own.or(of_theme) != Some("off");
    let note = tr!("Adds light and shadows");
    row(
        "icon-shading-r",
        tr!("App icon shading"),
        note,
        page,
        |page| {
            switch("icon-shading", is_on, page);
        },
    );
}

/// Backgrounds for icons of apps that need no picker
const BACKS: [(&str, &str); 2] = [
    ("#ffffff", tr_later!("White")),
    ("#1c1c1e", tr_later!("Black")),
];
const CUSTOM: &str = "custom";
/// The one to begin with
const FIRST_BACK: &str = "#3b82f6";

/// From how many pixels on text is large enough to be smooth, as on old systems
const LARGE_TEXT: &str = "18";
const SMOOTHING: [(&str, &str); 5] = [
    ("on", tr_later!("Always")),
    ("subpixel", tr_later!("Sharper on LCDs")),
    // Translators: For displays whose pixels have a blue strip at the left and a red one at the right, instead of the other way around
    ("subpixel-bgr", tr_later!("Sharper on LCDs (blue first)")),
    (LARGE_TEXT, tr_later!("Only large text")),
    ("off", tr_later!("Never")),
];

/// What to tune text with: how far it goes, and what it is if nobody has said anything
const TUNED: [(&str, (f64, f64, f64), f64); 2] = [
    ("text-contrast", (0.0, 2.0, 0.1), 1.0),
    ("text-sharpness", (0.0, 1.0, 0.1), 0.5),
];
/// Letters with all kinds of strokes
const SAMPLE: &str = "Hamburgefonstiv 0123456789"; // Not translated

/// Nothing is only said by its color.
const DIFFERENTIATE: &str = "differentiate-without-color";

/// What makes everything easier to see, also on the page for that
pub fn reading(look: &[Prop], page: &mut Page) {
    let get = |name| get(look, name).unwrap_or_default();
    card("reading", tr!("Accessibility"), page, |page| {
        let scale = get("text-scale").parse().unwrap_or(1.0);
        row("scale", tr!("Text size"), &percent(scale), page, |page| {
            slider("text-scale", SCALES, scale, page);
        });
        row("text-smoothing-r", tr!("Smooth text"), "", page, |page| {
            let value = match get("text-smoothing") {
                "" => "on",
                value => value,
            };
            // Someone may have another size in the file.
            let size = value.parse::<f32>().ok().filter(|_| value != LARGE_TEXT);
            let more = size.map(|_| format!("\n{value}={}", tr!("From {value} pixels")));
            let options = format!("{}{}", later(&SMOOTHING), more.unwrap_or_default());
            select("text-smoothing", &options, value, page);
        });
        tuning(look, page);
        let boxes = [
            (
                "contrast",
                tr!("Increase contrast"),
                get("contrast") == "high",
            ),
            (
                "reduced-motion",
                tr!("Reduce motion"),
                has(look, "reduced-motion"),
            ),
            (
                DIFFERENTIATE,
                tr!("Differentiate without color"),
                has(look, DIFFERENTIATE),
            ),
        ];
        for (id, label, is_on) in boxes {
            let note = match id {
                DIFFERENTIATE => tr!("Status lights have different shapes."),
                _ => "",
            };
            row(&format!("{id}-r"), label, note, page, |page| {
                switch(id, is_on, page);
            });
        }
    });
}

/// How strong and how sharp smooth text is, which depends on the display and on who looks at it
fn tuning(look: &[Prop], page: &mut Page) {
    let smoothing = get(look, "text-smoothing").unwrap_or_default();
    if smoothing == "off" {
        return;
    }
    let has_strips = smoothing.starts_with("subpixel");
    for (id, range, usual) in TUNED {
        if id == "text-sharpness" && !has_strips {
            continue;
        }
        let label = match id {
            "text-contrast" => tr!("Text contrast"),
            _ => tr!("Text sharpness"),
        };
        let now = get(look, id).and_then(|v| v.parse().ok()).unwrap_or(usual);
        row(id, label, &percent(now), page, |page| {
            slider_with_mark(id, range, now, Some(usual), page);
        });
    }
    // It has both, as they don't look right with the same.
    stacked_row("text-sample", tr!("Sample"), "", page, |page| {
        page.view("samples", "w-full flex flex-row gap-2", |page| {
            for (id, back, color) in [
                ("sample-light", "bg-white", "text-black"),
                ("sample-dark", "bg-black", "text-white"),
            ] {
                let class = format!("{back} border border-line flex-1 min-w-0 flex flex-col gap-0.5 overflow-hidden rounded-md px-3 py-2");
                page.view(id, &class, |page| {
                    for size in ["text-xs", "text-sm"] {
                        let class = format!("{color} {size} whitespace-nowrap");
                        page.text(&format!("{id}-{size}"), SAMPLE, &class);
                    }
                });
            }
        });
    });
}

/// What to change in the `appearance` object
pub fn event(kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> Option<Prop> {
    let value = get(props, "value").unwrap_or_default();
    let is_checked = get(props, "checked") == Some("true");
    match (kind, id) {
        ("pointerdown", id) => {
            if let Some(scheme) = id.strip_prefix("scheme-") {
                return Some(val("color-scheme", scheme));
            }
            let i: usize = id.strip_prefix("accent-")?.parse().ok()?;
            Some(val("accent", ACCENTS.get(i)?.0))
        }
        ("input", "text-scale") => {
            // Everything moves if it changes, so that has to wait until it is let go.
            let percent = percent(value.parse().unwrap_or(1.0));
            out.batch(|em| {
                em.patch("slider", "text-scale", &[val("value", value)])?;
                em.patch("form-row", "scale-row", &[val("note", percent)])
            });
            None
        }
        ("change", "text-scale") => {
            let value = value.parse::<f64>().unwrap_or(1.0);
            let value = (value * 10.0).round() / 10.0;
            Some(val("text-scale", value.to_string()))
        }
        ("input" | "change", "text-contrast" | "text-sharpness") => {
            let value = value.parse::<f64>().ok().filter(|v| v.is_finite())?;
            let value = (value * 10.0).round() / 10.0;
            if kind == "input" {
                out.batch(|em| {
                    em.patch("slider", id, &[val("value", value.to_string())])?;
                    em.patch(
                        "form-row",
                        &format!("{id}-row"),
                        &[val("note", percent(value))],
                    )
                });
            }
            let usual = TUNED.iter().find(|(tuned, ..)| *tuned == id)?.2;
            Some(match value == usual {
                true => Prop::remove(id),
                false => val(id, value.to_string()),
            })
        }
        ("change", "text-smoothing") => Some(match value {
            "on" | "" => Prop::remove("text-smoothing"),
            _ => val("text-smoothing", value),
        }),
        ("change", "icon-theme" | SYMBOLS | APP_ACCENTS | ICON_SHAPE) => Some(val(id, value)),
        ("change", "icon-back" | "icon-back-well") => Some(match value {
            "auto" | "" => Prop::remove("app-icon-background"),
            CUSTOM => val("app-icon-background", FIRST_BACK),
            color => val("app-icon-background", color),
        }),
        ("change", "icon-shading") => {
            let is_on = if is_checked { "on" } else { "off" };
            Some(val("app-icon-shading", is_on))
        }
        ("change", name) if MADE.iter().any(|(n, ..)| *n == name) => Some(val(name, value)),
        ("change", "icon-colors") => Some(match is_checked {
            true => val("icon-colors", "own"),
            false => Prop::remove("icon-colors"),
        }),
        ("change", "contrast") => Some(match is_checked {
            true => val("contrast", "high"),
            false => Prop::remove("contrast"),
        }),
        ("change", "reduced-motion" | DIFFERENTIATE) => Some(match is_checked {
            true => flag(id),
            false => Prop::remove(id),
        }),
        _ => None,
    }
}
