//! Icons in the accent color: all colors in them get its hue.
//!
//! This is done in Oklab, where colors that look as light as each other are. In others, a yellow
//! folder and the blue arrow on it would become the same color.

/// The blue of our symbols
const BLUE: [u8; 3] = [0x3b, 0x82, 0xf6];

/// How to get from the blue of our symbols to the accent color
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint {
    /// The direction of its hue
    hue: [f32; 2],
    /// Black and white stay as they are, and what is between gets lighter or darker.
    light: f32,
    /// How much more colorful it is
    chroma: f32,
    accent: [u8; 3],
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Tint {
    /// `None` if it isn't a color, as `multicolor`, with which icons stay as they are
    pub fn new(accent: &str) -> Option<Self> {
        let hex = accent.strip_prefix('#').filter(|h| h.len() == 6)?;
        let all = u32::from_str_radix(hex, 16).ok()?;
        let rgb = [(all >> 16) as u8, (all >> 8) as u8, all as u8];
        let ([light, a, b], [old_light, old_a, old_b]) = (to_oklab(rgb), to_oklab(BLUE));
        let chroma = a.hypot(b);
        Some(Self {
            hue: [a / chroma.max(1e-6), b / chroma.max(1e-6)],
            // An accent that is almost black or white shouldn't make all of an icon that.
            light: light.clamp(0.35, 0.85).ln() / old_light.ln(),
            chroma: chroma / old_a.hypot(old_b),
            accent: rgb,
        })
    }

    /// What our blue becomes
    pub fn name(self) -> String {
        hex(self.accent)
    }

    /// Without a tint
    pub fn usual() -> String {
        hex(BLUE)
    }

    pub fn apply(self, rgba: &mut [u8]) {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let [r, g, b, alpha] = *pixel;
            if alpha > 0 {
                let [r, g, b] = self.color([r, g, b]);
                *pixel = [r, g, b, alpha];
            }
        }
    }

    fn color(self, rgb: [u8; 3]) -> [u8; 3] {
        let [light, a, b] = to_oklab(rgb);
        let light = light.clamp(0.0, 1.0).powf(self.light);
        let chroma = a.hypot(b) * self.chroma;
        let most = self.most_chroma(light, chroma);
        // Yellow is colorful where it is almost as light as white, which others aren't. So what is
        // that light gets darker for some of the color that there would be no room for.
        let share = ((light - 0.65) / 0.2).clamp(0.0, 1.0);
        let light = light - (chroma - most) * share;
        self.linear(light, self.most_chroma(light, chroma))
            .map(to_srgb)
    }

    fn linear(self, light: f32, chroma: f32) -> [f32; 3] {
        to_linear([light, self.hue[0] * chroma, self.hue[1] * chroma])
    }

    /// Not all hues can be as colorful when they are this light.
    fn most_chroma(self, light: f32, wanted: f32) -> f32 {
        let fits = |chroma| {
            let rgb = self.linear(light, chroma);
            rgb.iter().all(|c| (-0.001..=1.001).contains(c))
        };
        if fits(wanted) {
            return wanted;
        }
        let (mut least, mut most) = (0.0, wanted);
        for _ in 0..10 {
            let middle = (least + most) / 2.0;
            match fits(middle) {
                true => least = middle,
                false => most = middle,
            }
        }
        least
    }
}

fn to_srgb(c: f32) -> u8 {
    let c = match c.clamp(0.0, 1.0) {
        c if c <= 0.003_130_8 => c * 12.92,
        c => 1.055 * c.powf(1.0 / 2.4) - 0.055,
    };
    (c * 255.0).round() as u8
}

fn to_oklab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| match f32::from(c) / 255.0 {
        c if c <= 0.040_45 => c / 12.92,
        c => ((c + 0.055) / 1.055).powf(2.4),
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn to_linear([light, a, b]: [f32; 3]) -> [f32; 3] {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn blue_becomes_the_accent() {
        for accent in [
            BLUE,
            [0xec, 0x48, 0x99],
            [0x22, 0xc5, 0x5e],
            [0x71, 0x71, 0x7a],
        ] {
            let [r, g, b] = accent;
            let tint = Tint::new(&format!("#{r:02x}{g:02x}{b:02x}")).unwrap();
            let new = tint.color(BLUE);
            assert!(is_near(new, accent), "{accent:?} {new:?}");
        }
    }

    #[test]
    fn all_colors_get_the_hue_but_stay_apart() {
        let tint = Tint::new("#ec4899").unwrap();
        // The yellow of a folder, and an arrow on it
        let (folder, arrow) = (tint.color([255, 222, 90]), tint.color(BLUE));
        assert!(folder[0] > folder[1] && folder[2] > folder[1], "{folder:?}");
        assert!(folder[1] > arrow[1] + 50, "{folder:?} {arrow:?}");
        // Gray, black and white have no hue, and what can't be seen stays.
        assert!(is_near(tint.color([255; 3]), [255; 3]));
        assert!(is_near(tint.color([0; 3]), [0; 3]));
        let mut nothing = [1, 2, 255, 0];
        tint.apply(&mut nothing);
        assert_eq!(nothing, [1, 2, 255, 0]);
    }

    #[test]
    fn what_is_no_color_does_nothing() {
        for accent in ["multicolor", "blue", "", "#12", "#ééé"] {
            assert_eq!(Tint::new(accent), None, "{accent}");
        }
    }
}
