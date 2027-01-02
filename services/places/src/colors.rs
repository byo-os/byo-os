//! What apps call colors.

use byo::Prop;
use byo_kit::props::{get, has};

pub type Rgb = [u8; 3];

/// Those that have a name, as on light and on dark maps
const NAMES: [(&str, u32, u32); 11] = [
    ("red", 0xff_3b30, 0xff_453a),
    ("orange", 0xff_9500, 0xff_9f0a),
    ("yellow", 0xff_cc00, 0xff_d60a),
    ("green", 0x34_c759, 0x30_d158),
    ("teal", 0x30_b0c7, 0x40_c8e0),
    ("blue", 0x00_7aff, 0x0a_84ff),
    ("purple", 0xaf_52de, 0xbf_5af2),
    ("pink", 0xff_2d55, 0xff_375f),
    ("brown", 0xa2_845e, 0xac_8e68),
    ("gray", 0x8e_8e93, 0x98_989d),
    ("black", 0x1c_1c1e, 0x3a_3a3c),
];

/// What colors depend on
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// The one that people have chosen
    pub accent: Rgb,
    pub is_dark: bool,
}

fn rgb(number: u32) -> Rgb {
    let [_, r, g, b] = number.to_be_bytes();
    [r, g, b]
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`, without what that says about its opacity
pub fn hex(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 => {
            let short = u32::from_str_radix(digits, 16).ok()?;
            Some([8, 4, 0].map(|by| ((short >> by & 0xf) * 0x11) as u8))
        }
        6 | 8 => u32::from_str_radix(&digits[..6], 16).ok().map(rgb),
        _ => None,
    }
}

impl Palette {
    /// `accent`, a name or a number
    pub fn read(&self, text: &str) -> Option<Rgb> {
        if text == "accent" {
            return Some(self.accent);
        }
        let named = NAMES.iter().find(|(name, ..)| *name == text);
        named
            .map(|(_, light, dark)| rgb(if self.is_dark { *dark } else { *light }))
            .or_else(|| hex(text))
    }

    /// That of an object, or else the one that people have chosen
    pub fn of(&self, props: &[Prop]) -> Rgb {
        let color = get(props, "color").and_then(|c| self.read(c));
        color.unwrap_or(self.accent)
    }

    /// From a `theme` object. Returns whether it is another one.
    pub fn learn(&mut self, theme: &[Prop]) -> bool {
        let accent = get(theme, "accent").filter(|_| has(theme, "current"));
        let accent = accent.and_then(hex).unwrap_or(self.accent);
        std::mem::replace(&mut self.accent, accent) != accent
    }
}

pub fn class(part: &str, [r, g, b]: Rgb) -> String {
    format!("{part}-[#{r:02x}{g:02x}{b:02x}]")
}

/// What can be read on it
pub fn on([r, g, b]: Rgb) -> &'static str {
    let light = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
    if light > 186.0 {
        "text-black"
    } else {
        "text-white"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers() {
        let palette = Palette {
            accent: [1, 2, 3],
            is_dark: false,
        };
        assert_eq!(palette.read("accent"), Some([1, 2, 3]));
        assert_eq!(palette.read("red"), Some([0xff, 0x3b, 0x30]));
        assert_eq!(palette.read("#abc"), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(palette.read("#01020380"), Some([1, 2, 3]));
        for wrong in ["", "#", "#é12", "#12345", "nothing"] {
            assert_eq!(palette.read(wrong), None, "{wrong}");
        }
        assert_eq!(class("bg", [1, 2, 255]), "bg-[#0102ff]");
        assert_eq!(on([255, 220, 0]), "text-black");
    }
}
