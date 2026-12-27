//! “Display”: how large everything is, and how it is drawn. `byo-settings` has both in the domain
//! `display`, and the compositor says in its `display` object what comes out of that. See `SCALE.md`.

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::looks::percent;
use crate::parts::{card, select, slider, wide_row};
use crate::settings::Settings;

pub const OBSERVED: &str = "display";

/// How much larger everything can be
const SIZES: (f64, f64, f64) = (0.5, 3.0, 0.05);

/// The compositor makes nothing larger if there would be less space than this.
const LEAST: (f64, f64) = (800.0, 500.0);

fn number(props: &[Prop], name: &str) -> Option<f64> {
    let number: f64 = get(props, name)?.parse().ok()?;
    (number > 0.0).then_some(number)
}

/// In steps of the slider, without the noise of calculating with them
fn step(size: f64) -> f64 {
    (size * 20.0).round() / 20.0
}

/// How large everything can be on this display
fn most(display: &[Prop]) -> f64 {
    let sides = number(display, "width").zip(number(display, "height"));
    let Some(((width, height), ratio)) = sides.zip(number(display, "pixel-ratio")) else {
        return SIZES.1;
    };
    let most = (width / LEAST.0).min(height / LEAST.1) / ratio;
    ((most * 20.0).floor() / 20.0).clamp(1.0, SIZES.1)
}

/// What the desktop has space for then
fn note(display: &[Prop], size: f64) -> String {
    let sides = number(display, "width").zip(number(display, "height"));
    match sides.zip(number(display, "pixel-ratio")) {
        Some(((width, height), ratio)) => {
            let side = |pixels: f64| (pixels / ratio / size).round();
            let (width, height) = (side(width), side(height));
            format!("{}, with space for {width} × {height}", percent(size))
        }
        None => percent(size),
    }
}

/// `display` is what the compositor says.
pub fn draw(display: &[Prop], settings: &Settings, page: &mut Page) {
    card("display", "Display", page, |page| {
        let most = most(display);
        let size = settings.get("display-scale").parse().unwrap_or(1.0);
        let size = f64::min(size, most).max(SIZES.0);
        let about = note(display, size);
        wide_row(
            "display-scale-r",
            "Size of everything",
            &about,
            page,
            |page| {
                page.view(
                    "display-sizes",
                    "flex flex-row items-center gap-2",
                    |page| {
                        page.text("display-less", "More space", "text-xs text-fg-muted");
                        let range = (SIZES.0, most, SIZES.2);
                        slider("opt-display-scale", range, size, page);
                        page.text("display-more", "Larger", "text-xs text-fg-muted");
                    },
                );
            },
        );
        let chosen = match settings.get("display-rendering") {
            "composited" => "composited",
            _ => "mixed",
        };
        let is_whole = number(display, "scale").is_some_and(|s| (s - s.round()).abs() <= 0.01);
        let about = match chosen {
            _ if has(display, "limited") => "There are too many pixels for that at this size",
            _ if is_whole => "It makes no difference at this size",
            "composited" => "Everything is drawn larger, then made smaller, so lines are even",
            _ => "Only what apps draw by themselves is made smaller. The rest is sharp",
        };
        wide_row(
            "display-rendering-r",
            "Sizes in between",
            about,
            page,
            |page| {
                let options = "mixed=Sharp\ncomposited=Even";
                select("opt-display-rendering", options, chosen, page);
            },
        );
    });
}

/// While someone moves the slider. Everything changes with it, so that has to wait until it is let go.
/// Returns whether it was that.
pub fn event(kind: &str, id: &str, props: &[Prop], display: &[Prop], out: &SharedOut) -> bool {
    if (kind, id) != ("input", "opt-display-scale") {
        return false;
    }
    let value = get(props, "value").unwrap_or_default();
    let about = note(display, step(value.parse().unwrap_or(1.0)));
    out.batch(|em| {
        em.patch("slider", id, &[val("value", value)])?;
        em.patch("form-row", "display-scale-r-row", &[val("note", about)])
    });
    true
}

/// What to keep of where the slider was let go
pub fn chosen(kind: &str, id: &str, props: &[Prop]) -> Option<String> {
    let is_it = (kind, id) == ("change", "opt-display-scale");
    let value: f64 = get(props, "value").filter(|_| is_it)?.parse().ok()?;
    Some(step(value).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(note(&uhd, 1.0), "100 %, with space for 1920 × 1080");
        assert_eq!(note(&uhd, 0.75), "75 %, with space for 2560 × 1440");
        assert_eq!(note(&[], 1.5), "150 %");
    }

    #[test]
    fn the_largest_size() {
        assert_eq!(most(&display(1920, 1080, 1.0)), 2.15);
        assert_eq!(most(&display(7680, 4320, 1.0)), 3.0);
        // The window of the desktop is small.
        assert_eq!(most(&display(700, 400, 1.0)), 1.0);
        assert_eq!(most(&[]), 3.0);
    }

    #[test]
    fn steps() {
        let props = [val("value", "1.1500000000000001")];
        let chosen = |kind| chosen(kind, "opt-display-scale", &props);
        assert_eq!(chosen("change").as_deref(), Some("1.15"));
        assert_eq!(chosen("input"), None);
    }
}
