//! BYO/OS: letters of Chinese, Japanese and Korean that someone has drawn for small sizes. They have so many strokes that nothing
//! readable can be made from their outlines there. So for letters of whole pixels, those of fonts that are made of pixels stand in
//! for them, whatever the font is. `stand-ins.txt` says which, see `assets/fonts/tuned/TUNED.md`.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::hard::{Fine, HardGlyph, is_of_pixels, outline};
use crate::pcf::Pcf;

/// Larger fonts aren't read.
const MAX_FILE: u64 = 16 << 20;
/// What fonts begin with that don't have to be there, see `assets/fonts/tuned/TUNED.md`
const INSTALLED: &str = "installed:";
const WITHOUT: &str = "without:";
/// How many fonts the characters are kept of
const KEPT: usize = 8;
/// Fonts with one of these have letters that something can stand in for, and where they are in a line is compared with them.
const USUAL: [char; 6] = ['国', '國', '日', '한', 'あ', 'ア'];

/// What can be replaced: ideographs, kana, bopomofo, syllables of Korean, and the signs for them
const RANGES: [RangeInclusive<char>; 7] = [
    '\u{2e80}'..='\u{9fff}',
    '\u{a960}'..='\u{a97f}',
    '\u{ac00}'..='\u{d7ff}',
    '\u{f900}'..='\u{faff}',
    '\u{fe30}'..='\u{fe4f}',
    '\u{ff00}'..='\u{ffef}',
    '\u{20000}'..='\u{3ffff}',
];

/// Signs as wide as an ideograph
const SIGNS: [RangeInclusive<char>; 2] = ['\u{3000}'..='\u{303f}', '\u{ff00}'..='\u{ffef}'];

/// Parts of the names of fonts, and the language that they are for
const NAMES: [(&str, &[&str]); 4] = [
    (
        "ko",
        &["nanum", "malgun", "batang", "dotum", "gulim", "baekmuk", "sdgothicneo", "pretendard", "korean"],
    ),
    (
        "zh-Hant",
        &["jhenghei", "mingliu", "uming", "ukai", "lihei", "traditional"],
    ),
    (
        "zh-Hans",
        &["wenquanyi", "yahei", "simsun", "simhei", "hiraginosansgb", "droidsansfallback", "simplified"],
    ),
    (
        "ja",
        &["gothic", "mincho", "ipa", "takao", "hiragino", "meiryo", "kochi", "sazanami", "mplus", "japanese"],
    ),
];
/// The ends of names, such as Noto Sans CJK JP
const ENDS: [(&str, &[&str]); 4] = [
    ("ja", &["jp"]),
    ("ko", &["kr"]),
    ("zh-Hans", &["sc", "cn"]),
    ("zh-Hant", &["tc", "hk", "tw"]),
];

/// A line of `stand-ins.txt`
#[derive(Debug)]
struct StandIn {
    language: String,
    sizes: RangeInclusive<u16>,
    /// The size that its pixels are whole at
    size: f32,
    path: PathBuf,
    /// Characters that aren't drawn well in it, and come from the next one
    without: String,
    font: OnceLock<Option<Font>>,
}

#[derive(Debug)]
enum Font {
    /// Its letters are made of squares, as large as a pixel at one size.
    Outlines(Vec<u8>),
    Pictures(Pcf),
}

/// All fonts that can stand in for others
#[derive(Debug, Default)]
pub(crate) struct StandIns {
    all: Vec<Arc<StandIn>>,
    chars: Mutex<Vec<((u64, u32), Arc<Chars>)>>,
}

type Chars = HashMap<u16, char>;

/// Those for a font in one size
#[derive(Debug)]
pub(crate) struct Found {
    /// The best ones are first. Others are for characters that these don't have.
    fonts: Vec<(Arc<StandIn>, OnceLock<i32>)>,
    chars: Arc<Chars>,
    /// The middle of its letters, from the baseline
    middle: f32,
    is_bold: bool,
}

impl Font {
    fn new(data: Vec<u8>) -> Option<Self> {
        if Pcf::is_one(&data) {
            return Pcf::new(data).map(Self::Pictures);
        }
        FontRef::new(&data).is_ok().then_some(Self::Outlines(data))
    }

    fn has(&self, c: char) -> bool {
        match self {
            Self::Outlines(data) => outlines_of(data, c).is_some(),
            // Old fonts for several languages have signs such as ， in only one place, and some are bolder than all else. Ours are better.
            Self::Pictures(font) => !SIGNS.iter().any(|r| r.contains(&c)) && font.has(c),
        }
    }

    /// How many pixels the next letter is away, at the size that it is drawn at
    fn advance(&self, c: char, size: f32) -> Option<f32> {
        match self {
            Self::Outlines(data) => {
                let (font, id) = outlines_of(data, c)?;
                let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
                Some(metrics.advance_width(id)?.round())
            }
            Self::Pictures(font) => font.advance(c),
        }
    }

    fn glyph(&self, c: char, size: f32) -> Option<HardGlyph> {
        match self {
            Self::Outlines(data) => {
                let (font, id) = outlines_of(data, c)?;
                Some(Fine::new(&outline(&font, size, &[], None, id)?, 1).glyph())
            }
            Self::Pictures(font) => font.glyph(c),
        }
    }
}

fn outlines_of(data: &[u8], c: char) -> Option<(FontRef<'_>, GlyphId)> {
    let font = FontRef::new(data).ok()?;
    let id = font.charmap().map(c).filter(|id| id.to_u32() != 0)?;
    Some((font, id))
}

impl StandIn {
    fn font(&self) -> Option<&Font> {
        let read = || {
            let is_ok = std::fs::metadata(&self.path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            let data = std::fs::read(&self.path).ok().filter(|_| is_ok);
            let font = data.and_then(Font::new);
            if font.is_none() {
                bevy_log::warn!("{} can't be read", self.path.display());
            }
            font
        };
        self.font.get_or_init(read).as_ref()
    }
}

impl StandIns {
    /// `folder` is where the text is from. Fonts that someone can install are in one of the `installed` folders, or left out.
    pub(crate) fn add(&mut self, text: &str, folder: &Path, installed: &[PathBuf]) -> Result<(), String> {
        for (i, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut new = parse(line).ok_or(format!("line {}: this isn't a stand-in", i + 1))?;
            new.path = match new.path.to_str().and_then(|p| p.strip_prefix(INSTALLED)) {
                Some(path) => match installed.iter().map(|f| f.join(path)).find(|p| p.is_file()) {
                    Some(path) => path,
                    None => continue,
                },
                None => folder.join(&new.path),
            };
            // What is said later counts more.
            self.all.insert(0, Arc::new(new));
        }
        Ok(())
    }

    /// What is wrong with the fonts
    pub(crate) fn mistakes(&self) -> Vec<String> {
        let wrong = self.all.iter().filter(|s| s.font().is_none());
        wrong.map(|s| format!("{} isn't a font", s.path.display())).collect()
    }

    /// `id` stands for the font, and `family` is its name without spaces.
    pub(crate) fn find(
        &self,
        font: &FontRef,
        id: (u64, u32),
        family: &str,
        weight: u16,
        size: f32,
        location: &[NormalizedCoord],
    ) -> Option<Found> {
        let whole = size.round() as u16;
        let mut fonts: Vec<_> = self.all.iter().filter(|s| s.sizes.contains(&whole)).collect();
        if fonts.is_empty() {
            return None;
        }
        let middle = USUAL.iter().find_map(|c| {
            let path = outline(font, size, location, None, font.charmap().map(*c)?)?;
            (!is_of_pixels(&path)).then(|| Fine::new(&path, 16).middle() / 16.0)
        })?;
        let language = language(font, family);
        fonts.sort_by_key(|s| s.language != language);
        Some(Found {
            fonts: fonts.into_iter().map(|s| (s.clone(), OnceLock::new())).collect(),
            chars: self.chars(font, id),
            middle,
            is_bold: weight >= 600,
        })
    }

    fn chars(&self, font: &FontRef, id: (u64, u32)) -> Arc<Chars> {
        let mut all = self.chars.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, chars)) = all.iter().find(|(known, _)| *known == id) {
            return chars.clone();
        }
        let mut chars = Chars::new();
        for (c, glyph) in font.charmap().mappings() {
            let c = char::from_u32(c).filter(|c| RANGES.iter().any(|r| r.contains(c)));
            if let (Some(c), Ok(glyph)) = (c, u16::try_from(glyph.to_u32())) {
                // Parts of ideographs and old forms often have the same glyph as the usual one.
                let is_usual = matches!(c, '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}');
                match chars.entry(glyph) {
                    std::collections::hash_map::Entry::Occupied(mut known) if is_usual => {
                        known.insert(c);
                    }
                    std::collections::hash_map::Entry::Occupied(_) => {}
                    std::collections::hash_map::Entry::Vacant(free) => {
                        free.insert(c);
                    }
                }
            }
        }
        let chars = Arc::new(chars);
        if all.len() >= KEPT {
            all.remove(0);
        }
        all.push((id, chars.clone()));
        chars
    }
}

impl Found {
    /// The character, what has it, the size that this is drawn at, and how far it has to go down
    fn font(&self, glyph: u16) -> Option<(char, &Font, f32, &OnceLock<i32>)> {
        let c = *self.chars.get(&glyph)?;
        self.fonts.iter().find_map(|(one, down)| {
            let font = one.font().filter(|font| !one.without.contains(c) && font.has(c))?;
            Some((c, font, one.size, down))
        })
    }

    /// How wide it is, if it is `usual` pixels wide in the font. It can need more room there.
    pub(crate) fn advance(&self, glyph: u16, usual: f32) -> Option<f32> {
        let (c, font, size, _) = self.font(glyph)?;
        let more = f32::from(u8::from(self.is_bold));
        Some((font.advance(c, size)? + more).max(usual))
    }

    pub(crate) fn glyph(&self, glyph: u16, usual: f32) -> Option<HardGlyph> {
        let (c, font, size, down) = self.font(glyph)?;
        let own = font.advance(c, size)?;
        let down = *down.get_or_init(|| {
            let middle = |g: HardGlyph| g.top as f32 + g.height as f32 / 2.0;
            let middle = USUAL.iter().find_map(|c| font.glyph(*c, size)).map(middle);
            (self.middle - middle.unwrap_or(self.middle)).round() as i32
        });
        let mut new = font.glyph(c, size)?;
        new.left += ((own.max(usual) - own) / 2.0).floor() as i32;
        new.top += down;
        if self.is_bold {
            new = bold(&new);
        }
        Some(new)
    }
}

/// All strokes are a pixel wider, but not where that would close the last one between two of them.
fn bold(glyph: &HardGlyph) -> HardGlyph {
    let width = glyph.width as usize;
    let rows = glyph.pixels.chunks_exact(width.max(1));
    let pixels = rows.flat_map(|row| {
        let has = |x: usize| row.get(x).copied().unwrap_or(false);
        (0..=width).map(move |x| has(x) || (x > 0 && has(x - 1) && !has(x + 1)))
    });
    HardGlyph {
        pixels: pixels.collect(),
        width: glyph.width + 1,
        ..*glyph
    }
}

/// A line such as `ja 11-13 12 pixels/ByoPixelJP-12.otf`: a language, the sizes that it is for, the one that it is drawn at, and the font
fn parse(line: &str) -> Option<StandIn> {
    let mut parts = line.split_whitespace();
    let language = parts.next()?.to_owned();
    let sizes = parts.next()?;
    let (from, to) = sizes.split_once('-').unwrap_or((sizes, sizes));
    let size: u16 = parts.next()?.parse().ok()?;
    let path = parts.next()?.into();
    let without = parts.next().map_or(Some(""), |p| p.strip_prefix(WITHOUT))?;
    parts.next().is_none().then_some(StandIn {
        language,
        sizes: from.parse().ok()?..=to.parse().ok()?,
        size: f32::from(size),
        path,
        without: without.to_owned(),
        font: OnceLock::new(),
    })
}

/// Which language a font is made for, as many ideographs look different in each
fn language(font: &FontRef, family: &str) -> &'static str {
    let family = family.to_lowercase();
    let by_end = ENDS.iter().find(|(_, ends)| ends.iter().any(|end| family.ends_with(end)));
    if let Some((language, _)) = by_end {
        return language;
    }
    let by_name = NAMES.iter().find(|(_, names)| names.iter().any(|name| family.contains(name)));
    if let Some((language, _)) = by_name {
        return language;
    }
    // The old code pages that it says it is for
    let pages = font.os2().ok().and_then(|os2| os2.ul_code_page_range_1()).unwrap_or(0);
    let all = [(17, "ja"), (18, "zh-Hans"), (19, "ko"), (20, "zh-Hant")];
    let mut all = all.iter().filter(|(bit, _)| pages >> bit & 1 == 1);
    match (all.next(), all.next()) {
        (Some((_, language)), None) => language,
        _ => "zh-Hans",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_keeps_strokes_apart() {
        let glyph = |rows: [&str; 2]| HardGlyph {
            left: 1,
            top: -2,
            width: rows[0].len() as u32,
            height: 2,
            pixels: rows.iter().flat_map(|r| r.bytes().map(|b| b == b'@')).collect(),
        };
        assert_eq!(bold(&glyph(["@.@..", "@...@"])), glyph(["@.@@..", "@@..@@"]));
    }

    #[test]
    fn lines() {
        let mut all = StandIns::default();
        let folder = Path::new("/fonts");
        all.add("# nothing\nja 11-13 12 pixels/a.otf # kana\nko 15 15 b.otf\n", folder, &[]).unwrap();
        assert_eq!(all.all[1].sizes, 11..=13);
        assert_eq!(all.all[1].path, Path::new("/fonts/pixels/a.otf"));
        assert_eq!(all.all[0].sizes, 15..=15);
        let error = all.add("ja 11-13 pixels/a.otf", folder, &[]).unwrap_err();
        assert!(error.starts_with("line 1"), "{error}");
    }

    #[test]
    fn some_are_only_there_if_they_are_installed() {
        let folder = std::env::temp_dir().join(format!("byo-stand-ins-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("song")).unwrap();
        let text = "zh-Hans 14 14 installed:song/a.pcf without:真";
        let mut all = StandIns::default();
        let installed = [folder.join("nothing"), folder.clone()];
        all.add(text, Path::new("/fonts"), &installed).unwrap();
        assert!(all.all.is_empty() && all.mistakes().is_empty());
        std::fs::write(folder.join("song/a.pcf"), crate::pcf::tests::one_letter()).unwrap();
        all.add(text, Path::new("/fonts"), &installed).unwrap();
        assert_eq!(all.all[0].without, "真");
        assert!(all.add("ja 12 12 a.otf 真", &folder, &[]).is_err());
        let font = all.all[0].font().unwrap();
        assert!(font.has('国') && !font.has('國'));
        assert_eq!(font.advance('国', 14.0), Some(5.0));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
