//! Shows letters as screens with few colors have them, to find those that are worth drawing by hand, and to begin with that.
//! See `assets/fonts/tuned/TUNED.md`.
//!
//!     letters draw  <font.ttf> <weight> <size> [characters]    those, as a file to change
//!     letters show  <font.ttf> <weight> <out.png> <sizes> [text]  a picture of text, 4 times as large, such as for 11,12,13
//!     letters plain ...                                          the same without what is in this folder, to compare
//!     letters check <font.ttf> <weight> [sizes...]             which ones differ from the font in a way one sees
//!     letters lint                                               what is wrong with our files

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::text::hard::{HardCx, HardGlyph};
use bevy::text::tuned::{Tuned, mistakes};
use ttf_parser::{Face, Tag};

/// So large that a letter is as in the font
const LARGE: f32 = 160.0;

struct Font<'a> {
    data: &'a [u8],
    face: Face<'a>,
    weight: f32,
    coords: Vec<i16>,
    cx: HardCx,
}

impl Font<'_> {
    fn letter(&mut self, c: char, size: f32) -> Option<HardGlyph> {
        let glyph = self.face.glyph_index(c)?;
        let letter = self
            .cx
            .glyph((self.data, 1, 0), size, &self.coords, glyph.0);
        letter.map(crop)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["lint", rest @ ..] = &args[..] {
        let ours = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/tuned");
        let found = mistakes(rest.first().copied().unwrap_or(ours).as_ref());
        found.iter().for_each(|mistake| println!("{mistake}"));
        std::process::exit(i32::from(!found.is_empty()));
    }
    let (action, path, weight, rest) = match args[..] {
        [action, path, weight, ref rest @ ..] => (action, path, weight, rest),
        _ => {
            return eprintln!(
                "letters draw|show|plain|check <font.ttf> <weight> ..., or letters lint"
            );
        }
    };
    let data = std::fs::read(path).expect("the font can be read");
    let mut face = Face::parse(&data, 0).expect("this is a font");
    let weight: f32 = weight.parse().expect("a weight such as 400");
    face.set_variation(Tag::from_bytes(b"wght"), weight);
    let coords = face.variation_coordinates().iter().map(|c| c.get());
    let coords = coords.collect();
    let mut folders = byo_compositor::folders_of_tuned();
    if std::env::var_os("BYO_ASSETS").is_none() {
        folders[0] = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/tuned").into();
    }
    if action == "plain" {
        folders.clear();
    }
    let installed = byo_compositor::folders_of_installed();
    let tuned = Arc::new(Tuned::with_installed(folders, &installed));
    let mut cx = HardCx::default();
    cx.tuned = tuned.clone();
    let mut font = Font {
        data: &data,
        face,
        weight,
        coords,
        cx,
    };
    match (action, rest) {
        ("draw", [size, rest @ ..]) => {
            let size: u32 = size.parse().expect("a size in pixels");
            let chars = rest.first().copied().map_or_else(usual, str::to_owned);
            draw(&mut font, weight, size, &chars);
        }
        ("show" | "plain", [out, sizes, rest @ ..]) => {
            let sizes: Vec<u32> = sizes.split(',').filter_map(|s| s.parse().ok()).collect();
            let text = rest.first().copied().unwrap_or(SAMPLE);
            show(&mut font, &tuned, out, &sizes, text);
        }
        ("check", sizes) => {
            let sizes: Vec<u32> = sizes.iter().filter_map(|s| s.parse().ok()).collect();
            let usual = vec![11, 12, 13, 14, 16];
            check(&mut font, if sizes.is_empty() { &usual } else { &sizes });
        }
        _ => eprintln!("letters draw <font.ttf> <weight> <size> [characters]"),
    }
}

const SAMPLE: &str = "Sphinx of black quartz, judge my vow. WAVE To Ty LT 0123456789|\
ABCDEFGHIJKLMNOPQRSTUVWXYZ &@?!%$#*(){}[]<>/\\+-=^~|\
abcdefghijklmnopqrstuvwxyz .,:;'\"`_ The quick brown fox jumps over the lazy dog|\
ÀÁÂÃÄÅÆÇÈÉÊËÍÎÏÐÑÓÔÕÖØÚÛÜÝÞŒŠŽĄĆĘŁŃŚŹŻČĎĚŇŘŤŮĞİŞŐŰ|\
ßàáâãäåæçèéêëíîïðñóôõöøúûüýþÿœšžąćęłńśźżčďěňřťůğışőű ¿¡«»€£“”‘’–—…•";

/// Each part of the text between two `|` is a line.
fn show(font: &mut Font, tuned: &Arc<Tuned>, out: &str, sizes: &[u32], text: &str) {
    const ZOOM: u32 = 4;
    let data: Arc<Vec<u8>> = Arc::new(font.data.to_vec());
    let mut fonts = parley::FontContext::new();
    let blob = parley::fontique::Blob::new(data);
    let known = fonts.collection.register_fonts(blob, None);
    let family = known.first().expect("the font has a name").0;
    let family = fonts
        .collection
        .family_name(family)
        .expect("it has a name")
        .to_owned();
    let mut layouts = parley::LayoutContext::<[u8; 4]>::new();
    layouts.has_whole_advances = true;
    layouts.whole_advances = Some(tuned.clone());
    let mut spots = Vec::new();
    let mut top = 2;
    for size in sizes {
        for line in text.split('|') {
            let mut builder = layouts.ranged_builder(&mut fonts, line, 1.0, true);
            builder.push_default(parley::FontFamily::named(&family));
            builder.push_default(parley::StyleProperty::FontSize(*size as f32));
            let weight = parley::FontWeight::new(font.weight);
            builder.push_default(parley::StyleProperty::FontWeight(weight));
            // As the compositor does it, as joined letters have no drawing of their own
            let features = parley::FontFeatures::Source(r#""liga" 0, "clig" 0, "calt" 0"#.into());
            builder.push_default(parley::StyleProperty::FontFeatures(features));
            let mut layout = builder.build(line);
            layout.break_all_lines(None);
            let items = layout.lines().flat_map(|l| l.items().collect::<Vec<_>>());
            for item in items {
                let parley::PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                for glyph in run.positioned_glyphs() {
                    let coords = &font.coords;
                    let id = glyph.id as u16;
                    let letter = font.cx.glyph((font.data, 1, 0), *size as f32, coords, id);
                    let Some(letter) = letter else { continue };
                    let (x, y) = (glyph.x.round() as i32 + 3, top + *size as i32);
                    for (i, _) in letter
                        .pixels
                        .iter()
                        .enumerate()
                        .filter(|(_, is_on)| **is_on)
                    {
                        let (i, width) = (i as i32, letter.width as i32);
                        spots.push((x + letter.left + i % width, y + letter.top + i / width));
                    }
                }
            }
            top += (*size as f32 * 1.35).round() as i32;
        }
        top += 4;
    }
    let width = spots.iter().map(|(x, _)| x + 4).max().unwrap_or(1) as u32;
    let mut picture =
        image::GrayImage::from_pixel(width * ZOOM, top as u32 * ZOOM, image::Luma([255]));
    for (x, y) in spots {
        for at in 0..ZOOM * ZOOM {
            let (x, y) = (x as u32 * ZOOM + at % ZOOM, y as u32 * ZOOM + at / ZOOM);
            if x < picture.width() && y < picture.height() {
                picture.put_pixel(x, y, image::Luma([0]));
            }
        }
    }
    picture.save(out).expect("the picture can be written");
}

/// ASCII, and what languages with Latin letters need besides
fn usual() -> String {
    let others = "€‘’‚“”„–—…•‹›™ŴŵẀẁẂẃẄẅẞȘșȚțǍǎǦǧ";
    let all = ('!'..='~').chain('¡'..='¬').chain('®'..='ſ');
    all.chain(others.chars()).collect()
}

fn draw(font: &mut Font, weight: f32, size: u32, chars: &str) {
    println!("# What isn't here is drawn by itself. See TUNED.md.");
    println!("pixel-size: {size}\nweight: {weight}");
    for c in chars.chars() {
        let Some(letter) = font.letter(c, size as f32).filter(|l| l.width > 0) else {
            continue;
        };
        let glyph = font.face.glyph_index(c).expect("it has a letter");
        let wide = font.face.glyph_hor_advance(glyph).unwrap_or(0);
        let wide = f32::from(wide) * size as f32 / f32::from(font.face.units_per_em());
        println!("\n# {c}\nu+{:04x}:", u32::from(c));
        for row in letter.pixels.chunks_exact(letter.width as usize) {
            let row: String = row
                .iter()
                .map(|is_on| if *is_on { '@' } else { '.' })
                .collect();
            println!("    {row}");
        }
        let right = wide.round() as i32 - letter.left - letter.width as i32;
        println!(
            "\n    left-bearing: {}\n    right-bearing: {right}",
            letter.left
        );
        println!("    shift-up: {}", -letter.top - letter.height as i32);
    }
}

fn check(font: &mut Font, sizes: &[u32]) {
    for size in sizes {
        let mut found: BTreeMap<&str, String> = BTreeMap::new();
        let mut count = 0;
        for c in usual().chars() {
            let (Some(real), Some(letter)) = (font.letter(c, LARGE), font.letter(c, *size as f32))
            else {
                continue;
            };
            let faults = faults(c, &real, &letter, *size as f32 / LARGE);
            count += usize::from(!faults.is_empty());
            for fault in faults {
                found.entry(fault).or_default().push(c);
            }
        }
        println!("{size} px: {count}");
        for (fault, chars) in found {
            println!("    {fault}: {chars}");
        }
    }
}

fn faults(c: char, real: &HardGlyph, letter: &HardGlyph, scale: f32) -> Vec<&'static str> {
    let (ink, paper) = (letter.parts(true), letter.parts(false));
    // Without specks that nobody could see in this size
    let least = (0.3 / (scale * scale)) as usize;
    let count = |is_ink| {
        real.areas(is_ink)
            .iter()
            .filter(|area| **area >= least)
            .count()
    };
    let (real_ink, real_paper) = (count(true), count(false));
    // In some fonts, the ring of Å is part of the letter, but ours never is. An accent can't always be in the middle.
    let real_ink = real_ink + usize::from(c == 'Å' && real_ink == 1);
    let has_accent = ('À'..='ž').contains(&c) || c >= 'Ǎ' && c < '\u{2000}';
    let is_lower = (letter.height as f32) < real.height as f32 * scale - 1.6;
    let all = [
        (ink > real_ink, "has come apart"),
        (ink < real_ink, "parts have become one"),
        (paper > real_paper, "has more holes"),
        (paper < real_paper, "has fewer holes"),
        (is_lower, "has lost a stroke"),
        (
            !has_accent && different(real) < 0.06 && different(letter) > 0.3,
            "has different halves",
        ),
    ];
    let all = all.into_iter().filter(|(is_so, _)| *is_so);
    all.map(|(_, fault)| fault).collect()
}

/// How much of the left half isn't like the right one
fn different(letter: &HardGlyph) -> f32 {
    let rows = letter.pixels.chunks_exact(letter.width.max(1) as usize);
    let pairs = rows.flat_map(|row| row.iter().zip(row.iter().rev()));
    let all = letter.pixels.iter().filter(|is_on| **is_on).count();
    pairs.filter(|(a, b)| a != b).count() as f32 / all.max(1) as f32
}

/// Without empty rows and columns around it
fn crop(letter: HardGlyph) -> HardGlyph {
    let width = letter.width.max(1) as usize;
    let on = letter
        .pixels
        .iter()
        .enumerate()
        .filter(|(_, is_on)| **is_on);
    let at: Vec<_> = on.map(|(i, _)| (i % width, i / width)).collect();
    let all = |of: fn(&(usize, usize)) -> usize| {
        let all = at.iter().map(of);
        (
            all.clone().min().unwrap_or(0),
            all.max().map_or(0, |last| last + 1),
        )
    };
    let ((left, right), (top, bottom)) = (all(|at| at.0), all(|at| at.1));
    let rows = letter.pixels.chunks_exact(width).take(bottom).skip(top);
    HardGlyph {
        left: letter.left + left as i32,
        top: letter.top + top as i32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
        pixels: rows.flat_map(|row| row[left..right].to_vec()).collect(),
    }
}
