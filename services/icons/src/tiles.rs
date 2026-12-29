//! Icons of apps on tiles, as on phones: all of them have the same shape, with a color behind what the icon itself is. That is
//! `app-icon-shape`, `app-icon-background` and `app-icon-shading` of the `appearance`. See “Shapes” in `ICONS.md`.

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::props::get;

/// How much of the picture the tile takes, as other icons don't go up to its edges either
const TILE: f32 = 0.94;

/// In an icon that is a bit see-through, such as a shadow, this isn't part of what it is.
const SOLID: u8 = 40;

/// How many parts of a pixel are looked at in each direction, for smooth edges
const PARTS: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Shape {
    /// As they are
    #[default]
    None,
    Rounded,
    Squircle,
    Circle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Back {
    /// What the app says, or else what goes with the colors of its icon
    #[default]
    Auto,
    Color([u8; 3]),
}

/// What people have chosen
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tiles {
    pub shape: Shape,
    pub back: Back,
    pub is_shaded: bool,
}

/// `#rrggbb`
pub fn color_of(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    Some([(number >> 16) as u8, (number >> 8) as u8, number as u8])
}

impl Shape {
    pub fn parse(name: &str) -> Self {
        match name {
            "rounded" => Self::Rounded,
            "squircle" => Self::Squircle,
            "circle" => Self::Circle,
            _ => Self::None,
        }
    }

    /// Whether something is in it. Its middle is 0, and its edges are at 1.
    fn has(self, x: f32, y: f32) -> bool {
        let (x, y) = (x.abs(), y.abs());
        match self {
            Self::None => true,
            Self::Circle => x * x + y * y <= 1.0,
            // Its corners begin slowly, so there is no place where a line becomes a curve.
            Self::Squircle => x.powi(5) + y.powi(5) <= 1.0,
            Self::Rounded => {
                const RADIUS: f32 = 0.36;
                let [x, y] = [x, y].map(|n| (n - (1.0 - RADIUS)).max(0.0));
                x.max(y) <= RADIUS && x * x + y * y <= RADIUS * RADIUS
            }
        }
    }

    /// How much of the tile the icon can take
    fn room(self) -> f32 {
        match self {
            Self::Circle => 0.62,
            _ => 0.69,
        }
    }
}

impl Tiles {
    /// Learn it from the `appearance`, or from what is different in it with `is_patch`. Returns whether that is new.
    pub fn follow(&mut self, look: &[Prop], is_patch: bool) -> bool {
        let old = *self;
        let is_there = |name: &str| !is_patch || look.iter().any(|p| p.key() == name);
        // Without a value, it isn't there any more.
        let said = |name: &str| is_there(name).then(|| get(look, name).unwrap_or_default());
        if let Some(shape) = said("app-icon-shape") {
            self.shape = Shape::parse(shape);
        }
        if let Some(back) = said("app-icon-background") {
            self.back = color_of(back).map_or(Back::Auto, Back::Color);
        }
        if let Some(shading) = said("app-icon-shading") {
            self.is_shaded = shading != "off";
        }
        // Nothing of the rest matters without a shape.
        old.shape != self.shape || (self.shape != Shape::None && old != *self)
    }

    /// Put an icon on a tile. `own` is the background that the app wants.
    pub fn draw(&self, icon: Picture, own: Option<[u8; 3]>, size: u32) -> Picture {
        if self.shape == Shape::None {
            return icon.shrink(size);
        }
        let Some(place) = Place::of(&icon) else {
            return icon.shrink(size);
        };
        let middle = size as f32 / 2.0;
        let half = middle * TILE;
        let icon = place.cut(&icon);
        let own_tile = tile_color(&icon);
        let back = match (own_tile, self.back) {
            // It is one already, so it only gets the other shape, and its own color in the corners.
            (Some(color), _) => color,
            (_, Back::Color(color)) => color,
            (_, Back::Auto) => own.unwrap_or_else(|| infer(&icon)),
        };
        let room = match own_tile {
            Some(_) => 1.0,
            // Those that aren't square look smaller than others.
            None => {
                let (short, long) = (icon.width.min(icon.height), icon.width.max(icon.height));
                self.shape.room() * (1.12 - 0.12 * short as f32 / long as f32)
            }
        };
        let icon = icon.shrink((half * 2.0 * room).round() as u32);
        // Whole pixels, so that it stays as sharp as it is
        let left = (size.saturating_sub(icon.width) / 2) as usize;
        let top = (size.saturating_sub(icon.height) / 2) as usize;
        let shadow = (self.is_shaded && own_tile.is_none()).then(|| shadow(&icon, size, left, top));

        let back = linear(back);
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size as usize {
            for x in 0..size as usize {
                let at = |n: usize, part: usize| {
                    (n as f32 + (part as f32 + 0.5) / PARTS as f32 - middle) / half
                };
                let mut inside = 0;
                for part in 0..PARTS * PARTS {
                    let (dx, dy) = (at(x, part % PARTS), at(y, part / PARTS));
                    inside += usize::from(self.shape.has(dx, dy));
                }
                let coverage = inside as f32 / (PARTS * PARTS) as f32;
                if coverage == 0.0 {
                    rgba.extend([0; 4]);
                    continue;
                }
                let (dx, dy) = (at(x, PARTS / 2), at(y, PARTS / 2));
                let mut color = back;
                if self.is_shaded && own_tile.is_none() {
                    // Light comes from above.
                    color = shade(color, -dy * 0.16);
                }
                if let Some(shadow) = &shadow {
                    let much = shadow[y * size as usize + x] * 0.38;
                    color = color.map(|c| c * (1.0 - much));
                }
                if let Some(pixel) = pixel(&icon, x, y, left, top) {
                    let alpha = f32::from(pixel[3]) / 255.0;
                    let own = linear([pixel[0], pixel[1], pixel[2]]);
                    for (c, own) in color.iter_mut().zip(own) {
                        *c = *c * (1.0 - alpha) + own * alpha;
                    }
                }
                if self.is_shaded {
                    // A thin line of light at the upper edge, and one of shadow at the lower one
                    let edge = 1.0 + 1.6 / half;
                    if !self.shape.has(dx * edge, dy * edge) {
                        color = shade(color, -dy * 0.35);
                    }
                }
                let [r, g, b] = encoded(color);
                rgba.extend([r, g, b, (coverage * 255.0).round() as u8]);
            }
        }
        Picture {
            width: size,
            height: size,
            rgba,
        }
    }
}

fn pixel(icon: &Picture, x: usize, y: usize, left: usize, top: usize) -> Option<&[u8; 4]> {
    let (x, y) = (x.checked_sub(left)?, y.checked_sub(top)?);
    let width = icon.width as usize;
    (x < width).then(|| icon.rgba.as_chunks::<4>().0.get(y * width + x))?
}

/// Where something can be seen in a picture: left, top, right and bottom
struct Place([u32; 4]);

impl Place {
    fn of(icon: &Picture) -> Option<Self> {
        let mut place = [u32::MAX, u32::MAX, 0, 0];
        for (i, pixel) in icon.rgba.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] >= SOLID {
                let (x, y) = (i as u32 % icon.width, i as u32 / icon.width);
                place[0] = place[0].min(x);
                place[1] = place[1].min(y);
                place[2] = place[2].max(x + 1);
                place[3] = place[3].max(y + 1);
            }
        }
        (place[2] > 0).then_some(Self(place))
    }

    fn cut(&self, icon: &Picture) -> Picture {
        let [left, top, right, bottom] = self.0.map(|n| n as usize);
        let rows = icon.rgba.chunks(icon.width as usize * 4);
        let rows = rows.skip(top).take(bottom - top);
        Picture {
            width: (right - left) as u32,
            height: (bottom - top) as u32,
            rgba: rows
                .flat_map(|r| &r[left * 4..right * 4])
                .copied()
                .collect(),
        }
    }
}

/// The color at the edges, if an icon is a tile already: a full square, with round corners or not, or a circle, and nearly
/// the same color all around
fn tile_color(icon: &Picture) -> Option<[u8; 3]> {
    let (width, height) = (icon.width as f32, icon.height as f32);
    if width.min(height) < width.max(height) * 0.94 {
        return None;
    }
    let (mut inside, mut solid) = (0, 0);
    let mut edge = Vec::new();
    for (i, pixel) in icon.rgba.as_chunks::<4>().0.iter().enumerate() {
        let x = ((i as u32 % icon.width) as f32 + 0.5) / width * 2.0 - 1.0;
        let y = ((i as u32 / icon.width) as f32 + 0.5) / height * 2.0 - 1.0;
        let far = x * x + y * y;
        if far > 0.93 {
            continue;
        }
        inside += 1;
        solid += usize::from(pixel[3] > 240);
        if far > 0.80 {
            edge.push(oklab(linear([pixel[0], pixel[1], pixel[2]])));
        }
    }
    if edge.is_empty() || (solid as f32) < inside as f32 * 0.99 {
        return None;
    }
    let mean = mean(&edge);
    let far = edge.iter().filter(|c| distance(**c, mean) > 0.16).count();
    (far as f32 <= edge.len() as f32 * 0.12).then(|| encoded(from_oklab(mean)))
}

/// A background that an icon can be seen well on, in its own hue: pale for most, and strong for what is light itself
fn infer(icon: &Picture) -> [u8; 3] {
    let pixels = icon.rgba.as_chunks::<4>().0.iter();
    let solid: Vec<_> = pixels
        .filter(|p| p[3] > 128)
        .map(|p| oklab(linear([p[0], p[1], p[2]])))
        .collect();
    // Strong colors say more than those that are nearly gray. Opposite ones cancel each other out.
    let (mut a, mut b, mut strength) = (0.0, 0.0, 0.0);
    for [_, x, y] in &solid {
        let chroma = x.hypot(*y);
        a += x * chroma;
        b += y * chroma;
        strength += chroma;
    }
    let count = solid.len().max(1) as f32;
    let is_colorful = strength / count > 0.03 && a.hypot(b) > 1e-4;
    // Without a color of its own, it gets a bit of blue.
    let hue = if is_colorful { b.atan2(a) } else { -1.75 };
    // Dark yellow and orange are brown, and pale yellow looks dirty, so what is warm is on the sky.
    let is_warm = is_colorful && (0.35..=2.1).contains(&hue);
    let other = if is_warm { -2.05 } else { hue };
    let way = |l: f32, chroma: f32, hue: f32| [l, hue.cos() * chroma, hue.sin() * chroma];
    // The color, and how much better it has to be than the ones before it, as strong ones are calmer than dark ones
    let ways = match is_colorful {
        true => [
            (way(0.95, 0.03, if is_warm { 1.5 } else { hue }), 0.0),
            (way(0.66, 0.135, other), 0.10),
            (way(0.38, 0.085, other), 0.24),
        ],
        false => [
            (way(0.95, 0.01, hue), 0.0),
            (way(0.62, 0.13, hue), 0.10),
            (way(0.36, 0.05, hue), 0.24),
        ],
    };
    let hidden = |back: [f32; 3]| {
        let same = solid.iter().filter(|c| distance(**c, back) < 0.17).count();
        same as f32 / count
    };
    let costs = ways.map(|(way, cost)| (way, hidden(way) + cost));
    let best = costs.into_iter().min_by(|a, b| a.1.total_cmp(&b.1));
    encoded(from_oklab(best.map_or([0.95, 0.0, 0.0], |(way, _)| way)))
}

/// How dark the shadow of an icon is at each place, a bit below it
fn shadow(icon: &Picture, size: u32, left: usize, top: usize) -> Vec<f32> {
    let size = size as usize;
    let down = (size / 40).max(1);
    let mut all = vec![0.0; size * size];
    for y in down..size {
        for x in 0..size {
            let found = pixel(icon, x, y - down, left, top);
            all[y * size + x] = found.map_or(0.0, |p| f32::from(p[3]) / 255.0);
        }
    }
    // Twice in each direction, which is nearly as soft as a real one
    let radius = (size / 36).max(1) as isize;
    for step in [1, size, 1, size] {
        let old = all.clone();
        for (i, value) in all.iter_mut().enumerate() {
            let place = if step == 1 { i % size } else { i / size } as isize;
            let sum: f32 = (-radius..=radius)
                .filter(|n| (0..size as isize).contains(&(place + n)))
                .map(|n| old[(i as isize + n * step as isize) as usize])
                .sum();
            *value = sum / (2 * radius + 1) as f32;
        }
    }
    all
}

/// Lighter, or darker below 0
fn shade(color: [f32; 3], much: f32) -> [f32; 3] {
    color.map(|c| match much > 0.0 {
        true => c + (1.0 - c) * much,
        false => c * (1.0 + much),
    })
}

fn linear(color: [u8; 3]) -> [f32; 3] {
    color.map(|c| {
        let c = f32::from(c) / 255.0;
        match c <= 0.04045 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        }
    })
}

fn encoded(color: [f32; 3]) -> [u8; 3] {
    color.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let c = match c <= 0.003_130_8 {
            true => c * 12.92,
            false => 1.055 * c.powf(1.0 / 2.4) - 0.055,
        };
        (c * 255.0).round() as u8
    })
}

/// How light a color is, and two numbers for its hue, where distances are as people see them
fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let sum: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    sum.sqrt()
}

fn mean(all: &[[f32; 3]]) -> [f32; 3] {
    let sum = all.iter().fold([0.0; 3], |sum, c| {
        [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]]
    });
    sum.map(|n| n / all.len().max(1) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture that `f` says the pixels of
    fn picture(size: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
        let all = (0..size * size).flat_map(|i| f(i % size, i / size));
        Picture {
            width: size,
            height: size,
            rgba: all.collect(),
        }
    }

    fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
        picture.rgba.as_chunks::<4>().0[(y * picture.width + x) as usize]
    }

    /// A white cross in the middle of nothing
    fn cross() -> Picture {
        picture(64, |x, y| {
            let far = [x.abs_diff(32), y.abs_diff(32)];
            let is_in = far[0].min(far[1]) < 4 && far[0].max(far[1]) < 12;
            [255, 255, 255, if is_in { 255 } else { 0 }]
        })
    }

    fn tiles(shape: Shape, back: Back) -> Tiles {
        Tiles {
            shape,
            back,
            is_shaded: false,
        }
    }

    #[test]
    fn shapes() {
        let red = Back::Color([200, 0, 0]);
        let draw = |shape| tiles(shape, red).draw(cross(), None, 96);
        // Without one, nothing is different.
        assert_eq!(
            tiles(Shape::None, red).draw(cross(), None, 96).rgba,
            cross().rgba
        );
        for shape in [Shape::Rounded, Shape::Squircle, Shape::Circle] {
            let drawn = draw(shape);
            assert_eq!((drawn.width, drawn.height), (96, 96));
            assert_eq!(at(&drawn, 48, 48), [255; 4], "the icon is in the middle");
            assert_eq!(at(&drawn, 48, 8), [200, 0, 0, 255], "{shape:?}");
            assert_eq!(at(&drawn, 4, 4)[3], 0, "{shape:?} has round corners");
        }
        // How much of the corner there is
        let corner = |shape| at(&draw(shape), 14, 14)[3];
        assert_eq!((corner(Shape::Squircle), corner(Shape::Circle)), (255, 0));
    }

    #[test]
    fn backgrounds() {
        let back = |tiles: Tiles, own| {
            let [r, g, b, _] = at(&tiles.draw(cross(), own, 96), 48, 8);
            [r, g, b]
        };
        let auto = tiles(Shape::Squircle, Back::Auto);
        // Something white isn't on something pale.
        assert!(back(auto, None).iter().any(|c| *c < 170));
        assert_eq!(back(auto, Some([1, 2, 3])), [1, 2, 3]);
        // What people have chosen counts more than what the app says.
        let chosen = tiles(Shape::Squircle, Back::Color([9, 9, 9]));
        assert_eq!(back(chosen, Some([1, 2, 3])), [9, 9, 9]);
        let dark = picture(64, |x, _| [20, 20, 20, if x % 32 < 16 { 255 } else { 0 }]);
        assert!(
            at(&auto.draw(dark, None, 96), 48, 8)[..3]
                .iter()
                .all(|c| *c > 200)
        );
    }

    #[test]
    fn those_that_are_tiles_already() {
        // A circle that has a white square in it
        let round = |x: u32, y: u32| {
            let far = (x as f32 - 31.5).hypot(y as f32 - 31.5);
            let is_white = x.abs_diff(32).max(y.abs_diff(32)) < 8;
            let blue = if is_white { [255; 3] } else { [0, 90, 200] };
            [blue[0], blue[1], blue[2], if far < 32.0 { 255 } else { 0 }]
        };
        let chosen = tiles(Shape::Rounded, Back::Color([200, 0, 0]));
        let drawn = chosen.draw(picture(64, round), None, 96);
        // Its color goes up to the new corners.
        let [r, _, b, a] = at(&drawn, 12, 12);
        assert!(r < 40 && b > 150 && a == 255, "{:?}", at(&drawn, 12, 12));
    }

    #[test]
    fn learning() {
        let mut tiles = Tiles::default();
        let prop = |key: &'static str, value: &'static str| byo_kit::out::val(key, value);
        // Without a shape, nobody sees the rest.
        assert!(!tiles.follow(&[prop("app-icon-background", "#102030")], true));
        assert!(tiles.follow(&[prop("app-icon-shape", "circle")], true));
        assert_eq!(tiles.back, Back::Color([16, 32, 48]));
        assert!(!tiles.follow(&[prop("accent", "#ff0000")], true));
        assert!(tiles.follow(&[Prop::remove("app-icon-shape")], true));
        assert_eq!(tiles.shape, Shape::None);
        assert!(color_of("#12345").is_none() && color_of("red").is_none());
    }
}
