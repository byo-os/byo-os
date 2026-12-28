//! Symbols on something of nearly their own color, such as a blue plus on a blue title bar.
//!
//! `background-image-key` says which color in a picture is the one of the symbol. If that is hard to see on
//! what is behind it, a copy of the picture has the color of the text there instead (`ink.rs`). Only the parts
//! that are right on the background change: a blue arrow on a yellow folder stays blue, and so do the
//! hands of a clock with a white face, as they can be seen anyway. See `THEME.md`.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use super::tailwind::any_color;
use super::theme;
use crate::props::view::ViewProps;

/// Pictures that are higher or wider aren't symbols, and only the GPU has them.
pub const LARGEST: u32 = 128;

/// With less contrast, a symbol is hard to see. Our blue has 3.7 on white, and 2.3 on dark purple.
const NEEDED: f32 = 2.5;

/// The copies that are shown
#[derive(Default)]
pub struct Copies {
    known: HashMap<(AssetId<Image>, [u8; 4], [u8; 4]), Copy>,
    /// Changes each time that all views are looked at
    round: bool,
}

struct Copy {
    /// `None` if nothing in it has to change
    image: Option<Handle<Image>>,
    round: bool,
}

/// Where the pixels of a picture have to be, for these copies
pub fn usages(width: u32, height: u32) -> RenderAssetUsages {
    match width.max(height) <= LARGEST {
        true => RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
        false => RenderAssetUsages::RENDER_WORLD,
    }
}

fn contrast(a: Color, b: Color) -> f32 {
    let [a, b] = [a, b].map(|c| c.to_linear().luminance() + 0.05);
    a.max(b) / a.min(b)
}

/// The color of the symbol, and the one that it has to have instead
fn needed(props: &ViewProps) -> Option<(Color, Color)> {
    let (key, ink) = (props.background_image_key.as_deref()?, props.ink?);
    let _within = theme::within(props.around);
    let key = any_color(key)?;
    let is_hard_to_see = match props.behind {
        Some(behind) => {
            let now = contrast(key, behind);
            now < NEEDED && now < contrast(ink, behind)
        }
        // Probably something colorful, if text on it is white
        None => ink.to_linear().luminance() > 0.5,
    };
    is_hard_to_see.then_some((key, ink.with_alpha(1.0)))
}

impl Copies {
    pub fn begin(&mut self) {
        self.round = !self.round;
    }

    /// Forget those that nothing shows anymore.
    pub fn end(&mut self) {
        let round = self.round;
        self.known.retain(|_, copy| copy.round == round);
    }

    /// The picture that a view should show instead of another one
    pub fn instead_of(
        &mut self,
        image: Handle<Image>,
        props: &ViewProps,
        images: &mut ResMut<Assets<Image>>,
    ) -> Handle<Image> {
        let Some((key, ink)) = needed(props) else {
            return image;
        };
        let [from, to] = [key, ink].map(|c| c.to_srgba().to_u8_array());
        let round = self.round;
        let copy = self.known.entry((image.id(), from, to)).or_insert_with(|| {
            let new = images.get(&image).and_then(|old| {
                let is_known = old.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb;
                let mut pixels = old.data.as_ref().filter(|_| is_known)?.clone();
                recolor(&mut pixels, old.width() as usize, key, ink).then(|| {
                    let mut new = old.clone();
                    new.asset_usage = RenderAssetUsages::RENDER_WORLD;
                    new.data = Some(pixels);
                    new
                })
            });
            let image = new.map(|new| images.add(new));
            Copy { image, round }
        });
        copy.round = round;
        copy.image.clone().unwrap_or(image)
    }
}

/// How much a color is a shade of the one of the symbol, from 0 to 1
fn likeness(color: Oklaba, key: Oklaba) -> f32 {
    let (chroma, wanted) = (color.a.hypot(color.b), key.a.hypot(key.b));
    if wanted < 0.03 {
        return 1.0 - (chroma / 0.06).min(1.0);
    }
    let cos = (color.a * key.a + color.b * key.b) / (chroma * wanted).max(1e-6);
    let is_hue = ((cos - 0.8) / 0.12).clamp(0.0, 1.0);
    is_hue * (chroma / (wanted * 0.4)).min(1.0)
}

/// Give the parts of a picture that are of one color and right on the background another one. Their shading
/// stays, but is fainter. Says whether there are any.
fn recolor(pixels: &mut [u8], width: usize, key: Color, ink: Color) -> bool {
    let pixels = pixels.as_chunks_mut::<4>().0;
    if width == 0 || pixels.len() < width {
        return false;
    }
    let (key, new) = (Oklaba::from(key), Oklaba::from(ink));
    let colors: Vec<Oklaba> = pixels
        .iter()
        .map(|[r, g, b, _]| Oklaba::from(Srgba::rgb_u8(*r, *g, *b)))
        .collect();
    let alike: Vec<f32> = colors.iter().map(|c| likeness(*c, key)).collect();
    let is_solid = |i: usize| pixels[i][3] >= 128;
    let height = pixels.len() / width;
    let around = |i: usize| {
        let (x, y) = (i % width, i / width);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ]
    };
    let is_part = |i: usize| is_solid(i) && alike[i] > 0.5;
    // Which pixels change, and which have been looked at
    let mut chosen = vec![false; pixels.len()];
    let mut seen = vec![false; pixels.len()];
    for start in 0..width * height {
        if seen[start] || !is_part(start) {
            continue;
        }
        seen[start] = true;
        let (mut part, mut next) = (vec![start], 0);
        // How much of its edge is on the background, on something like the new color, and on others
        let (mut outside, mut near, mut other) = (0, 0, 0);
        while let Some(&i) = part.get(next) {
            next += 1;
            for beside in around(i) {
                match beside {
                    Some(i) if is_part(i) => {
                        if !seen[i] {
                            seen[i] = true;
                            part.push(i);
                        }
                    }
                    Some(i) if is_solid(i) => {
                        match (colors[i].lightness - new.lightness).abs() < 0.2 {
                            true => near += 1,
                            false => other += 1,
                        }
                    }
                    _ => outside += 1,
                }
            }
        }
        if outside > 0 && near * 3 < outside && other < outside * 2 {
            part.into_iter().for_each(|i| chosen[i] = true);
        }
    }
    // Most of a part gets exactly the new color.
    let mut lights: Vec<f32> = (0..chosen.len())
        .filter(|i| chosen[*i])
        .map(|i| colors[i].lightness)
        .collect();
    if lights.is_empty() {
        return false;
    }
    lights.sort_by(f32::total_cmp);
    let at = match new.lightness > 0.5 {
        true => lights.len() * 3 / 4,
        false => lights.len() / 4,
    };
    let usual = lights[at];
    for i in 0..chosen.len() {
        // The soft edges of a part belong to it, too.
        let is_edge = || around(i).into_iter().flatten().any(|i| chosen[i]);
        if !(chosen[i] || is_edge()) {
            continue;
        }
        let light = new.lightness + (colors[i].lightness - usual) * 0.6;
        let shaded = Oklaba::new(light.clamp(0.0, 1.0), new.a, new.b, 1.0);
        let much = match chosen[i] {
            true => 1.0,
            false => alike[i],
        };
        let mixed = colors[i].mix(&shaded, much);
        let [r, g, b, _] = Srgba::from(mixed).to_u8_array();
        pixels[i] = [r, g, b, pixels[i][3]];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: [u8; 4] = [0x3b, 0x82, 0xf6, 255];
    const YELLOW: [u8; 4] = [0xfa, 0xcc, 0x15, 255];
    const WHITE: [u8; 4] = [255; 4];
    const RED: [u8; 4] = [0xef, 0x44, 0x44, 255];

    /// A picture of 8 by 8 pixels with nothing around it
    fn picture(of: impl Fn(usize, usize) -> Option<[u8; 4]>) -> Vec<u8> {
        let all = (0..64).map(|i| (i % 8, i / 8));
        let is_inside = |x, y| (1..7).contains(&x) && (1..7).contains(&y);
        all.flat_map(|(x, y)| of(x, y).filter(|_| is_inside(x, y)).unwrap_or([0; 4]))
            .collect()
    }

    fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        pixels.as_chunks::<4>().0[y * 8 + x]
    }

    fn white(pixels: &mut [u8]) -> bool {
        let [r, g, b, _] = BLUE;
        recolor(pixels, 8, Color::srgb_u8(r, g, b), Color::WHITE)
    }

    #[test]
    fn only_the_parts_on_the_background() {
        let mut plain = picture(|_, _| Some(BLUE));
        assert!(white(&mut plain));
        assert_eq!(at(&plain, 3, 3), WHITE);
        assert_eq!(at(&plain, 0, 0), [0; 4]);
        // Blades and handles of scissors
        let mut scissors = picture(|_, y| Some(if y < 4 { BLUE } else { RED }));
        assert!(white(&mut scissors));
        assert_eq!((at(&scissors, 3, 2), at(&scissors, 3, 5)), (WHITE, RED));
        // An arrow on a folder, and a clock
        for around in [YELLOW, WHITE] {
            let is_middle = |x, y| (3..5).contains(&x) && (3..5).contains(&y);
            let mut inside = picture(|x, y| Some(if is_middle(x, y) { BLUE } else { around }));
            assert!(!white(&mut inside), "{around:?}");
        }
        let is_ring = |x, y| x == 1 || x == 6 || y == 1 || y == 6;
        let mut ring = picture(|x, y| Some(if is_ring(x, y) { BLUE } else { WHITE }));
        assert!(
            !white(&mut ring),
            "one couldn't see it on the white anymore"
        );
    }

    #[test]
    fn shading_stays() {
        let dark = [0x1d, 0x4e, 0xd8, 255];
        let mut shaded = picture(|_, y| Some(if y == 6 { dark } else { BLUE }));
        assert!(white(&mut shaded));
        let (top, bottom) = (at(&shaded, 3, 3), at(&shaded, 3, 6));
        assert!(
            top == WHITE && bottom[0] < 250 && bottom[0] > 150,
            "{bottom:?}"
        );
    }

    #[test]
    fn where_it_is_needed() {
        let is_needed = |behind: Option<Color>, ink| {
            let props = ViewProps {
                background_image_key: Some("#3b82f6".into()),
                ink: Some(ink),
                behind,
                ..default()
            };
            needed(&props).is_some()
        };
        let on = |hex: &str| Srgba::hex(hex).ok().map(Color::from);
        for color in ["2563eb", "16a34a", "6a3a94", "71717a"] {
            assert!(is_needed(on(color), Color::WHITE), "{color}");
        }
        assert!(!is_needed(on("18181b"), Color::WHITE));
        assert!(!is_needed(on("ece9d8"), Color::BLACK));
        assert!(is_needed(on("f97316"), Color::BLACK));
        assert!(is_needed(None, Color::WHITE) && !is_needed(None, Color::BLACK));
    }
}
