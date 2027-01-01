//! “Appearance”: what everything looks like. It is in the `appearance` object of `byo-settings`.

use byo::Prop;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::devices;
use crate::matching::{self, APP_ACCENTS, ICON_SHAPE, SYMBOLS};
use crate::parts::{card, ring, row, select, slider, swatch, switch, wide_row};
use crate::settings::Settings;
use crate::themes::{Themes, accents};

/// Close to those of others, so that apps that only know a few find the right one. The first isn't a color: things keep their own.
const ACCENTS: [(&str, &str); 9] = [
    ("multicolor", "Multicolor"),
    ("#3b82f6", "Blue"),
    ("#8b5cf6", "Purple"),
    ("#ec4899", "Pink"),
    ("#ef4444", "Red"),
    ("#f97316", "Orange"),
    ("#eab308", "Yellow"),
    ("#22c55e", "Green"),
    ("#71717a", "Gray"),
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
            let class = format!("w-[96px] h-[60px] {border} {back} p-2 overflow-clip");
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
    format!("{:.0}%", share * 100.0)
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
        "Scroll bars",
        &[("overlay", "When scrolling"), ("always", "Always")],
    ),
    (
        "overscroll",
        "Overscroll",
        &[
            ("on", "Bounce"),
            ("stretch", "Stretch"),
            ("glow", "Glow"),
            ("off", "None"),
        ],
    ),
    (
        "titlebars",
        "Title bars",
        &[("auto", "Only when needed"), ("always", "Always")],
    ),
    (
        "toolbar-look",
        "Toolbars",
        &[("icons", "Icons only"), ("labels", "Icons and text")],
    ),
    (
        "window-animation",
        "Window animations",
        &[
            ("zoom", "Fade and zoom"),
            ("fade", "Fade"),
            ("glass", "Fade and tilt"),
            ("outlines", "Outlines"),
            ("minimize-outlines", "Outlines when minimizing"),
            ("title", "Moving title bar"),
            ("none", "None"),
        ],
    ),
    (
        "window-drag",
        "Moving windows",
        &[
            ("live", "Show content"),
            ("outline", "Show outline"),
            ("frame", "Show frame"),
        ],
    ),
    (
        "window-zoom",
        "Maximize button",
        &[
            ("full", "Full Screen"),
            ("fill", "Maximize"),
            ("fit", "Fit Content"),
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
        let options = values
            .iter()
            .map(|(value, label)| format!("{value}={label}"));
        let options = options.collect::<Vec<_>>().join("\n");
        row(&format!("{name}-r"), label, "", page, |page| {
            select(name, &options, chosen, page);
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
            format!("{name} only has a {only} appearance")
        });
        wide_row("scheme", "Appearance", &note, page, |page| {
            if only.is_some() {
                return;
            }
            let is_light = get("color-scheme") == "light";
            page.view("schemes", "flex flex-row gap-3 pt-1", |page| {
                preview("light", "Light", is_light, page);
                preview("dark", "Dark", !is_light, page);
            });
        });
        let accent = get("accent");
        let color = ACCENTS.iter().find(|(a, _)| *a == accent);
        let color = color.map_or(accent, |(_, color)| color);
        let chosen = own.iter().position(|a| a[0] == get("theme-accent"));
        let is_multicolor = is_multicolor(theme, accent, get("theme-accent"));
        let note = match chosen.map(|i| own[i]) {
            Some([_, _, color]) => color.to_owned(),
            None if !own.is_empty() => ACCENTS[0].1.to_owned(),
            None if has_accent => format!("Set by {name}"),
            None => color.to_owned(),
        };
        wide_row("accent", "Accent color", &note, page, |page| {
            if has_accent && own.is_empty() {
                return;
            }
            // Many of them are two rows, so that there is space for the text next to them.
            let width = if own.len() > 10 { "max-w-[256px]" } else { "" };
            let class = format!("flex flex-row flex-wrap justify-end gap-2 {width}");
            page.view("accents", &class, |page| {
                if !own.is_empty() {
                    let id = "theme-accent-multicolor";
                    swatch(id, ACCENTS[0].1, "", is_multicolor, page, |page| {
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
                    swatch(&id, name, fill, *color == accent, page, |page| {
                        multicolor(&format!("{id}-c"), page);
                    });
                }
            });
        });
        // With an accent color, all have that one.
        if is_multicolor && settings.chosen("appearance-app-accents") != Some("on") {
            let options = matching::values(APP_ACCENTS).iter();
            let options = options.map(|(id, name)| format!("{id}={name}"));
            let options = options.collect::<Vec<_>>().join("\n");
            row("app-accents-r", "App accent colors", "", page, |page| {
                let chosen = matching::effective(APP_ACCENTS, theme, settings);
                select(APP_ACCENTS, &options, chosen, page);
            });
        }
        if !icons.is_empty() {
            let options = icons.iter().map(|(id, name)| format!("{id}={name}"));
            let options = options.collect::<Vec<_>>().join("\n");
            let note = "Reopen apps to see the new icons";
            row("icons", "App and file icons", note, page, |page| {
                select("icon-theme", &options, get("icon-theme"), page);
            });
        }
        draw_tiles(get("app-icon-background"), theme, settings, page);
        let note = "Such as Calendar with the day on it";
        row("live-icons-r", "Live app icons", note, page, |page| {
            switch(
                "opt-widgets-live-icons",
                settings.is("widgets-live-icons"),
                page,
            );
        });
        let options = matching::values(SYMBOLS).iter();
        let options = options.map(|(id, name)| format!("{id}={name}"));
        let options = options.collect::<Vec<_>>().join("\n");
        row("symbols", "Toolbar icons", "", page, |page| {
            let chosen = matching::effective(SYMBOLS, theme, settings);
            select(SYMBOLS, &options, chosen, page);
        });
        // Without an accent color, they always are, and those of one color never.
        let is_monochrome = matching::effective(SYMBOLS, theme, settings) == "NudgeMonochrome";
        if !is_multicolor && !is_monochrome {
            let is_on = settings.get("appearance-icon-colors") == "own";
            row(
                "icon-colors-r",
                "Colorful toolbar icons",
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
    let options = matching::values(ICON_SHAPE).iter();
    let options = options.map(|(id, name)| format!("{id}={name}"));
    let options = options.collect::<Vec<_>>().join("\n");
    let shape = matching::effective(ICON_SHAPE, theme, settings);
    row("icon-shape-r", "App icon shape", "", page, |page| {
        select(ICON_SHAPE, &options, shape, page);
    });
    if shape == "none" {
        return;
    }
    let is_color = back.starts_with('#');
    row("icon-back-r", "App icon background", "", page, |page| {
        if is_color && !BACKS.iter().any(|(color, _)| *color == back) {
            let props = [
                val("label", "App icon background"),
                val("value", back),
                val("size", "sm"),
                flag("popover"),
            ];
            page.put("color-well", "icon-back-well", &props);
        }
        let known = BACKS.iter().find(|(color, _)| *color == back);
        let chosen = known.map_or(if is_color { CUSTOM } else { "auto" }, |(color, _)| *color);
        let options = BACKS
            .iter()
            .map(|(color, name)| format!("{color}={name}"))
            .collect::<Vec<_>>();
        let options = format!(
            "auto=Based on icon\n-\n{}\n-\n{CUSTOM}=Custom",
            options.join("\n")
        );
        select("icon-back", &options, chosen, page);
    });
    let of_theme = theme.and_then(|t| get(t, "app-icon-shading"));
    let own = settings.chosen("appearance-app-icon-shading");
    let is_on = own.or(of_theme) != Some("off");
    let note = "Adds light and shadows";
    row("icon-shading-r", "App icon shading", note, page, |page| {
        switch("icon-shading", is_on, page);
    });
}

/// Backgrounds for icons of apps that need no picker
const BACKS: [(&str, &str); 2] = [("#ffffff", "White"), ("#1c1c1e", "Black")];
const CUSTOM: &str = "custom";
/// The one to begin with
const FIRST_BACK: &str = "#3b82f6";

/// From how many pixels on text is large enough to be smooth, as on old systems
const LARGE_TEXT: &str = "18";
const SMOOTHING: &str = "on=Always\nsubpixel=Sharper on LCDs\n18=Only large text\noff=Never";

/// What makes everything easier to see, also on the page for that
pub fn reading(look: &[Prop], page: &mut Page) {
    let get = |name| get(look, name).unwrap_or_default();
    card("reading", "Accessibility", page, |page| {
        let scale = get("text-scale").parse().unwrap_or(1.0);
        row("scale", "Text size", &percent(scale), page, |page| {
            slider("text-scale", SCALES, scale, page);
        });
        row("text-smoothing-r", "Smooth text", "", page, |page| {
            let value = match get("text-smoothing") {
                "" => "on",
                value => value,
            };
            // Someone may have another size in the file.
            let size = value.parse::<f32>().ok().filter(|_| value != LARGE_TEXT);
            let more = size.map(|_| format!("\n{value}=From {value} pixels"));
            let options = format!("{SMOOTHING}{}", more.unwrap_or_default());
            select("text-smoothing", &options, value, page);
        });
        let boxes = [
            ("contrast", "Increase contrast", get("contrast") == "high"),
            (
                "reduced-motion",
                "Reduce motion",
                has(look, "reduced-motion"),
            ),
        ];
        for (id, label, is_on) in boxes {
            row(&format!("{id}-r"), label, "", page, |page| {
                switch(id, is_on, page);
            });
        }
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
        ("change", "reduced-motion") => Some(match is_checked {
            true => flag("reduced-motion"),
            false => Prop::remove("reduced-motion"),
        }),
        _ => None,
    }
}
