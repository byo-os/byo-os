//! A color that someone is choosing, in all the ways to say it, and what each slider does to it.

use crate::color::{Cmyk, Color, Hsb};
use byo_kit::{tr_later, tr_now};

/// It keeps what gets lost in the color itself, such as the hue of black.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub color: Color,
    pub hsb: Hsb,
    cmyk: Cmyk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Red,
    Green,
    Blue,
    Hue,
    Saturation,
    Brightness,
    Cyan,
    Magenta,
    Yellow,
    Black,
    Gray,
    Alpha,
}

/// What each is called, what it says, in short, and what 1 is shown as
const CHANNELS: [(Channel, &str, &str, &str, f64); 12] = [
    (Channel::Red, "red", tr_later!("Red"), "R", 255.0),
    (Channel::Green, "green", tr_later!("Green"), "G", 255.0),
    (Channel::Blue, "blue", tr_later!("Blue"), "B", 255.0),
    (Channel::Hue, "hue", tr_later!("Hue"), "H", 360.0),
    (
        Channel::Saturation,
        "saturation",
        tr_later!("Saturation"),
        "S",
        100.0,
    ),
    (
        Channel::Brightness,
        "brightness",
        tr_later!("Brightness"),
        "B",
        100.0,
    ),
    (Channel::Cyan, "cyan", tr_later!("Cyan"), "C", 100.0),
    (
        Channel::Magenta,
        "magenta",
        tr_later!("Magenta"),
        "M",
        100.0,
    ),
    (Channel::Yellow, "yellow", tr_later!("Yellow"), "Y", 100.0),
    (Channel::Black, "black", tr_later!("Black"), "K", 100.0),
    (
        Channel::Gray,
        "gray",
        tr_later!("color model", "Gray"),
        "W",
        100.0,
    ),
    (Channel::Alpha, "alpha", tr_later!("Opacity"), "A", 100.0),
];

impl Channel {
    fn about(self) -> (&'static str, &'static str, &'static str, f64) {
        let found = CHANNELS.iter().find(|c| c.0 == self);
        let (_, name, label, short, most) = found.unwrap_or(&CHANNELS[0]);
        (name, label, short, *most)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        CHANNELS.iter().find(|c| c.1 == name).map(|c| c.0)
    }

    pub fn name(self) -> &'static str {
        self.about().0
    }

    pub fn label(self) -> &'static str {
        tr_now!(self.about().1)
    }

    pub fn short(self) -> &'static str {
        self.about().2
    }

    /// What the end of the slider is shown as
    pub fn most(self) -> f64 {
        self.about().3
    }

    /// Those that belong together
    pub fn of_kind(kind: &str) -> &'static [Self] {
        match kind {
            "hsb" => &[Self::Hue, Self::Saturation, Self::Brightness],
            "cmyk" => &[Self::Cyan, Self::Magenta, Self::Yellow, Self::Black],
            "gray" => &[Self::Gray],
            _ => &[Self::Red, Self::Green, Self::Blue],
        }
    }
}

impl From<Color> for Tone {
    fn from(color: Color) -> Self {
        Self {
            color,
            hsb: color.hsb(),
            cmyk: color.cmyk(),
        }
    }
}

impl Tone {
    /// Another color. Gray has no hue, and black no saturation, so they stay what they were.
    pub fn with(self, color: Color) -> Self {
        let mut tone = Self::from(color);
        if tone.hsb.s == 0.0 {
            tone.hsb.h = self.hsb.h;
        }
        if tone.hsb.b == 0.0 {
            tone.hsb.s = self.hsb.s;
        }
        tone
    }

    pub fn with_alpha(mut self, alpha: f64) -> Self {
        self.color.a = alpha;
        self
    }

    pub fn with_hsb(self, hsb: Hsb) -> Self {
        let color = hsb.color().with_alpha(self.color.a);
        Self {
            hsb,
            ..self.with(color)
        }
    }

    fn with_cmyk(self, cmyk: Cmyk) -> Self {
        let color = cmyk.color().with_alpha(self.color.a);
        Self {
            cmyk,
            ..self.with(color)
        }
    }

    /// Where a slider is, from 0 to 1
    pub fn value(&self, channel: Channel) -> f64 {
        match channel {
            Channel::Red => self.color.r,
            Channel::Green => self.color.g,
            Channel::Blue => self.color.b,
            Channel::Hue => self.hsb.h / 360.0,
            Channel::Saturation => self.hsb.s,
            Channel::Brightness => self.hsb.b,
            Channel::Cyan => self.cmyk.c,
            Channel::Magenta => self.cmyk.m,
            Channel::Yellow => self.cmyk.y,
            Channel::Black => self.cmyk.k,
            Channel::Gray => self.color.gray(),
            Channel::Alpha => self.color.a,
        }
    }

    /// With a slider somewhere else
    pub fn moved(self, channel: Channel, to: f64) -> Self {
        let to = to.clamp(0.0, 1.0);
        let (mut color, mut hsb, mut cmyk) = (self.color, self.hsb, self.cmyk);
        match channel {
            Channel::Red => color.r = to,
            Channel::Green => color.g = to,
            Channel::Blue => color.b = to,
            Channel::Alpha => return self.with_alpha(to),
            Channel::Gray => color = Color::new(to, to, to).with_alpha(color.a),
            Channel::Hue => hsb.h = to * 360.0,
            Channel::Saturation => hsb.s = to,
            Channel::Brightness => hsb.b = to,
            Channel::Cyan => cmyk.c = to,
            Channel::Magenta => cmyk.m = to,
            Channel::Yellow => cmyk.y = to,
            Channel::Black => cmyk.k = to,
        }
        match channel {
            Channel::Hue | Channel::Saturation | Channel::Brightness => self.with_hsb(hsb),
            Channel::Cyan | Channel::Magenta | Channel::Yellow | Channel::Black => {
                self.with_cmyk(cmyk)
            }
            _ => self.with(color),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(text: &str) -> Tone {
        Color::parse(text).unwrap().into()
    }

    #[test]
    fn sliders_go_where_they_are_put() {
        for (channel, name, ..) in CHANNELS {
            assert_eq!(Channel::from_name(name), Some(channel));
            let moved = tone("#3366cc80").moved(channel, 0.4);
            assert!((moved.value(channel) - 0.4).abs() < 1e-6, "{name}");
            let is_same = moved.color.a == tone("#3366cc80").color.a;
            assert_eq!(is_same, channel != Channel::Alpha, "{name}");
        }
        assert_eq!(Channel::from_name("r"), None);
    }

    #[test]
    fn nothing_is_lost_in_the_dark() {
        let blue = tone("#0000ff");
        let black = blue.moved(Channel::Brightness, 0.0);
        assert_eq!(black.color.hex(), "#000000");
        let back = black.moved(Channel::Brightness, 1.0);
        assert_eq!(back.color.hex(), "#0000ff");
        let gray = blue.with(Color::new(0.5, 0.5, 0.5));
        assert_eq!(gray.hsb.h, 240.0);
        let black = blue.moved(Channel::Black, 1.0);
        assert_eq!(black.moved(Channel::Black, 0.0).color.hex(), "#0000ff");
    }
}
