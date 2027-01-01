//! What the compositor answers to `?screenshot`, and files made of it.

use std::io;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::props::{get, number};
use byo_kit::tr;

/// More than any screen has
const MAX_SIZE: u32 = 32_768;
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Where a picture is, and what it is like. It has to be read soon.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    path: String,
    pub width: u32,
    pub height: u32,
    stride: usize,
    has_alpha: bool,
    /// How many pixels there are for a logical one
    pub scale: f64,
    /// When it was on the screen, to ask for the next one
    pub time: String,
}

impl Shared {
    pub fn parse(props: &[Prop]) -> Result<Self, String> {
        if let Some(error) = get(props, "error") {
            return Err(match error {
                "locked" => tr!("The screen is locked").to_owned(),
                "not-found" => tr!("The window is no longer open").to_owned(),
                "unhandled" | "not-allowed" => {
                    tr!("byo-capture isn’t allowed to capture the screen. It requires the profile “screen”.")
                        .to_owned()
                }
                other => tr!("The screen couldn’t be captured: {error}", error = other),
            });
        }
        let side = |name| {
            let size = number(props, name).filter(|n| *n >= 1.0 && *n <= f64::from(MAX_SIZE));
            size.map(|n| n as u32)
        };
        let read = || {
            let (width, height) = (side("width")?, side("height")?);
            let stride = number(props, "stride")? as usize;
            let has_alpha = match get(props, "format")? {
                "xrgb8888" => false,
                "argb8888" => true,
                _ => return None,
            };
            Some(Self {
                path: get(props, "path")?.to_owned(),
                width,
                height,
                stride: Some(stride).filter(|s| *s >= width as usize * 4)?,
                has_alpha,
                scale: number(props, "scale").filter(|s| *s > 0.0).unwrap_or(1.0),
                time: get(props, "time").unwrap_or_default().to_owned(),
            })
        };
        read().ok_or_else(|| tr!("The screen couldn’t be captured: invalid response").to_owned())
    }

    /// Blue, green, red and alpha of each pixel, without gaps between the rows
    pub fn pixels(&self) -> io::Result<Vec<u8>> {
        let data = byo::memory::read(&self.path, MAX_BYTES)?;
        let row = self.width as usize * 4;
        // The last row doesn't have to be complete.
        if data.len() < self.stride * (self.height as usize - 1) + row {
            return Err(io::Error::other(tr!("the image is incomplete")));
        }
        if self.stride == row {
            let mut data = data;
            data.truncate(row * self.height as usize);
            return Ok(data);
        }
        let rows = data.chunks(self.stride).take(self.height as usize);
        Ok(rows.flat_map(|r| &r[..row]).copied().collect())
    }

    pub fn read(&self) -> io::Result<Picture> {
        let pixels = self.pixels()?;
        Ok(from_bgra(&pixels, self.width, self.height, self.has_alpha))
    }
}

/// Red, green and blue as they are, not multiplied with alpha as in the compositor
pub fn from_bgra(pixels: &[u8], width: u32, height: u32, has_alpha: bool) -> Picture {
    let color = |c: u8, a: u8| match a {
        0 => 0,
        255 => c,
        a => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
    };
    let pixels = pixels.as_chunks::<4>().0.iter();
    let rgba = pixels.flat_map(|[b, g, r, a]| {
        let a = if has_alpha { *a } else { 255 };
        [color(*r, a), color(*g, a), color(*b, a), a]
    });
    Picture {
        width,
        height,
        rgba: rgba.collect(),
    }
}

/// As a file. It says how large the pixels are, so that a picture of a sharp screen isn't shown
/// larger than it was there.
pub fn to_png(picture: &Picture, scale: f64) -> Result<Vec<u8>, png::EncodingError> {
    let is_opaque = picture.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, picture.width, picture.height);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_color(match is_opaque {
        true => png::ColorType::Rgb,
        false => png::ColorType::Rgba,
    });
    // 72 logical pixels are an inch on a Mac.
    let density = (72.0 * scale / 0.0254).round() as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: density,
        yppu: density,
        unit: png::Unit::Meter,
    }));
    let mut writer = encoder.write_header()?;
    if is_opaque {
        let pixels = picture.rgba.as_chunks::<4>().0.iter();
        let rgb: Vec<u8> = pixels.flat_map(|[r, g, b, _]| [*r, *g, *b]).collect();
        writer.write_image_data(&rgb)?;
    } else {
        writer.write_image_data(&picture.rgba)?;
    }
    writer.finish()?;
    Ok(file)
}

/// Red in a ring, for the menu bar while something is recorded
pub fn sign() -> Picture {
    const SIZE: u32 = 40;
    let middle = f64::from(SIZE) / 2.0;
    // How much of a pixel is closer to the middle than this
    let inside = |distance: f64, radius: f64| (radius - distance + 0.5).clamp(0.0, 1.0);
    let pixel = |i: u32| {
        let (x, y) = (f64::from(i % SIZE) + 0.5, f64::from(i / SIZE) + 0.5);
        let distance = (x - middle).hypot(y - middle);
        let ring = inside(distance, 18.0) - inside(distance, 14.5);
        let alpha = (ring + inside(distance, 10.5)).min(1.0);
        [255, 69, 58, (alpha * 255.0).round() as u8]
    };
    Picture {
        width: SIZE,
        height: SIZE,
        rgba: (0..SIZE * SIZE).flat_map(pixel).collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use byo_kit::out::val;

    use super::*;

    #[test]
    fn answers_with_gaps_between_rows() {
        let path = std::env::temp_dir().join(format!("byo-capture-rows-{}", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        // Two rows of one pixel, and four bytes between them
        file.write_all(&[1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0])
            .unwrap();
        let props = [
            val("path", path.to_str().unwrap()),
            val("width", "1"),
            val("height", "2"),
            val("stride", "8"),
            val("format", "xrgb8888"),
            val("scale", "2"),
            val("time", "123"),
        ];
        let shared = Shared::parse(&props).unwrap();
        assert_eq!(shared.pixels().unwrap(), [1, 2, 3, 0, 4, 5, 6, 0]);
        let picture = shared.read().unwrap();
        assert_eq!(picture.rgba, [3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!((shared.scale, &*shared.time), (2.0, "123"));
        std::fs::remove_file(&path).unwrap();
        assert!(shared.pixels().is_err());
        let error = Shared::parse(&[val("error", "locked")]).unwrap_err();
        assert!(error.contains("locked"), "{error}");
        assert!(Shared::parse(&props[..5]).is_ok());
        assert!(Shared::parse(&props[..4]).is_err());
    }

    #[test]
    fn colors_that_were_multiplied() {
        let half = from_bgra(&[0, 64, 128, 128, 7, 7, 7, 0], 2, 1, true);
        assert_eq!(half.rgba, [255, 128, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn files_say_how_large_pixels_are() {
        let read = |data: Vec<u8>| {
            let reader = png::Decoder::new(io::Cursor::new(data))
                .read_info()
                .unwrap();
            let info = reader.info();
            (info.color_type, info.pixel_dims.unwrap().xppu, info.width)
        };
        let mut picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };
        let file = to_png(&picture, 2.0).unwrap();
        assert_eq!(read(file), (png::ColorType::Rgb, 5669, 1));
        picture.rgba[3] = 100;
        let file = to_png(&picture, 1.0).unwrap();
        assert_eq!(read(file), (png::ColorType::Rgba, 2835, 1));
    }
}
