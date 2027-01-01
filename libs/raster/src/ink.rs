//! Inks: the colors of a screen that can only show these, and nothing between them.

/// One of them
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ink {
    /// What the screen is told, `0xffrrggbb`
    pub color: u32,
    /// What that looks like, which on paper is less bright than on a screen, so that what is between two inks is mixed right
    pub seen: u32,
}

/// Up to 16 of them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inks {
    all: [Ink; 16],
    count: u8,
}

/// Names of inks that there are in e-ink, and what these look like
const NAMES: [(&str, u32, u32); 12] = [
    ("black", 0x00_0000, 0x00_0000),
    ("white", 0xff_ffff, 0xff_ffff),
    ("red", 0xff_0000, 0xe1_3f30),
    ("yellow", 0xff_ff00, 0xf3_e130),
    ("green", 0x00_ff00, 0x45_aa59),
    ("blue", 0x00_00ff, 0x3f_59bc),
    ("orange", 0xff_8000, 0xe5_7a32),
    ("cyan", 0x00_ffff, 0x3f_a8c0),
    ("magenta", 0xff_00ff, 0xc2_4a8c),
    ("brown", 0x80_4000, 0x7a_4a30),
    ("gray", 0x80_8080, 0x80_8080),
    ("pink", 0xff_80c0, 0xe8_96a8),
];

impl Inks {
    /// There have to be at least two. More than 16 are left out.
    pub fn new(inks: &[Ink]) -> Option<Self> {
        let mut all = [Ink::default(); 16];
        let count = inks.len().min(16);
        all[..count].copy_from_slice(&inks[..count]);
        (count >= 2).then_some(Self {
            all,
            count: count as u8,
        })
    }

    /// Black, white, red, yellow, green and blue, as in e-ink with colored particles
    pub fn six() -> Self {
        Self::named(&NAMES[..6])
    }

    /// The 16 colors of VGA, and of Windows
    pub fn vga() -> Self {
        const COLORS: [u32; 16] = [
            0x00_0000, 0x80_0000, 0x00_8000, 0x80_8000, 0x00_0080, 0x80_0080, 0x00_8080, 0xc0_c0c0,
            0x80_8080, 0xff_0000, 0x00_ff00, 0xff_ff00, 0x00_00ff, 0xff_00ff, 0x00_ffff, 0xff_ffff,
        ];
        let color = |c: u32| Ink {
            color: c | 0xff00_0000,
            seen: c | 0xff00_0000,
        };
        Self {
            all: COLORS.map(color),
            count: 16,
        }
    }

    /// The first set of four colors of CGA: black, cyan, magenta and white
    pub fn cga() -> Self {
        const COLORS: [u32; 4] = [0x00_0000, 0x55_ffff, 0xff_55ff, 0xff_ffff];
        let all = COLORS.map(|c| ("", c, c));
        Self::named(&all)
    }

    fn named(from: &[(&str, u32, u32)]) -> Self {
        let mut all = [Ink::default(); 16];
        for (ink, (_, color, seen)) in all.iter_mut().zip(from) {
            (ink.color, ink.seen) = (color | 0xff00_0000, seen | 0xff00_0000);
        }
        Self {
            all,
            count: from.len().min(16) as u8,
        }
    }

    /// Reads a list such as `black,white,orange`, `#000000,#ffffff,#ff8000`, or `orange=#c8641e`, where the color after `=` is
    /// what someone has measured.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = |text: &str| {
            let digits = text.strip_prefix('#').filter(|t| t.len() == 6)?;
            u32::from_str_radix(digits, 16).ok()
        };
        let ink = |text: &str| {
            let (name, seen) = match text.split_once('=') {
                Some((name, seen)) => (name, Some(hex(seen.trim())?)),
                None => (text, None),
            };
            let name = name.trim();
            let known = NAMES.iter().find(|(n, ..)| *n == name);
            let (color, usual) = match known {
                Some((_, color, usual)) => (*color, *usual),
                None => (hex(name)?, hex(name)?),
            };
            Some(Ink {
                color: color | 0xff00_0000,
                seen: seen.unwrap_or(usual) | 0xff00_0000,
            })
        };
        let all: Option<Vec<Ink>> = text.split(',').map(ink).collect();
        let all = all.filter(|all| all.len() <= 16)?;
        let is_twice = |(i, ink): (usize, &Ink)| all[..i].iter().any(|o| o.color == ink.color);
        if all.iter().enumerate().any(is_twice) {
            return None;
        }
        Self::new(&all)
    }

    pub fn all(&self) -> &[Ink] {
        &self.all[..usize::from(self.count)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let inks = Inks::parse("black, white,orange=#c8641e").unwrap();
        let orange = Ink {
            color: 0xffff_8000,
            seen: 0xffc8_641e,
        };
        assert_eq!(inks.all().len(), 3);
        assert_eq!(inks.all()[2], orange);
        assert_eq!(Inks::parse("#000000,#FFFFFF").unwrap().all().len(), 2);
        let all = NAMES.map(|n| n.0)[..6].join(",");
        assert_eq!(Inks::parse(&all), Some(Inks::six()));
        for wrong in [
            "",
            "black",
            "black,black",
            "black,mauve",
            "black,#12",
            "black,white=red",
        ] {
            assert_eq!(Inks::parse(wrong), None, "{wrong}");
        }
    }
}
