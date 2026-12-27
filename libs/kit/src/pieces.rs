//! The pictures of what one plays with: those of Nudge where they are installed, and our own drawings for
//! all others.
//!
//! The same file is in `apps/solitaire` and `apps/minefield`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::icons::{self, Picture};
use crate::out::{Image, SharedOut};
use byo::Prop;

/// Where they are in a folder for data
const FOLDER: &str = "byo-os/games";

/// Where `fetch.sh` puts them if this is run from where it was built
const CHECKOUT: &str = "assets/nudge/games";

/// Files such as `384/spades-a.png`, by how high the pictures are
#[derive(Default)]
pub struct Files(Vec<(u32, PathBuf)>);

impl Files {
    /// Those of a kind, such as `cards`
    pub fn find(kind: &str) -> Self {
        let program = std::env::current_exe().and_then(|p| p.canonicalize());
        let program = program.unwrap_or_default();
        // Next to the folder of our programs, such as `/usr/share` for `/usr/bin`
        let own = program.ancestors().nth(2).map(|f| f.join("share"));
        let own = own.map(|f| f.join(FOLDER));
        let built = program.ancestors().map(|f| f.join(CHECKOUT));
        let data = crate::types::data_folders();
        let data = data.iter().rev().map(|f| f.join(FOLDER));
        let mut all = own.into_iter().chain(built).chain(data);
        let found = all.find(|f| f.join(kind).is_dir());
        found.map_or(Self::default(), |f| Self::of(&f.join(kind)))
    }

    pub fn of(folder: &Path) -> Self {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let sizes = entries.filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())));
        let mut sizes: Vec<_> = sizes.collect();
        sizes.sort();
        Self(sizes)
    }

    /// What they are called, in order
    pub fn names(&self) -> Vec<String> {
        let Some((_, folder)) = self.0.first() else {
            return Vec::new();
        };
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let names = entries.filter_map(|e| {
            let name = e.file_name();
            Some(name.to_str()?.strip_suffix(".png")?.to_owned())
        });
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    /// From the smallest file that isn't smaller than that, or else from the largest
    pub fn read(&self, name: &str, height: u32) -> Option<Picture> {
        let (small, large): (Vec<_>, Vec<_>) = self.0.iter().partition(|(size, _)| *size < height);
        let mut all = large.into_iter().chain(small.into_iter().rev());
        all.find_map(|(_, folder)| {
            let read = |ending| std::fs::read(folder.join(format!("{name}.{ending}")));
            // The large ones are WebP, as they would be huge otherwise.
            let data = read("png").or_else(|_| read("webp")).ok()?;
            icons::decode(&data, height)
        })
    }
}

/// What our own drawings depend on, besides their name
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub is_dark: bool,
    pub is_gray: bool,
    /// The color of controls in the theme, if it has one of its own
    pub tint: Option<[u8; 3]>,
}

/// Reads a picture as it should be in the dark, by its name and height.
pub type Dark = fn(&Files, &str, u32) -> Option<Picture>;

/// The same for one that is light, but has a color that the picture should have
pub type Tinted = fn(&Files, &str, u32, [u8; 3]) -> Option<Picture>;

/// Pictures that are uploaded once someone needs them
pub struct Pieces {
    files: Files,
    /// Our own, as SVG, or nothing if there is none by that name
    draw: fn(&str, Look) -> Option<String>,
    /// See [`Pieces::with_dark`]
    dark: Option<Dark>,
    tinted: Option<Tinted>,
    look: Look,
    images: HashMap<(String, u32), Image>,
    /// These are still shown until the next page is sent.
    old: Vec<Image>,
}

impl Pieces {
    pub fn new(files: Files, draw: fn(&str, Look) -> Option<String>) -> Self {
        Self {
            files,
            draw,
            dark: None,
            tinted: None,
            look: Look::default(),
            images: HashMap::new(),
            old: Vec::new(),
        }
    }

    /// The files are for light windows only, so this gets them for dark ones.
    pub fn with_dark(mut self, dark: Dark) -> Self {
        self.dark = Some(dark);
        self
    }

    /// What the files look like if a theme has a color for controls
    pub fn with_tint(mut self, tinted: Tinted) -> Self {
        self.tinted = Some(tinted);
        self
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn set_look(&mut self, look: Look) {
        if self.look != look {
            self.look = look;
            self.start_over();
        }
    }

    /// All are needed in another size.
    pub fn start_over(&mut self) {
        self.old.extend(self.images.drain().map(|(_, image)| image));
    }

    /// How high it is in pixels is its longest side.
    pub fn picture(&self, name: &str, height: u32) -> Option<Picture> {
        let own = || icons::decode((self.draw)(name, self.look)?.as_bytes(), height);
        let read = match (self.look.is_dark, self.dark, self.tinted, self.look.tint) {
            (true, Some(dark), ..) => dark(&self.files, name, height),
            (false, _, Some(tinted), Some(tint)) => tinted(&self.files, name, height, tint),
            _ => self.files.read(name, height),
        };
        let mut picture = read.or_else(own)?;
        if self.look.is_gray {
            for pixel in picture.rgba.chunks_exact_mut(4) {
                let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
                let light = (0.299 * r + 0.587 * g + 0.114 * b).round() as u8;
                pixel[..3].fill(light);
            }
        }
        Some(picture)
    }

    /// What shows it in a view
    pub fn image(&mut self, out: &SharedOut, name: &str, height: u32) -> Option<Prop> {
        let key = (name.to_owned(), height);
        if !self.images.contains_key(&key) {
            let picture = self.picture(name, height)?;
            let image = out.lock().upload(&picture);
            self.images.insert(key.clone(), image);
        }
        Some(self.images[&key].prop("background-image"))
    }

    /// Once nothing shows the old ones any more
    pub fn clean(&mut self, out: &SharedOut) {
        for image in self.old.drain(..) {
            out.lock().forget(image);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let picture = Picture {
            width,
            height,
            rgba: color.repeat((width * height) as usize),
        };
        picture.to_png().unwrap()
    }

    #[test]
    fn files_and_drawings() {
        let folder = std::env::temp_dir().join(format!(
            "{}-pieces-{}",
            env!("CARGO_PKG_NAME"),
            std::process::id()
        ));
        for (size, color) in [(16, [255, 0, 0, 255]), (32, [0, 0, 255, 255])] {
            let folder = folder.join(size.to_string());
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a.png"), picture(size / 2, size, color)).unwrap();
        }
        let files = Files::of(&folder);
        assert_eq!(files.names(), ["a"]);
        let read = |height| files.read("a", height).unwrap();
        assert_eq!((read(16).height, read(16).rgba[0]), (16, 255));
        // The larger one, made smaller
        assert_eq!((read(20).width, read(20).height), (10, 20));
        assert!(read(20).rgba[2] > 250);
        assert_eq!(read(99).height, 32);
        assert!(files.read("b", 16).is_none());
        // Large ones are WebP.
        let mut data = std::io::Cursor::new(Vec::new());
        let large = image::RgbaImage::from_pixel(32, 64, image::Rgba([0, 255, 0, 255]));
        large.write_to(&mut data, image::ImageFormat::WebP).unwrap();
        std::fs::create_dir_all(folder.join("64")).unwrap();
        std::fs::write(folder.join("64/a.webp"), data.into_inner()).unwrap();
        let large = Files::of(&folder).read("a", 64).unwrap();
        assert_eq!((large.height, large.rgba[1]), (64, 255));

        let draw = |name: &str, _: Look| {
            let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='5' height='10'>\
                       <rect width='5' height='10' fill='#ff0000'/></svg>";
            (name == "b").then(|| svg.to_owned())
        };
        let mut pieces = Pieces::new(files, draw);
        assert_eq!(pieces.picture("b", 40).unwrap().width, 20);
        assert!(pieces.picture("c", 40).is_none());
        pieces.set_look(Look {
            is_gray: true,
            ..Look::default()
        });
        let gray = pieces.picture("b", 40).unwrap();
        assert_eq!(gray.rgba[400..404], [76, 76, 76, 255]);

        let (out, take) = crate::out::test_out();
        assert!(pieces.image(&out, "b", 40).is_some());
        assert!(!take().is_empty());
        // It is only sent once.
        assert!(pieces.image(&out, "b", 40).is_some());
        assert!(take().is_empty());
        pieces.start_over();
        pieces.clean(&out);
        assert!(take().contains("a=d"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
