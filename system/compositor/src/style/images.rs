//! Images that a theme has for some of its skins, such as `button`, instead of their backgrounds. They are cut into
//! nine parts, so that their corners stay as they are. `byo-settings` only says which files these are if they are in
//! the folder of the theme. See `THEMES.md`.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType};
use bevy::prelude::*;

use super::look::SkinProps;
use super::{build_slicer, gradient, parse_slice_border, theme};
use crate::props::view::ViewFields;

/// Larger files and images aren't parts of controls. The same as in `byo-settings`.
const MOST_BYTES: u64 = 256 * 1024;
const MOST_PIXELS: u32 = 1024;

/// The image of a skin
#[derive(Debug, Clone, PartialEq)]
pub struct SkinImage {
    /// How many pixels each of ours has in it, from the fewest to the most
    sizes: Vec<(f32, Handle<Image>)>,
    /// What stays as it is at the top, right, bottom and left, in our pixels
    border: [f32; 4],
    repeat: String,
}

impl SkinImage {
    /// What fits a display best, with that many pixels for each of ours
    pub fn shown(&self, density: f32) -> Option<(Handle<Image>, NodeImageMode)> {
        let enough = self
            .sizes
            .iter()
            .find(|(scale, _)| *scale >= density - 0.01);
        let (scale, image) = enough.or(self.sizes.last())?;
        let slicer = build_slicer(self.border, *scale, &self.repeat);
        Some((image.clone(), NodeImageMode::Sliced(slicer)))
    }
}

/// On a view that shows the image of a skin
#[derive(Component, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Skinned(pub Arc<SkinImage>);

/// The image is there instead of all that the classes before it have drawn.
pub fn replace_background(props: &mut ViewFields, skin: &str) {
    props.skin_image = Some(skin.to_owned());
    props.background_color = None;
    props.background_gradient = None;
    props.tw_gradient = gradient::Classes::default();
    // It still takes its space.
    props.border_color = None;
    props.tw_border_sides = [None; 4];
    props.edges = None;
    props.matter = None;
    props.tw_box_shadow = None;
    props.relief = None;
    props.bubble = None;
    props.mirror = None;
    props.glass = None;
}

/// Give a view the image that its classes say.
pub fn mark(commands: &mut Commands, entity: Entity, skin: Option<&str>, old: Option<&Skinned>) {
    if skin.is_none() && old.is_none() {
        return;
    }
    let theme = theme::current();
    let new = skin
        .and_then(|name| theme.image(name))
        .cloned()
        .map(Skinned);
    if new.as_ref() == old {
        return;
    }
    match new {
        Some(new) => commands.entity(entity).insert(new),
        None => commands.entity(entity).remove::<Skinned>(),
    };
}

/// The files that were read, by their paths and versions. There is nothing for those that aren't right.
#[derive(Default)]
pub struct Files(HashMap<(String, String), Option<Handle<Image>>>);

impl Files {
    /// Read what these skins have, unless it is there already. The last one of a name counts, for each accent color.
    pub fn read<'a>(
        &mut self,
        skins: impl Iterator<Item = &'a SkinProps>,
        images: &mut Assets<Image>,
    ) -> Vec<(&'a SkinProps, Arc<SkinImage>)> {
        let mut old = std::mem::take(&mut self.0);
        let mut found: Vec<(&SkinProps, Arc<SkinImage>)> = Vec::new();
        for skin in skins {
            if skin.name.is_none() {
                continue;
            }
            found.retain(|(s, _)| (&s.name, &s.for_accent) != (&skin.name, &skin.for_accent));
            let version = skin.image_version.as_deref().unwrap_or_default();
            let files = [
                (1.0, &skin.image),
                (2.0, &skin.image_2x),
                (3.0, &skin.image_3x),
            ];
            let mut sizes = Vec::new();
            for (scale, path) in files {
                let Some(path) = path else {
                    continue;
                };
                let key = (path.clone(), version.to_owned());
                let file = self.0.entry(key).or_insert_with_key(|key| {
                    let known = old.remove(key);
                    known.unwrap_or_else(|| read(path).map(|image| images.add(image)))
                });
                sizes.extend(file.clone().map(|image| (scale, image)));
            }
            if sizes.is_empty() {
                continue;
            }
            let slice = skin.image_slice.as_deref().and_then(parse_slice_border);
            let image = SkinImage {
                sizes,
                border: slice.unwrap_or_default(),
                repeat: skin.image_repeat.clone().unwrap_or_default(),
            };
            found.push((skin, Arc::new(image)));
        }
        found
    }
}

/// A PNG file. There is nothing if it is too large, or something else.
fn read(path: &str) -> Option<Image> {
    let is_file = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES);
    if !is_file {
        warn!("{path} isn't an image for a theme");
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let (width, height) = png_size(&bytes)?;
    if width.max(height) > MOST_PIXELS {
        warn!("{path} is too large: {width}x{height}");
        return None;
    }
    let image = Image::from_buffer(
        &bytes,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    );
    image.inspect_err(|e| warn!("{path}: {e}")).ok()
}

/// How large the image in a PNG file is, which is at its start
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..8)? != b"\x89PNG\r\n\x1a\n" || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?)).filter(|(w, h)| *w > 0 && *h > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(name: &str, size: u32) -> String {
        let path = std::env::temp_dir().join(format!("byo-skin-{}-{name}.png", std::process::id()));
        let image = ::image::RgbaImage::from_pixel(size, size, ::image::Rgba([1, 2, 3, 255]));
        image.save(&path).unwrap();
        path.to_str().unwrap().to_owned()
    }

    #[test]
    fn files_are_read_once() {
        let (small, large) = (write_png("small", 12), write_png("large", 24));
        let skin = SkinProps {
            name: Some("button".into()),
            image: Some(small.clone()),
            image_2x: Some(large.clone()),
            image_3x: Some("/nowhere.png".into()),
            image_slice: Some("4 5 6 7".into()),
            ..SkinProps::default()
        };
        let mut images = Assets::<Image>::default();
        let mut files = Files::default();
        let found = files.read([&skin].into_iter(), &mut images);
        assert_eq!(images.len(), 2);
        let image = &found[0].1;
        for (density, expected) in [(1.0, 1.0), (1.5, 2.0), (2.0, 2.0), (3.0, 2.0)] {
            let (shown, mode) = image.shown(density).unwrap();
            let size = images.get(&shown).unwrap().width();
            assert_eq!(size, 12 * expected as u32, "{density}");
            let NodeImageMode::Sliced(slicer) = mode else {
                panic!("{mode:?}");
            };
            assert_eq!(slicer.border.min_inset, Vec2::new(7.0, 4.0) * expected);
            assert_eq!(slicer.border.max_inset, Vec2::new(5.0, 6.0) * expected);
        }
        // The same files again, and then a skin of that name without any
        let again = files.read([&skin].into_iter(), &mut images);
        assert_eq!(images.len(), 2);
        assert_eq!(again[0].1, found[0].1);
        let plain = SkinProps {
            name: Some("button".into()),
            ..SkinProps::default()
        };
        assert!(
            files
                .read([&skin, &plain].into_iter(), &mut images)
                .is_empty()
        );
        for path in [small, large] {
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn only_png_files() {
        assert_eq!(png_size(b"GIF89a"), None);
        assert_eq!(png_size(b"\x89PNG\r\n\x1a\n"), None);
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x05\0\0\0\x07".to_vec();
        assert_eq!(png_size(&bytes), Some((5, 7)));
        bytes[19] = 0;
        assert_eq!(png_size(&bytes), None);
    }

    #[test]
    fn an_image_replaces_what_is_drawn() {
        let mut props = ViewFields::default();
        let classes = "p-2 border-2 border-red-500 bg-red-500 bg-linear-to-b from-white shadow-md edge-raised";
        super::super::tailwind::apply_classes(&mut props, classes);
        replace_background(&mut props, "button");
        assert!(props.background_color.is_none() && props.border_color.is_none());
        assert!(props.edges.is_none() && props.tw_box_shadow.is_none());
        assert_eq!(props.tw_gradient, gradient::Classes::default());
        // What is in it stays where it is.
        assert!(props.padding.is_some() && props.border_width.is_some());

        // A state without an image can have none.
        super::super::tailwind::apply_classes(&mut props, "border-red-500");
        assert!(props.skin_image.is_some());
        super::super::tailwind::apply_classes(&mut props, "bg-none bg-red-500");
        assert!(props.skin_image.is_none() && props.background_color.is_some());
    }
}
