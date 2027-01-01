//! How colors are written elsewhere, and how well one can read them.

use byo_kit::tr;
/// Red, green, blue and alpha
pub type Color = [u8; 4];

/// `#rrggbb` or `#rrggbbaa`, as `color-dialog` says them
pub fn parse(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#')?;
    let is_hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_hex || !matches!(digits.len(), 6 | 8) {
        return None;
    }
    let part = |i: usize| match digits.get(i..i + 2) {
        Some(part) => u8::from_str_radix(part, 16).ok(),
        None => Some(255),
    };
    Some([part(0)?, part(2)?, part(4)?, part(6)?])
}

fn hue([r, g, b, _]: Color) -> (f64, f64, f64) {
    let [r, g, b] = [r, g, b].map(|c| f64::from(c) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    let hue = match range {
        0.0 => 0.0,
        _ if most == r => 60.0 * ((g - b) / range).rem_euclid(6.0),
        _ if most == g => 60.0 * ((b - r) / range + 2.0),
        _ => 60.0 * ((r - g) / range + 4.0),
    };
    (hue, most, least)
}

fn percent(part: f64) -> String {
    format!("{:.0}%", part * 100.0)
}

/// With at most two digits, as alpha is usually written
fn alpha(a: u8) -> String {
    let text = format!("{:.2}", f64::from(a) / 255.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn function(name: &str, parts: &str, a: u8) -> String {
    match a {
        255 => format!("{name}({parts})"),
        a => format!("{name}({parts} / {})", alpha(a)),
    }
}

pub fn hex([r, g, b, a]: Color) -> String {
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}

pub fn rgb([r, g, b, a]: Color) -> String {
    function("rgb", &format!("{r} {g} {b}"), a)
}

pub fn hsl(color: Color) -> String {
    let (hue, most, least) = hue(color);
    let light = f64::midpoint(most, least);
    let full = 1.0 - (2.0 * light - 1.0).abs();
    let saturation = if full > 0.0 {
        (most - least) / full
    } else {
        0.0
    };
    // 359.6 is the same as 0, not 360.
    let hue = hue.round() % 360.0;
    let parts = format!("{hue:.0} {} {}", percent(saturation), percent(light));
    function("hsl", &parts, color[3])
}

pub fn hsb(color: Color) -> String {
    let (hue, most, least) = hue(color);
    let saturation = if most > 0.0 {
        (most - least) / most
    } else {
        0.0
    };
    let hue = hue.round() % 360.0;
    format!("{hue:.0}°, {}, {}", percent(saturation), percent(most))
}

pub fn cmyk(color: Color) -> String {
    let [r, g, b] = [color[0], color[1], color[2]].map(|c| f64::from(c) / 255.0);
    let most = r.max(g).max(b);
    let part = |c: f64| if most > 0.0 { (most - c) / most } else { 0.0 };
    [part(r), part(g), part(b), 1.0 - most]
        .map(percent)
        .join(", ")
}

/// Parts from 0 to 1, as many programs want them
pub fn parts(color: Color) -> String {
    let count = if color[3] == 255 { 3 } else { 4 };
    let parts = color[..count].iter();
    let parts = parts.map(|c| format!("{:.3}", f64::from(*c) / 255.0));
    parts.collect::<Vec<_>>().join(", ")
}

fn light([r, g, b, _]: Color) -> f64 {
    let [r, g, b] = [r, g, b].map(|c| match f64::from(c) / 255.0 {
        c if c <= 0.04045 => c / 12.92,
        c => ((c + 0.055) / 1.055).powf(2.4),
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1 to 21, as the WCAG measures it, for colors that one can't see through
pub fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What text is readable with that, for most people
pub fn readable(contrast: f64) -> &'static str {
    match contrast {
        c if c >= 7.0 => tr!("Excellent for text"),
        c if c >= 4.5 => tr!("Good for text"),
        c if c >= 3.0 => tr!("Large text only"),
        _ => tr!("Too low for text"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_them() {
        let blue = parse("#3366cc").unwrap();
        assert_eq!(hex(blue), "#3366cc");
        assert_eq!(rgb(blue), "rgb(51 102 204)");
        assert_eq!(hsl(blue), "hsl(220 60% 50%)");
        assert_eq!(hsb(blue), "220°, 75%, 80%");
        assert_eq!(cmyk(blue), "75%, 50%, 0%, 20%");
        assert_eq!(parts(blue), "0.200, 0.400, 0.800");
        let half = parse("#ff000080").unwrap();
        assert_eq!(rgb(half), "rgb(255 0 0 / 0.5)");
        assert_eq!(hex(half), "#ff000080");
        assert_eq!(hsl([0, 0, 0, 255]), "hsl(0 0% 0%)");
        assert_eq!(hsl([255, 255, 255, 255]), "hsl(0 0% 100%)");
        assert_eq!(cmyk([0, 0, 0, 255]), "0%, 0%, 0%, 100%");
        for wrong in ["", "#12", "123456", "#12345g", "#ääää"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn what_one_can_read() {
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        assert!((contrast(black, white) - 21.0).abs() < 1e-9);
        assert_eq!(contrast(white, white), 1.0);
        assert_eq!(readable(contrast(white, black)), "Excellent for text");
        assert_eq!(
            readable(contrast([119, 119, 119, 255], white)),
            "Large text only"
        );
    }
}
