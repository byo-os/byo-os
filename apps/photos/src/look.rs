//! What someone has changed about a picture, and how it looks with that. The picture itself stays as it is: a [`Recipe`] is a few
//! numbers, and is applied to the original each time.

use std::fmt::Write as _;

use byo_kit::icons::Picture;
use byo_kit::tr_later;

/// What can be turned up and down, from -100 to 100: its name in files, and what it is called
pub const VALUES: [(&str, &str); 7] = [
    // Translators: A slider that makes a photo brighter or darker
    ("exposure", tr_later!("Exposure")),
    ("contrast", tr_later!("Contrast")),
    ("highlights", tr_later!("Highlights")),
    // Translators: A slider that changes how light the dark parts of a photo are
    ("shadows", tr_later!("Shadows")),
    ("saturation", tr_later!("Saturation")),
    ("warmth", tr_later!("Warmth")),
    // Translators: A slider that makes a photo more green or more purple
    ("tint", tr_later!("Tint")),
];
const EXPOSURE: usize = 0;
const CONTRAST: usize = 1;
const HIGHLIGHTS: usize = 2;
const SHADOWS: usize = 3;
const SATURATION: usize = 4;
const WARMTH: usize = 5;
const TINT: usize = 6;

pub type Values = [i32; VALUES.len()];

/// How far a picture can be straightened, in degrees
pub const STEEPEST: f64 = 45.0;

/// All of a picture
pub const WHOLE: Crop = Crop {
    x: 0.0,
    y: 0.0,
    width: 1.0,
    height: 1.0,
};

/// A part of the upright picture, from 0 to 1
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub struct Filter {
    pub name: &'static str,
    pub label: &'static str,
    /// Times how much there is
    saturation: f32,
    contrast: f32,
    /// How bright black is
    lift: f32,
    /// Times how much red, green and blue there is in the end
    tone: [f32; 3],
}

const fn filter(
    name: &'static str,
    label: &'static str,
    saturation: f32,
    contrast: f32,
    lift: f32,
    tone: [f32; 3],
) -> Filter {
    Filter {
        name,
        label,
        saturation,
        contrast,
        lift,
        tone,
    }
}

pub static FILTERS: [Filter; 9] = [
    filter(
        "none",
        // Translators: A photo without a filter
        tr_later!("Original"),
        1.0,
        0.0,
        0.0,
        [1.0, 1.0, 1.0],
    ),
    filter(
        "vivid",
        // Translators: A filter that makes the colors of photos stronger
        tr_later!("Vivid"),
        1.35,
        0.35,
        0.0,
        [1.0, 1.0, 1.0],
    ),
    // Translators: A filter that makes photos more yellow
    filter("warm", tr_later!("Warm"), 1.1, 0.1, 0.0, [1.06, 1.0, 0.88]),
    // Translators: A filter that makes colors more blue, the opposite of Warm
    filter("cool", tr_later!("Cool"), 1.0, 0.1, 0.0, [0.9, 0.99, 1.07]),
    filter(
        "fade",
        tr_later!("photo", "Fade"),
        0.75,
        -0.2,
        0.09,
        [1.0, 0.99, 0.96],
    ),
    filter(
        "dramatic",
        // Translators: A filter for photos
        tr_later!("Dramatic"),
        0.7,
        0.8,
        0.0,
        [1.0, 1.0, 1.0],
    ),
    filter("mono", tr_later!("Mono"), 0.0, 0.0, 0.0, [1.0, 1.0, 1.0]),
    // Translators: A black and white look with much contrast, as in old films
    filter("noir", tr_later!("Noir"), 0.0, 0.9, 0.0, [1.0, 1.0, 1.0]),
    filter(
        "sepia",
        tr_later!("Sepia"),
        0.0,
        0.05,
        0.03,
        [1.0, 0.86, 0.67],
    ),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    /// Quarters to the right
    pub turns: u8,
    /// Left and right are swapped, after it was turned.
    pub is_flipped: bool,
    /// Degrees to the right, on top of that. It is enlarged so that there are no empty corners.
    pub angle: f64,
    pub crop: Crop,
    /// Which one of [`FILTERS`]
    pub filter: usize,
    pub values: Values,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            turns: 0,
            is_flipped: false,
            angle: 0.0,
            crop: WHOLE,
            filter: 0,
            values: Values::default(),
        }
    }
}

impl Recipe {
    pub fn is_nothing(&self) -> bool {
        *self == Self::default()
    }

    /// Turn what one sees to the right.
    pub fn turn(&mut self) {
        // A mirrored picture turns the other way.
        self.turns = (self.turns + if self.is_flipped { 3 } else { 1 }) % 4;
        let c = self.crop;
        self.crop = Crop {
            x: 1.0 - c.y - c.height,
            y: c.x,
            width: c.height,
            height: c.width,
        };
    }

    pub fn flip(&mut self) {
        self.is_flipped = !self.is_flipped;
        self.angle = -self.angle + 0.0;
        self.crop.x = 1.0 - self.crop.x - self.crop.width;
    }

    /// How large it is without the crop, for an original of this size
    pub fn upright(&self, width: u32, height: u32) -> (f64, f64) {
        match self.turns % 2 {
            0 => (f64::from(width), f64::from(height)),
            _ => (f64::from(height), f64::from(width)),
        }
    }

    /// How large it is in the end
    pub fn size(&self, width: u32, height: u32) -> (f64, f64) {
        let (width, height) = self.upright(width, height);
        let side = |length: f64| length.round().max(1.0);
        (
            side(width * self.crop.width),
            side(height * self.crop.height),
        )
    }

    /// In one line
    pub fn write(&self) -> String {
        let mut text = String::new();
        let mut add = |name: &str, value: &str| {
            let space = if text.is_empty() { "" } else { " " };
            let _ = write!(text, "{space}{name}={value}");
        };
        if self.turns != 0 {
            add("turns", &self.turns.to_string());
        }
        if self.is_flipped {
            add("flipped", "1");
        }
        if self.angle != 0.0 {
            add("angle", &self.angle.to_string());
        }
        if self.crop != WHOLE {
            let c = self.crop;
            let crop = format!("{},{},{},{}", c.x, c.y, c.width, c.height);
            add("crop", &crop);
        }
        if self.filter != 0 {
            add("filter", FILTERS[self.filter].name);
        }
        for (value, (name, _)) in self.values.iter().zip(VALUES) {
            if *value != 0 {
                add(name, &value.to_string());
            }
        }
        text
    }

    /// Anything that makes no sense is left out.
    pub fn read(text: &str) -> Self {
        let mut recipe = Self::default();
        for (name, value) in text.split(' ').filter_map(|w| w.split_once('=')) {
            let number = value.parse::<f64>().ok().filter(|n| n.is_finite());
            match (name, number) {
                ("turns", Some(n)) => recipe.turns = n.rem_euclid(4.0) as u8,
                ("flipped", _) => recipe.is_flipped = true,
                ("angle", Some(n)) => recipe.angle = n.clamp(-STEEPEST, STEEPEST),
                ("crop", _) => recipe.crop = read_crop(value).unwrap_or(WHOLE),
                ("filter", _) => {
                    let at = FILTERS.iter().position(|f| f.name == value);
                    recipe.filter = at.unwrap_or(0);
                }
                (_, Some(n)) => {
                    if let Some(at) = VALUES.iter().position(|(v, _)| *v == name) {
                        recipe.values[at] = n.clamp(-100.0, 100.0) as i32;
                    }
                }
                _ => {}
            }
        }
        recipe
    }
}

fn read_crop(text: &str) -> Option<Crop> {
    let numbers = text.split(',').map(|n| n.parse::<f64>().ok());
    let numbers: Vec<f64> = numbers.collect::<Option<_>>()?;
    let [x, y, width, height] = numbers[..] else {
        return None;
    };
    // A bit more than 1 can come from rounding.
    let fits = |at: f64, length: f64| at >= 0.0 && length > 0.0 && at + length < 1.0001;
    (fits(x, width) && fits(y, height)).then_some(Crop {
        x,
        y,
        width,
        height,
    })
}

/// Where a pixel of the result comes from: `x' = a x + b y + c`, and the same for `y'`
#[derive(Debug, Clone, Copy)]
struct Way([f64; 6]);

impl Way {
    fn new(recipe: &Recipe, source: (u32, u32), to: (u32, u32)) -> Self {
        let (width, height) = recipe.upright(source.0, source.1);
        let c = recipe.crop;
        let (sin, cos) = recipe.angle.to_radians().sin_cos();
        // As much larger as it takes to have no empty corners
        let wide = cos + sin.abs() * (height / width).max(width / height);
        let place = |x: f64, y: f64| {
            // From the middle of the upright picture
            let x = ((c.x + (x + 0.5) / f64::from(to.0) * c.width) - 0.5) * width;
            let y = ((c.y + (y + 0.5) / f64::from(to.1) * c.height) - 0.5) * height;
            let (x, y) = ((x * cos + y * sin) / wide, (y * cos - x * sin) / wide);
            let mut at = (if recipe.is_flipped { -x } else { x }, y);
            for _ in 0..recipe.turns {
                at = (at.1, -at.0);
            }
            let half = |side: u32| f64::from(side) / 2.0 - 0.5;
            (at.0 + half(source.0), at.1 + half(source.1))
        };
        let (start, right, down) = (place(0.0, 0.0), place(1.0, 0.0), place(0.0, 1.0));
        Self([
            right.0 - start.0,
            down.0 - start.0,
            start.0,
            right.1 - start.1,
            down.1 - start.1,
            start.1,
        ])
    }

    fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + b * y + c, d * x + e * y + f)
    }
}

/// More contrast is an S around the middle. It never gets darker where it should get brighter.
fn contrast(x: f32, by: f32) -> f32 {
    x + by * 0.5 * (x - 0.5) * 4.0 * x * (1.0 - x)
}

/// Change mostly what is dark.
fn lighten(x: f32, by: f32) -> f32 {
    let strength = if by > 0.0 { 2.0 * by } else { 0.9 * by };
    x + strength * x * (1.0 - x).powi(3)
}

/// What becomes of each level of red, green and blue, before and after the colors are mixed
struct Tables {
    before: [[f32; 256]; 3],
    saturation: f32,
    after: [[u8; 256]; 3],
}

impl Tables {
    fn new(recipe: &Recipe) -> Self {
        let value = |at: usize| recipe.values[at] as f32 / 100.0;
        let filter = &FILTERS[recipe.filter.min(FILTERS.len() - 1)];
        let (warmth, tint) = (value(WARMTH), value(TINT));
        let gains = [1.0 + 0.2 * warmth, 1.0 - 0.15 * tint, 1.0 - 0.2 * warmth];
        let light = 2f32.powf(value(EXPOSURE) * 1.5);
        let before = gains.map(|gain| {
            std::array::from_fn(|level| {
                let x = level as f32 / 255.0;
                // Light adds up without the gamma of the screen.
                let x = ((x * gain).powf(2.2) * light).powf(1.0 / 2.2).min(1.0);
                let x = lighten(x, value(SHADOWS));
                let x = 1.0 - lighten(1.0 - x, -value(HIGHLIGHTS));
                (contrast(x, value(CONTRAST)) * 255.0).clamp(0.0, 255.0)
            })
        });
        let after = filter.tone.map(|tone| {
            std::array::from_fn(|level| {
                let x = contrast(level as f32 / 255.0, filter.contrast);
                let x = (filter.lift + x * (1.0 - filter.lift)) * tone;
                (x * 255.0).round().clamp(0.0, 255.0) as u8
            })
        });
        Self {
            before,
            saturation: filter.saturation * (1.0 + value(SATURATION)),
            after,
        }
    }

    fn apply(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let [r, g, b] = [(0, r), (1, g), (2, b)].map(|(c, v)| self.before[c][usize::from(v)]);
        let gray = 0.299 * r + 0.587 * g + 0.114 * b;
        let mix = |c: usize, v: f32| {
            let v = gray + (v - gray) * self.saturation;
            self.after[c][(v + 0.5).clamp(0.0, 255.0) as usize]
        };
        [mix(0, r), mix(1, g), mix(2, b)]
    }
}

/// How the four bytes of a pixel are written
#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    /// Red, green, blue and alpha, as in files
    Rgba,
    /// Blue, green, red and alpha, multiplied by that, as in a `buffer`
    Bgra,
}

/// Draw a picture with all that was changed, as large as `to`, which has four bytes for each pixel.
pub fn draw(source: &Picture, recipe: &Recipe, size: (u32, u32), order: Order, to: &mut [u8]) {
    let stride = size.0 as usize * 4;
    if source.width == 0 || source.height == 0 || stride == 0 {
        return;
    }
    let way = Way::new(recipe, (source.width, source.height), size);
    let tables = Tables::new(recipe);
    let threads = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .min(8);
    let rows = (size.1 as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (n, part) in to.chunks_mut(rows * stride).enumerate() {
            let (way, tables) = (&way, &tables);
            scope.spawn(move || {
                for (y, row) in part.chunks_exact_mut(stride).enumerate() {
                    let y = (n * rows + y) as f64;
                    for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let (sx, sy) = way.at(x as f64, y);
                        let [r, g, b, a] = pick(source, sx, sy);
                        let [r, g, b] = tables.apply([r, g, b]);
                        *pixel = match (order, a) {
                            (Order::Rgba, a) => [r, g, b, a],
                            (Order::Bgra, 255) => [b, g, r, 255],
                            (Order::Bgra, a) => {
                                let times = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
                                [times(b), times(g), times(r), a]
                            }
                        };
                    }
                }
            });
        }
    });
}

/// The color between four pixels
fn pick(source: &Picture, x: f64, y: f64) -> [u8; 4] {
    let (width, height) = (source.width as usize, source.height as usize);
    let (x, y) = (
        x.clamp(0.0, (width - 1) as f64),
        y.clamp(0.0, (height - 1) as f64),
    );
    let (left, top) = (x as usize, y as usize);
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let at = (y * width + x) * 4;
        [
            source.rgba[at],
            source.rgba[at + 1],
            source.rgba[at + 2],
            source.rgba[at + 3],
        ]
    };
    // In parts of 256. Nothing is lost if a picture is only turned.
    let right_part = ((x - left as f64) * 256.0).round() as u32;
    let lower_part = ((y - top as f64) * 256.0).round() as u32;
    if right_part == 0 && lower_part == 0 {
        return pixel(left, top);
    }
    let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
    let corners = [
        (pixel(left, top), (256 - right_part) * (256 - lower_part)),
        (pixel(right, top), right_part * (256 - lower_part)),
        (pixel(left, bottom), (256 - right_part) * lower_part),
        (pixel(right, bottom), right_part * lower_part),
    ];
    std::array::from_fn(|c| {
        let sum: u32 = corners.iter().map(|(p, part)| u32::from(p[c]) * part).sum();
        ((sum + 32768) >> 16) as u8
    })
}

/// In its full size
pub fn finish(source: &Picture, recipe: &Recipe) -> Picture {
    let (width, height) = recipe.size(source.width, source.height);
    let (width, height) = (width as u32, height as u32);
    let mut rgba = vec![0; width as usize * height as usize * 4];
    draw(source, recipe, (width, height), Order::Rgba, &mut rgba);
    Picture {
        width,
        height,
        rgba,
    }
}

/// Smaller by a whole number, so that the longer side has about `size` pixels, but not fewer
pub fn smaller(source: &Picture, size: u32) -> Picture {
    let by = (source.width.max(source.height) / size.max(1)).max(1) as usize;
    let (width, height) = (source.width as usize / by, source.height as usize / by);
    if by == 1 || width == 0 || height == 0 {
        return source.clone();
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    let count = (by * by) as u32;
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0u32; 4];
            for row in 0..by {
                let start = ((y * by + row) * source.width as usize + x * by) * 4;
                for pixel in source.rgba[start..start + by * 4].as_chunks::<4>().0 {
                    for (sum, value) in sums.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
            rgba.extend(sums.map(|s| ((s + count / 2) / count) as u8));
        }
    }
    Picture {
        width: width as u32,
        height: height as u32,
        rgba,
    }
}

/// What makes the most of a picture: it uses all levels between black and white, and shows what is in the dark.
pub fn enhance(picture: &Picture) -> Values {
    let mut levels = [0u32; 256];
    for [r, g, b, _] in picture.rgba.as_chunks::<4>().0 {
        let gray = 0.299 * f32::from(*r) + 0.587 * f32::from(*g) + 0.114 * f32::from(*b);
        levels[gray as usize] += 1;
    }
    let count: u32 = levels.iter().sum();
    // The level that this part of all pixels is below
    let below = |part: f32| {
        let mut left = (count as f32 * part) as i64;
        let found = levels.iter().position(|n| {
            left -= i64::from(*n);
            left < 0
        });
        found.unwrap_or(255) as f32 / 255.0
    };
    let (dark, middle, bright) = (below(0.01), below(0.5), below(0.99));
    let mut values = Values::default();
    if count == 0 || bright < 0.02 {
        return values;
    }
    let stops = (0.97 / bright).powf(2.2).log2();
    let share = |part: f32, most: f32| (part.clamp(0.0, 1.0) * most).round() as i32;
    values[EXPOSURE] = share(stops / 1.5, 60.0);
    values[CONTRAST] = share(dark * 2.0 + (0.7 - (bright - dark)), 50.0);
    values[SHADOWS] = share((0.42 - middle) * 3.0, 50.0);
    values[HIGHLIGHTS] = -share((middle - 0.6) * 3.0, 40.0);
    values[SATURATION] = 10;
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gray pixels, each with its own level
    fn picture(width: u32, height: u32) -> Picture {
        let level = |n: u32| [n as u8 * 10, n as u8 * 10, n as u8 * 10, 255];
        Picture {
            width,
            height,
            rgba: (0..width * height).flat_map(level).collect(),
        }
    }

    fn levels(picture: &Picture) -> Vec<u8> {
        picture.rgba.iter().step_by(4).map(|l| l / 10).collect()
    }

    #[test]
    fn nothing_changes_nothing() {
        let picture = picture(5, 4);
        assert_eq!(finish(&picture, &Recipe::default()), picture);
        // All levels stay as they are.
        let tables = Tables::new(&Recipe::default());
        for level in 0..=255 {
            assert_eq!(
                tables.apply([level, 255 - level, 7]),
                [level, 255 - level, 7]
            );
        }
    }

    #[test]
    fn turning_and_mirroring() {
        // 0 1 2
        // 3 4 5
        let picture = picture(3, 2);
        let mut recipe = Recipe::default();
        recipe.turn();
        let turned = finish(&picture, &recipe);
        assert_eq!((turned.width, turned.height), (2, 3));
        assert_eq!(levels(&turned), [3, 0, 4, 1, 5, 2]);
        recipe.flip();
        assert_eq!(levels(&finish(&picture, &recipe)), [0, 3, 1, 4, 2, 5]);
        // It turns to the right, as one sees it.
        recipe.turn();
        assert_eq!(levels(&finish(&picture, &recipe)), [2, 1, 0, 5, 4, 3]);
        recipe.turn();
        recipe.turn();
        recipe.turn();
        recipe.flip();
        assert_eq!(levels(&finish(&picture, &recipe)), [3, 0, 4, 1, 5, 2]);
    }

    #[test]
    fn cropping() {
        let picture = picture(4, 4);
        let crop = Crop {
            x: 0.25,
            y: 0.0,
            width: 0.5,
            height: 0.25,
        };
        let mut recipe = Recipe {
            crop,
            ..Recipe::default()
        };
        assert_eq!(levels(&finish(&picture, &recipe)), [1, 2]);
        // The same pixels, wherever they go
        recipe.turn();
        assert_eq!(levels(&finish(&picture, &recipe)), [1, 2]);
        recipe.flip();
        let flipped = finish(&picture, &recipe);
        assert_eq!((flipped.width, levels(&flipped)), (1, vec![1, 2]));
    }

    #[test]
    fn straightened_without_empty_corners() {
        for (width, height) in [(300, 200), (200, 300), (100, 100)] {
            for angle in [-45.0, -10.0, 3.0, 45.0] {
                for turns in 0..4 {
                    let recipe = Recipe {
                        angle,
                        turns,
                        ..Recipe::default()
                    };
                    let (w, h) = recipe.size(width, height);
                    let way = Way::new(&recipe, (width, height), (w as u32, h as u32));
                    for (x, y) in [
                        (0.0, 0.0),
                        (w - 1.0, 0.0),
                        (0.0, h - 1.0),
                        (w - 1.0, h - 1.0),
                    ] {
                        let (x, y) = way.at(x, y);
                        let is_in = |n: f64, side: u32| n >= -0.51 && n <= f64::from(side) - 0.49;
                        assert!(is_in(x, width) && is_in(y, height), "{angle} {x} {y}");
                    }
                }
            }
        }
        // To the right: what is at the top in the middle goes right.
        let recipe = Recipe {
            angle: 10.0,
            ..Recipe::default()
        };
        let way = Way::new(&recipe, (100, 100), (100, 100));
        assert!(way.at(49.5, 0.0).0 < 49.5);
    }

    #[test]
    fn light_and_colors() {
        let with = |at: usize, value: i32, color: [u8; 3]| {
            let mut recipe = Recipe::default();
            recipe.values[at] = value;
            Tables::new(&recipe).apply(color)
        };
        let gray = [100; 3];
        assert!(with(EXPOSURE, 50, gray)[0] > 100 && with(EXPOSURE, -50, gray)[0] < 100);
        assert_eq!(with(CONTRAST, 100, [0, 0, 0]), [0, 0, 0]);
        assert_eq!(with(CONTRAST, 100, [255; 3]), [255; 3]);
        assert!(with(SHADOWS, 100, [50; 3])[0] > 70);
        assert!(with(HIGHLIGHTS, -100, [200; 3])[0] < 180);
        assert_eq!(with(SATURATION, -100, [255, 0, 0]), [76; 3]);
        let warm = with(WARMTH, 100, gray);
        assert!(warm[0] > 100 && warm[2] < 100);
        let green = with(TINT, -100, gray);
        assert!(green[1] > green[0]);
        // Brighter stays brighter, whatever someone does.
        for at in 0..VALUES.len() {
            for value in [-100, 100] {
                let all: Vec<_> = (0..=255).map(|l| with(at, value, [l; 3])[1]).collect();
                assert!(all.is_sorted(), "{} {value}", VALUES[at].0);
            }
        }
        for (filter, known) in FILTERS.iter().enumerate() {
            let recipe = Recipe {
                filter,
                ..Recipe::default()
            };
            let tables = Tables::new(&recipe);
            let all: Vec<_> = (0..=255).map(|l| tables.apply([l; 3])[0]).collect();
            assert!(all.is_sorted(), "{}", known.name);
        }
    }

    #[test]
    fn written_and_read() {
        let mut recipe = Recipe {
            turns: 3,
            is_flipped: true,
            angle: -2.5,
            filter: 7,
            ..Recipe::default()
        };
        recipe.crop = Crop {
            x: 0.1,
            y: 0.2,
            width: 0.30000000000000004,
            height: 0.8,
        };
        recipe.values[EXPOSURE] = -20;
        recipe.values[TINT] = 100;
        assert_eq!(Recipe::read(&recipe.write()), recipe);
        assert_eq!(Recipe::default().write(), "");
        assert!(Recipe::read("").is_nothing());
        let wrong = "turns=x crop=0,0,2,1 crop=1 filter=x angle=NaN exposure=9999 what=1 z";
        let mut expected = Recipe::default();
        expected.values[EXPOSURE] = 100;
        assert_eq!(Recipe::read(wrong), expected);
    }

    #[test]
    fn smaller_pictures() {
        let small = smaller(&picture(4, 2), 2);
        assert_eq!((small.width, small.height), (2, 1));
        // The middle of 0, 10, 40 and 50
        assert_eq!(small.rgba[..4], [25, 25, 25, 255]);
        assert_eq!(smaller(&small, 100), small);
    }

    #[test]
    fn better_pictures() {
        let of = |from: u8, to: u8| {
            let level = |n: u32| {
                let level = from + (u32::from(to - from) * n / 999) as u8;
                [level, level, level, 255]
            };
            enhance(&Picture {
                width: 100,
                height: 10,
                rgba: (0..1000).flat_map(level).collect(),
            })
        };
        let dark = of(0, 100);
        assert!(dark[EXPOSURE] > 20 && dark[SHADOWS] > 20, "{dark:?}");
        let good = of(0, 255);
        assert!(good[EXPOSURE] == 0 && good[CONTRAST] == 0 && good[SHADOWS] == 0);
        assert!(of(80, 170)[CONTRAST] > 20);
        assert_eq!(of(0, 0), Values::default());
    }
}
