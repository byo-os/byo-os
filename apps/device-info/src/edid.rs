//! What a display says about itself, in the 128 bytes that all of them have.

#[derive(Debug, Default, PartialEq)]
pub struct Edid {
    /// Three letters
    pub maker: String,
    pub name: Option<String>,
    pub serial: Option<String>,
    pub year: Option<u16>,
    /// In centimeters
    pub size: Option<(u8, u8)>,
    /// What it shows best: width, height and how often in a second
    pub mode: Option<(u16, u16, f64)>,
}

fn text(block: &[u8]) -> Option<String> {
    let text = block.split(|b| *b == b'\n').next()?;
    let text = String::from_utf8_lossy(text).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn mode(block: &[u8]) -> Option<(u16, u16, f64)> {
    let part = |low: usize, high: usize, shift: u8| {
        u16::from(block[low]) | (u16::from(block[high] >> shift & 15) << 8)
    };
    let (width, height) = (part(2, 4, 4), part(5, 7, 4));
    let (beside, below) = (part(3, 4, 0), part(6, 7, 0));
    let clock = f64::from(u16::from_le_bytes([block[0], block[1]])) * 10_000.0;
    let all = f64::from(width + beside) * f64::from(height + below);
    (width > 0 && height > 0 && all > 0.0).then_some((width, height, clock / all))
}

impl Edid {
    pub fn read(data: &[u8]) -> Option<Self> {
        const START: [u8; 8] = [0, 255, 255, 255, 255, 255, 255, 0];
        let data = data.get(..128).filter(|d| d.starts_with(&START))?;
        let maker = u16::from_be_bytes([data[8], data[9]]);
        let letter = |shift: u16| char::from(b'A' - 1 + (maker >> shift & 31) as u8);
        let number = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
        let mut edid = Self {
            maker: [10, 5, 0].map(letter).iter().collect(),
            name: None,
            serial: (number != 0).then(|| number.to_string()),
            year: (data[17] > 0).then(|| 1990 + u16::from(data[17])),
            size: (data[21] > 0 && data[22] > 0).then_some((data[21], data[22])),
            mode: None,
        };
        for block in data[54..126].as_chunks::<18>().0 {
            // Without a clock, it isn't a mode but something else, and says what.
            match (&block[..3], block[3]) {
                ([0, 0, _], 0xfc) => edid.name = text(&block[5..]),
                ([0, 0, _], 0xff) => edid.serial = text(&block[5..]).or(edid.serial.take()),
                ([0, 0, _], _) => {}
                _ => edid.mode = edid.mode.or_else(|| mode(block)),
            }
        }
        Some(edid)
    }

    /// From corner to corner, in inches
    pub fn diagonal(&self) -> Option<f64> {
        let (width, height) = self.size?;
        Some(f64::from(width).hypot(f64::from(height)) / 2.54)
    }
}
