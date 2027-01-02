//! “Display”: how large everything is, and how it is drawn. `byo-settings` has both in the domain
//! `display`, and the compositor says in its `display` object what comes out of that. See `SCALE.md`.
//!
//! People see the scale with that of the display itself in it, so 200% is the normal one of a Retina display. What is
//! kept is how much larger everything is than that, so it stays right if the display is another one.

use byo::Prop;
use byo_kit::out::{SharedOut, flag, options, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::tr_later;

use crate::looks::percent;
use crate::parts::{button, card, row, select, slider_with_mark, wide_row};
use crate::screens::Displays;
use crate::settings::Settings;

pub const OBSERVED: &str = "display";

/// How much smaller and larger everything can be than the display wants
const SIZES: (f64, f64) = (0.5, 3.0);

/// The steps of the slider, which are of the whole scale
const STEP: f64 = 0.05;

/// What is this close to the scale of the display is that one.
const CLOSE: f64 = 0.001;

/// The compositor makes nothing larger if there would be less space than this.
const LEAST: (f64, f64) = (800.0, 500.0);

fn number(props: &[Prop], name: &str) -> Option<f64> {
    let number: f64 = get(props, name)?.parse().ok()?;
    (number > 0.0).then_some(number)
}

/// The width and height in pixels, and how many of them there are for a logical one at 100%
pub type Real = (f64, f64, f64);

fn real(display: &[Prop]) -> Option<Real> {
    let number = |name| number(display, name);
    Some((number("width")?, number("height")?, number("pixel-ratio")?))
}

/// The scale that the display itself wants, which is the one that we recommend
fn recommended(real: Option<Real>) -> f64 {
    real.map_or(1.0, |(_, _, ratio)| ratio)
}

/// What to keep for a scale that someone has chosen: how much larger that is than the display wants
pub fn relative(real: Option<Real>, scale: f64) -> f64 {
    let own = recommended(real);
    if (scale - own).abs() <= CLOSE {
        return 1.0;
    }
    // Without the noise of calculating with it
    let size = (scale / own * 1e6).round() / 1e6;
    size.clamp(SIZES.0, SIZES.1)
}

/// The smallest and the largest scale on this display
fn ends(real: Option<Real>) -> (f64, f64) {
    let own = recommended(real);
    let most = match real {
        Some((width, height, _)) => (width / LEAST.0).min(height / LEAST.1),
        None => SIZES.1,
    };
    let steps = 1.0 / STEP;
    let least = (SIZES.0 * own * steps - CLOSE).ceil() / steps;
    let most = (most.min(SIZES.1 * own) * steps + CLOSE).floor() / steps;
    (least, most.max(own))
}

/// How large it is, and what the desktop has space for then
pub fn note(real: Option<Real>, scale: f64) -> String {
    let own = recommended(real);
    let shown = match (scale - own).abs() <= CLOSE {
        true => tr!("{scale} (Recommended)", scale = percent(scale)),
        false => tr!(
            "{scale} ({own} recommended)",
            scale = percent(scale),
            own = percent(own)
        ),
    };
    match real {
        Some((width, height, _)) => {
            let side = |pixels: f64| (pixels / scale).round();
            let (width, height) = (side(width), side(height));
            format!(
                "{shown}\n{}",
                tr!("Looks like {width} × {height}", width, height)
            )
        }
        None => shown,
    }
}

/// A slider for the whole scale
pub struct Stops {
    range: (f64, f64, f64),
    pub scale: f64,
    recommended: f64,
}

impl Stops {
    /// `size` is what was kept.
    pub fn new(real: Option<Real>, size: f64) -> Self {
        let (own, (least, most)) = (recommended(real), ends(real));
        let scale = (size * own * 1e4).round() / 1e4;
        Self {
            range: (least, most, STEP),
            scale: scale.min(most).max(least),
            recommended: own,
        }
    }
}

/// A slider with words at both ends
pub fn sizes(id: &str, stops: &Stops, page: &mut Page) {
    // The one of an only display has had these IDs before there could be several.
    let start = match id {
        "opt-display-scale" => "display",
        id => id,
    };
    // Half of the knob is over the end of the line, and it is wider in some themes.
    let class = "flex flex-row items-center gap-4";
    page.view(&format!("{start}-sizes"), class, |page| {
        let class = "text-xs text-fg-muted";
        page.text(&format!("{start}-less"), tr!("More space"), class);
        let Stops {
            range,
            scale,
            recommended,
        } = *stops;
        slider_with_mark(id, range, scale, Some(recommended), page);
        page.text(&format!("{start}-more"), tr!("Larger"), class);
    });
}

/// `display` is what the compositor says.
pub fn draw(display: &[Prop], screens: &Displays, settings: &Settings, page: &mut Page) {
    screens.draw(page);
    let title = match screens.has_several() {
        true => tr!("Scale"),
        false => tr!("Display"),
    };
    card("display", title, page, |page| {
        if screens.has_several() {
            screens.draw_scales(settings, page);
        } else {
            let real = real(display);
            let stops = Stops::new(real, screens.only_size(settings));
            let about = note(real, stops.scale);
            wide_row("display-scale-r", tr!("Scale"), &about, page, |page| {
                sizes("opt-display-scale", &stops, page);
            });
        }
        let chosen = match settings.get("display-rendering") {
            "composited" => "composited",
            _ => "mixed",
        };
        let is_whole = number(display, "scale").is_some_and(|s| (s - s.round()).abs() <= 0.01);
        let about = match chosen {
            _ if has(display, "limited") => {
                tr!("Not available at this scale, as it requires too many pixels")
            }
            _ if is_whole => tr!("Has no effect at this scale"),
            "composited" => {
                tr!("Everything is drawn larger and then scaled down, so lines are uniform")
            }
            _ => tr!("Text and controls are sharp. Only what apps draw themselves is scaled down."),
        };
        wide_row(
            "display-rendering-r",
            tr!("Fractional scaling"),
            about,
            page,
            |page| {
                // Translators: How text is drawn at scales such as 125 %: as sharp as possible
                let options = &options(&[("mixed", tr!("Sharp")), ("composited", tr!("Uniform"))]);
                select("opt-display-rendering", options, chosen, page);
            },
        );
        screens.draw_modes(settings, page);
        draw_renderer(screens, settings, page);
        screens.draw_hdr(settings, page);
    });
}

/// The names of what can draw, and of colors, as they are kept
const RENDERERS: [(&str, &str); 5] = [
    ("gpu", tr_later!("Graphics Processor")),
    ("software", tr_later!("Software")),
    ("plain", tr_later!("Software, without Transparency")),
    ("direct", tr_later!("Software, without Compositing")),
    ("simple", tr_later!("Software, Simplified")),
];
const COLORS: [(&str, &str); 10] = [
    ("auto", tr_later!("Automatic")),
    // Translators: How many colors there are
    ("all", tr_later!("Millions")),
    ("565", tr_later!("Thousands")),
    ("256", "256"),
    ("16", "16"),
    ("cga", "4"),
    ("gray16", tr_later!("16 Grays")),
    ("gray4", tr_later!("4 Grays")),
    ("mono", tr_later!("Black and White")),
    // Translators: The colors of the inks that colored electronic paper has
    (INKS, tr_later!("E-Ink Colors")),
];
/// Only some colors, which people can choose. Each can be a name that the compositor knows, see `SOFTWARE.md`.
const INKS: &str = "inks";
/// What these stand for. The first six are there without a list.
const KNOWN_INKS: [(&str, &str); 12] = [
    ("black", "#000000"),
    ("white", "#ffffff"),
    ("red", "#ff0000"),
    ("yellow", "#ffff00"),
    ("green", "#00ff00"),
    ("blue", "#0000ff"),
    ("orange", "#ff8000"),
    ("cyan", "#00ffff"),
    ("magenta", "#ff00ff"),
    ("brown", "#804000"),
    ("gray", "#808080"),
    ("pink", "#ff80c0"),
];
/// The compositor can't have more, and nothing can be read with less.
const COUNT_OF_INKS: std::ops::RangeInclusive<usize> = 2..=16;

/// The inks of a value of `display-colors`, as they are there, or `None` if it is about something else
fn inks(value: &str) -> Option<Vec<String>> {
    if value == INKS {
        return Some(KNOWN_INKS[..6].iter().map(|k| k.0.to_owned()).collect());
    }
    let list = value.strip_prefix(INKS)?.strip_prefix(':')?;
    Some(list.split(',').map(|ink| ink.trim().to_owned()).collect())
}

/// The color that the display is told for one. What it looks like can come after a `=`.
fn color_of(ink: &str) -> &str {
    let name = ink.split('=').next().unwrap_or_default().trim();
    let known = KNOWN_INKS.iter().find(|(known, _)| *known == name);
    known.map_or(name, |(_, color)| color)
}

fn draw_inks(inks: &[String], page: &mut Page) {
    wide_row("display-inks-r", tr!("Ink colors"), "", page, |page| {
        page.view(
            "inks",
            "flex-row flex-wrap items-center justify-end gap-2",
            |page| {
                for (i, ink) in inks.iter().enumerate() {
                    let props = [
                        // Translators: One of several colors
                        val("label", tr!("Color {number}", number = i + 1)),
                        val("value", color_of(ink)),
                        val("size", "sm"),
                        flag("popover"),
                    ];
                    page.put("color-well", &format!("ink-{i}"), &props);
                }
                if inks.len() > *COUNT_OF_INKS.start() {
                    button("ink-remove", tr!("Remove"), "secondary", page);
                }
                if inks.len() < *COUNT_OF_INKS.end() {
                    button("ink-add", tr!("Add"), "secondary", page);
                }
            },
        );
    });
}

/// What `display-colors` is after someone has changed an ink
pub fn changed_inks(kind: &str, id: &str, props: &[Prop], now: &str) -> Option<String> {
    let id = id.strip_prefix("ink-")?;
    let mut all = inks(now)?;
    let has = |all: &[String], color: &str| {
        all.iter()
            .any(|ink| color_of(ink).eq_ignore_ascii_case(color))
    };
    match (kind, id) {
        ("press", "add") if all.len() < *COUNT_OF_INKS.end() => {
            let free = KNOWN_INKS.iter().find(|(_, color)| !has(&all, color));
            // All that have names are there. This is one that nobody would have chosen.
            let new = free.map_or_else(|| format!("#0000{:02x}", all.len()), |k| k.0.to_owned());
            all.push(new);
        }
        ("press", "remove") if all.len() > *COUNT_OF_INKS.start() => {
            all.pop();
        }
        ("change", i) => {
            let i: usize = i.parse().ok().filter(|i| *i < all.len())?;
            let color = get(props, "value").filter(|v| v.len() == 7 && v.starts_with('#'))?;
            // The compositor takes no list with one of them twice.
            if has(&all, color) {
                return None;
            }
            color.clone_into(&mut all[i]);
        }
        _ => return None,
    }
    Some(format!("{INKS}:{}", all.join(",")))
}

const SIZES_OF_PIXELS: [(&str, &str); 4] = [
    // Translators: The size of pixels
    ("1", tr_later!("Normal")),
    ("2", "2 × 2"),
    ("3", "3 × 3"),
    ("4", "4 × 4"),
];

/// What draws everything, and how many colors it has. Both change at once.
fn draw_renderer(screens: &Displays, settings: &Settings, page: &mut Page) {
    let possible = screens.renderers();
    if possible.is_empty() {
        // The compositor doesn't know about it.
        return;
    }
    let list = |all: &[(&str, &str)]| {
        let lines: Vec<_> = all
            .iter()
            .map(|(key, name)| format!("{key}={name}"))
            .collect();
        lines.join("\n")
    };
    let mut all = vec![("auto", tr!("Automatic"))];
    let known = RENDERERS
        .iter()
        .filter(|(key, _)| possible.iter().any(|p| p == key));
    all.extend(known);
    let chosen = |key: &str, all: &[(&str, &str)]| {
        let own = settings.get(key);
        let known = all.iter().find(|(key, _)| *key == own);
        known.unwrap_or(&all[0]).0.to_owned()
    };
    let now = chosen("display-renderer", &all);
    // Translators: What draws the screen: the graphics processor or software
    row("display-renderer-r", tr!("Rendering"), "", page, |page| {
        select("opt-display-renderer", &list(&all), &now, page);
    });
    let own = inks(settings.get("display-colors"));
    let now = match own {
        Some(_) => INKS.to_owned(),
        None => chosen("display-colors", &COLORS),
    };
    let about = tr!("Show everything with fewer colors");
    row(
        "display-colors-r",
        tr!("Limit colors"),
        about,
        page,
        |page| {
            select("opt-display-colors", &list(&COLORS), &now, page);
        },
    );
    if let Some(own) = own {
        draw_inks(&own, page);
    }
    let now = chosen("display-pixel-size", &SIZES_OF_PIXELS);
    let about = tr!("Draw fewer, larger pixels, as on old displays");
    row(
        "display-pixel-size-r",
        tr!("Pixel size"),
        about,
        page,
        |page| {
            select(
                "opt-display-pixel-size",
                &list(&SIZES_OF_PIXELS),
                &now,
                page,
            );
        },
    );
}

/// While someone moves the slider. Everything changes with it, so that has to wait until it is let go.
/// Returns whether it was that.
pub fn event(kind: &str, id: &str, props: &[Prop], display: &[Prop], out: &SharedOut) -> bool {
    if (kind, id) != ("input", "opt-display-scale") {
        return false;
    }
    let value = get(props, "value").unwrap_or_default();
    let real = real(display);
    let about = note(real, value.parse().unwrap_or(recommended(real)));
    out.batch(|em| {
        em.patch("slider", id, &[val("value", value)])?;
        em.patch("form-row", "display-scale-r-row", &[val("note", about)])
    });
    true
}

/// What to keep of where the slider was let go
pub fn chosen(kind: &str, id: &str, props: &[Prop], display: &[Prop]) -> Option<String> {
    let is_it = (kind, id) == ("change", "opt-display-scale");
    let value: f64 = get(props, "value").filter(|_| is_it)?.parse().ok()?;
    Some(relative(real(display), value).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inks_can_be_chosen() {
        let change = |id: &str, color: &str, now: &str| {
            let kind = if color.is_empty() { "press" } else { "change" };
            changed_inks(kind, id, &[val("value", color)], now)
        };
        let six = "inks:black,white,red,yellow,green,blue";
        let eighth = change("ink-add", "", INKS).unwrap();
        assert_eq!(eighth, format!("{six},orange"));
        assert_eq!(change("ink-remove", "", &eighth).unwrap(), six);
        // What someone has measured for the others stays.
        let own = "inks:black,white,orange=#c8641e";
        let new = change("ink-1", "#eeeeee", own).unwrap();
        assert_eq!(new, "inks:black,#eeeeee,orange=#c8641e");
        for (id, color, now) in [
            ("ink-remove", "", "inks:black,white"),
            ("ink-1", "#FF8000", own),
            ("ink-3", "#123456", own),
            ("ink-1", "red", own),
            ("ink-add", "", "256"),
        ] {
            assert_eq!(change(id, color, now), None, "{id} {color} {now}");
        }
        let mut all = INKS.to_owned();
        for count in 7..=16 {
            all = change("ink-add", "", &all).unwrap();
            let inks = inks(&all).unwrap();
            let colors: std::collections::HashSet<_> = inks.iter().map(|i| color_of(i)).collect();
            assert_eq!(colors.len(), count, "{all}");
        }
        assert_eq!(change("ink-add", "", &all), None);
    }

    fn display(width: u32, height: u32, ratio: f64) -> Vec<Prop> {
        vec![
            val("width", width.to_string()),
            val("height", height.to_string()),
            val("pixel-ratio", ratio.to_string()),
        ]
    }

    #[test]
    fn space_on_the_desktop() {
        let uhd = display(3840, 2160, 2.0);
        let note = |display: &[Prop], size| note(real(display), size);
        assert_eq!(
            note(&uhd, 2.0),
            "200% (Recommended)\nLooks like 1920 × 1080"
        );
        assert_eq!(
            note(&uhd, 1.5),
            "150% (200% recommended)\nLooks like 2560 × 1440"
        );
        assert_eq!(note(&[], 1.0), "100% (Recommended)");
    }

    #[test]
    fn the_largest_size() {
        let most = |display: &[Prop]| ends(real(display)).1;
        assert_eq!(most(&display(1920, 1080, 1.0)), 2.15);
        assert_eq!(most(&display(7680, 4320, 1.0)), 3.0);
        // The window of the desktop is small.
        assert_eq!(most(&display(700, 400, 1.0)), 1.0);
        assert_eq!(most(&[]), 3.0);
        assert_eq!(ends(real(&display(3024, 1964, 2.0))), (1.0, 3.75));
        // Steps are the same everywhere, also if the scale of the display isn't one of them.
        assert_eq!(ends(real(&display(7680, 4320, 1.333))).0, 0.7);
    }

    #[test]
    fn what_is_kept() {
        let retina = real(&display(3024, 1964, 2.0));
        let stops = |size| Stops::new(retina, size);
        assert_eq!((stops(1.0).scale, stops(1.0).recommended), (2.0, 2.0));
        assert_eq!(stops(0.75).scale, 1.5);
        assert_eq!(relative(retina, 2.0), 1.0);
        assert_eq!(relative(retina, 1.1), 0.55);
        assert_eq!(relative(retina, 9.0), 3.0);
        let odd = real(&display(1920, 1080, 1.5));
        assert_eq!(relative(odd, 1.0), 0.666667);
        assert_eq!(Stops::new(odd, 0.666667).scale, 1.0);
        assert_eq!(relative(None, 1.25), 1.25);
    }

    #[test]
    fn steps() {
        let props = [val("value", "1.1500000000000001")];
        let chosen = |kind| chosen(kind, "opt-display-scale", &props, &[]);
        assert_eq!(chosen("change").as_deref(), Some("1.15"));
        assert_eq!(chosen("input"), None);
    }
}
