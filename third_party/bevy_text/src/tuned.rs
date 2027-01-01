//! BYO/OS: letters that someone has drawn by hand, for where those of [`crate::hard`] aren't good enough, and how wide strokes
//! are. There is a file for each font and size, such as `Inter-400-13.yaff`, with only the letters that are different, and
//! `strokes.txt` for all fonts. See `assets/fonts/tuned/TUNED.md`.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use parley::{FontData, WholeAdvances};
use skrifa::attribute::Style;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider, Tag};

use crate::hard::{HardGlyph, Hinters};
use crate::stand_ins::{Found, StandIns};

/// Larger files aren't read.
const MAX_FILE: u64 = 4 << 20;
/// Which fonts stand in for others
const STAND_INS: &str = "stand-ins.txt";
/// How many pixels a letter can have in each direction
const MAX_SIDE: usize = 128;
/// How many sizes of fonts are kept
const KEPT: usize = 32;

/// Signs above letters, or none for what is below or beside them, and pairs of letters without and with them
const WITH_ACCENTS: [(char, &str); 12] = [
    ('\0', "CÇcçAĄaądďEĘeęGĢgģIĮiįKĶkķLĻlļLĽlľNŅnņRŖrŗSŞsşTŢtţtťUŲuųSȘsșTȚtț"),
    ('\u{300}', "AÀEÈIÌOÒUÙaàeèıìoòuùWẀwẁ"),
    ('\u{301}', "AÁEÉIÍOÓUÚYÝaáeéıíoóuúyýCĆcćLĹlĺNŃnńRŔrŕSŚsśZŹzźWẂwẃ"),
    ('\u{302}', "AÂEÊIÎOÔUÛaâeêıîoôuûCĈcĉGĜgĝHĤhĥJĴȷĵSŜsŝWŴwŵYŶyŷ"),
    ('\u{303}', "AÃNÑOÕaãnñoõIĨıĩUŨuũ"),
    ('\u{304}', "AĀaāEĒeēIĪıīOŌoōUŪuū"),
    ('\u{306}', "AĂaăEĔeĕGĞgğIĬıĭOŎoŏUŬuŭИЙийУЎуў"),
    ('\u{307}', "CĊcċEĖeėGĠgġIİZŻzż"),
    ('\u{308}', "AÄEËIÏOÖUÜaäeëıïoöuüyÿYŸWẄwẅЕЁеёІЇії"),
    ('\u{30a}', "AÅaåUŮuů"),
    ('\u{30b}', "OŐoőUŰuű"),
    ('\u{30c}', "CČcčDĎEĚeěNŇnňRŘrřSŠsšTŤZŽzžAǍaǎGǦgǧ"),
];

/// Latin, Greek and Cyrillic letters have some space between them. Others can be connected.
const APART: [RangeInclusive<char>; 4] = [
    '!'..='\u{24f}',
    '\u{370}'..='\u{52f}',
    '\u{1e00}'..='\u{1eff}',
    '\u{2018}'..='\u{201e}',
];
/// The same for these, but not for what makes longer lines
const SIGNS: &str = "!\"#$%&'()*,.:;?@[]{}“”‘’„‚«»¿¡";

/// All that people have said about letters of whole pixels
#[derive(Debug, Default)]
pub struct Tuned {
    folders: Vec<PathBuf>,
    rules: Vec<Rule>,
    stand_ins: StandIns,
    known: Mutex<Vec<(Key, Arc<Letters>)>>,
    hinters: Mutex<Hinters>,
}

#[derive(Debug, PartialEq)]
struct Key {
    font: (u64, u32),
    size: u32,
    coords: Vec<i16>,
}

/// What is different for a font in one size
#[derive(Debug, Default)]
pub struct Letters {
    /// By the glyph
    pub glyphs: HashMap<u16, HardGlyph>,
    /// How many pixels more than in the font they take up
    wider: HashMap<u16, i32>,
    /// What letters with accents are without them
    bases: HashMap<u16, u16>,
    /// What is above those with accents
    above: HashMap<u16, char>,
    marks: HashMap<char, HardGlyph>,
    pairs: HashMap<(u16, u16), i32>,
    strokes: Option<Strokes>,
    /// What is there instead of Chinese, Japanese and Korean
    pub(crate) stand_in: Option<Found>,
    /// Those that may not touch others, and what they look like once that is known
    apart: Mutex<HashMap<u16, Option<Option<Arc<HardGlyph>>>>>,
}

/// How wide strokes are
#[derive(Clone, Copy, Debug, PartialEq)]
enum Strokes {
    /// So many pixels, of upright and of flat ones
    Exactly(f32, f32),
    /// Than in the font
    Wider(f32),
}

/// A line of `strokes.txt`
#[derive(Debug, PartialEq)]
struct Rule {
    family: Option<String>,
    weights: RangeInclusive<u16>,
    sizes: RangeInclusive<u16>,
    strokes: Strokes,
}

/// A letter in a file
#[derive(Clone, Debug)]
pub struct Letter {
    /// Which character it is
    pub c: char,
    /// What it looks like, unless that is as always
    pub glyph: Option<HardGlyph>,
    /// How many pixels are free behind it, if that isn't what the font says
    pub right: Option<i32>,
    /// How much closer or farther away others are behind it, in pixels
    pub pairs: Vec<(char, i32)>,
}

impl Tuned {
    /// What is in later folders counts more.
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self::with_installed(folders, &[])
    }

    /// `installed` has the folders with fonts that `stand-ins.txt` can name, but that don't have to be there.
    pub fn with_installed(folders: Vec<PathBuf>, installed: &[PathBuf]) -> Self {
        let mut rules = Vec::new();
        let mut stand_ins = StandIns::default();
        for folder in &folders {
            // Those for one family count more than those for all.
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let paths = entries.map(|entry| entry.path());
            let is_one = |p: &PathBuf| p.extension().is_some_and(|e| e == "strokes");
            let mut paths: Vec<_> = paths.filter(is_one).collect();
            paths.sort();
            paths.insert(0, folder.join("strokes.txt"));
            for path in paths {
                match read(&path).map(|text| parse_rules(&text)) {
                    Some(Ok(more)) => rules.extend(more),
                    Some(Err(error)) => bevy_log::warn!("{}: {error}", path.display()),
                    None => {}
                }
            }
            let path = folder.join(STAND_INS);
            if let Some(text) = read(&path)
                && let Err(error) = stand_ins.add(&text, folder, installed)
            {
                bevy_log::warn!("{}: {error}", path.display());
            }
        }
        Self {
            folders,
            rules,
            stand_ins,
            known: Mutex::default(),
            hinters: Mutex::default(),
        }
    }

    /// `id` stands for the font, and has to be another one for each.
    pub(crate) fn letters(
        &self,
        font: &FontRef,
        id: (u64, u32),
        size: f32,
        coords: &[i16],
    ) -> Arc<Letters> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let is_it = |k: &Key| k.font == id && k.size == size.to_bits() && k.coords == coords;
        if let Some((_, letters)) = known.iter().find(|(k, _)| is_it(k)) {
            return letters.clone();
        }
        let location: Vec<_> = coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
        let stem = crate::hard::stem(font, size, &location, None).unwrap_or(size / 14.0);
        let new = Arc::new(self.read(font, id, size, coords, stem).unwrap_or_default());
        if known.len() >= KEPT {
            known.remove(0);
        }
        let key = Key {
            font: id,
            size: size.to_bits(),
            coords: coords.to_vec(),
        };
        known.push((key, new.clone()));
        new
    }

    fn read(
        &self,
        font: &FontRef,
        id: (u64, u32),
        size: f32,
        coords: &[i16],
        stem: f32,
    ) -> Option<Letters> {
        let location: Vec<_> = coords
            .iter()
            .map(|c| NormalizedCoord::from_bits(*c))
            .collect();
        let (family, weight, style) = name(font, &location)?;
        let fits = |rule: &&Rule| {
            rule.family.as_ref().is_none_or(|f| *f == family)
                && rule.weights.contains(&weight)
                && rule.sizes.contains(&(size.round() as u16))
        };
        let mut letters = Letters {
            strokes: self.rules.iter().rfind(fits).map(|rule| rule.strokes),
            stand_in: self.stand_ins.find(font, id, &family, weight, size, &location),
            ..Letters::default()
        };
        // Only whole sizes have files.
        let is_whole = (size - size.round()).abs() < 0.01;
        let size = size.round();
        let paths = self.folders.iter();
        let paths = paths.map(|f| f.join(format!("{family}-{weight}{style}-{size}.yaff")));
        for (mark, pairs) in WITH_ACCENTS {
            let id = |c| u16::try_from(font.charmap().map(c)?.to_u32()).ok();
            let pairs: Vec<char> = pairs.chars().collect();
            for pair in pairs.chunks_exact(2) {
                if let (Some(base), Some(accented)) = (id(pair[0]), id(pair[1])) {
                    letters.bases.insert(accented, base);
                    if mark != '\0' {
                        letters.above.insert(accented, mark);
                    }
                }
            }
        }
        // Letters of some fonts are all equally wide, and have to stay in their columns.
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(&location));
        let wide = |c| metrics.advance_width(font.charmap().map(c)?);
        if wide('i') != wide('W') {
            let all = APART.into_iter().flatten().filter(|c| c.is_alphanumeric() || SIGNS.contains(*c));
            let ids = all.filter_map(|c| u16::try_from(font.charmap().map(c)?.to_u32()).ok());
            letters.apart = Mutex::new(ids.map(|id| (id, None)).collect());
        }
        // Accents for all fonts, by how wide their strokes are
        let pixels = letters.stems(stem).0.round().max(1.0);
        let marks = self.folders.iter().filter(|_| size < 18.0);
        let marks = marks.map(|f| f.join(format!("marks-{pixels}.yaff")));
        let paths = marks.chain(paths.filter(|_| is_whole));
        for path in paths {
            match read(&path).map(|text| parse(&text)) {
                Some(Ok(all)) => letters.add(font, size, &location, all),
                Some(Err(error)) => bevy_log::warn!("{}: {error}", path.display()),
                None => {}
            }
        }
        Some(letters)
    }
}

impl Letters {
    fn add(&mut self, font: &FontRef, size: f32, location: &[NormalizedCoord], all: Vec<Letter>) {
        let map = font.charmap();
        let glyph = |c: char| u16::try_from(map.map(c)?.to_u32()).ok();
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(location));
        for letter in all {
            if let (true, Some(glyph)) = (is_mark(letter.c), &letter.glyph) {
                self.marks.insert(letter.c, glyph.clone());
            }
            let Some(id) = glyph(letter.c) else {
                continue;
            };
            let usual = metrics.advance_width(id.into()).unwrap_or(0.0).round() as i32;
            let drawn = letter.glyph.as_ref().map(|g| g.left + g.width as i32);
            if let (Some(drawn), Some(right)) = (drawn, letter.right) {
                self.wider.insert(id, (drawn + right).max(0) - usual);
            }
            for (other, by) in letter.pairs {
                if let Some(other) = glyph(other) {
                    self.pairs.insert((id, other), by);
                }
            }
            if let Some(glyph) = letter.glyph {
                self.glyphs.insert(id, glyph);
            }
        }
    }

    /// Calls `draw` for letters that weren't needed before
    fn apart(
        &self,
        id: u16,
        draw: impl FnOnce() -> Option<HardGlyph>,
    ) -> Option<Arc<HardGlyph>> {
        let mut apart = self.apart.lock().unwrap_or_else(PoisonError::into_inner);
        let known = apart.get_mut(&id)?;
        known.get_or_insert_with(|| draw().map(Arc::new)).clone()
    }

    /// How much closer or farther away the second one is. Those with accents are like those without, if nothing else is known.
    fn pair(&self, one: u16, other: u16) -> Option<i32> {
        let base = |id: u16| self.bases.get(&id).copied().unwrap_or(id);
        let all = [
            (one, other),
            (base(one), other),
            (one, base(other)),
            (base(one), base(other)),
        ];
        all.iter().find_map(|pair| self.pairs.get(pair)).copied()
    }

    /// The letter without its accent, and what was drawn for that one and the accent, if anything
    pub(crate) fn base(&self, glyph: u16) -> Option<(u16, Option<&HardGlyph>, Option<&HardGlyph>)> {
        let base = *self.bases.get(&glyph)?;
        let mark = self.above.get(&glyph).and_then(|mark| self.marks.get(mark));
        let tuned = self.glyphs.get(&base);
        (tuned.is_some() || mark.is_some()).then_some((base, tuned, mark))
    }

    /// How wide upright and flat strokes of a font are that has them `stem` pixels wide
    pub(crate) fn stems(&self, stem: f32) -> (f32, f32) {
        match self.strokes {
            Some(Strokes::Exactly(upright, flat)) => (upright, flat),
            Some(Strokes::Wider(by)) => ((stem + by).max(0.5), (stem + by).max(0.5)),
            None => (stem, stem),
        }
    }
}

impl WholeAdvances for Tuned {
    fn change(
        &self,
        font: &FontData,
        size: f32,
        coords: &[i16],
        glyphs: &[u32],
        advances: &mut [f32],
    ) {
        let (id, data) = ((font.data.id(), font.index), font.data.as_ref());
        let Ok(font) = FontRef::from_index(font.data.as_ref(), font.index) else {
            return;
        };
        let letters = self.letters(&font, id, size, coords);
        let location: Vec<_> = coords
            .iter()
            .map(|c| NormalizedCoord::from_bits(*c))
            .collect();
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(&location));
        let shape = |glyph: u16| {
            letters.apart(glyph, || {
                let mut hinters = self.hinters.lock().unwrap_or_else(PoisonError::into_inner);
                hinters.glyph(self, (data, id.0, id.1), size, coords, glyph)
            })
        };
        // Words have to be farther apart than letters with strokes of this width.
        let blank = font.charmap().map(' ').map(|id| id.to_u32());
        let between = (size * 0.3).ceil().max(3.0) as i32;
        let mut before = 0.0;
        for (i, advance) in advances.iter_mut().enumerate() {
            let glyph = |i: usize| u16::try_from(*glyphs.get(i)?).ok();
            let Some(id) = glyph(i) else {
                continue;
            };
            if let Some(found) = &letters.stand_in {
                let usual = metrics.advance_width(id.into()).unwrap_or(0.0).round();
                if let Some(wide) = found.advance(id, usual) {
                    *advance += wide - usual;
                    before = *advance;
                    continue;
                }
            }
            let wider = letters.wider.get(&id).copied();
            let wider = wider.or_else(|| letters.wider.get(letters.bases.get(&id)?).copied());
            let pair = glyph(i + 1).and_then(|next| letters.pair(id, next));
            let usual = metrics.advance_width(id.into()).unwrap_or(0.0).round();
            let wider = wider.unwrap_or(0) as f32;
            *advance = match pair {
                Some(by) => usual + wider + by as f32,
                // What the font says about pairs is still in there.
                None => *advance + wider,
            };
            // Strokes that got wider than in the font can touch the next letter.
            let next = glyph(i + 1).filter(|_| pair.is_none());
            if let Some((one, other)) = next.and_then(|next| Some((shape(id)?, shape(next)?))) {
                let space = one.space_to(&other, *advance as i32).unwrap_or(1);
                *advance += (1 - space).clamp(0, 2) as f32;
            }
            let around = (i > 0 && Some(u32::from(id)) == blank)
                .then(|| Some((shape(glyph(i - 1)?)?, shape(glyph(i + 1)?)?)));
            if let Some((one, other)) = around.flatten() {
                let space = one.space_to(&other, (before + *advance) as i32);
                *advance += (between - space.unwrap_or(between)).clamp(0, 2) as f32;
            }
            before = *advance;
        }
    }
}

/// What is wrong with the files in a folder
pub fn mistakes(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<_> = entries.map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, ""));
        let mut add = |what: String| found.push(format!("{name}: {what}"));
        let text = || read(&path).ok_or("it can't be read, or is too large".to_owned());
        match kind {
            _ if path.is_dir() => {}
            "md" => {}
            "txt" if name == STAND_INS => {
                let mut all = StandIns::default();
                match text().and_then(|text| all.add(&text, folder, &[])) {
                    Ok(()) => all.mistakes().into_iter().for_each(&mut add),
                    Err(error) => add(error),
                }
            }
            "strokes" | "txt" => {
                if let Err(error) = text().and_then(|text| parse_rules(&text)) {
                    add(error);
                }
            }
            "yaff" => {
                let parts: Vec<&str> = stem.split('-').collect();
                let is_number = |part: &str| part.parse::<u16>().is_ok();
                let size = match parts[..] {
                    ["marks", _] => 17,
                    [_, weight, size] | [_, weight, "italic", size]
                        if is_number(weight) && is_number(size) =>
                    {
                        size.parse().unwrap_or(0)
                    }
                    _ => {
                        add("its name isn't like Inter-400-13.yaff or Inter-400-italic-13.yaff".into());
                        continue;
                    }
                };
                let letters = match text().and_then(|text| parse(&text)) {
                    Ok(letters) => letters,
                    Err(error) => {
                        add(error);
                        continue;
                    }
                };
                let mut known = std::collections::HashSet::new();
                for Letter { c, glyph, .. } in letters {
                    if !known.insert(c) {
                        add(format!("{c} is there twice"));
                    }
                    let Some(glyph) = glyph else { continue };
                    let (top, bottom) = (-glyph.top, -glyph.top - glyph.height as i32);
                    if !glyph.pixels.contains(&true) {
                        add(format!("{c} is empty"));
                    }
                    if top > size * 3 / 2 || bottom < -size / 2 || glyph.width as i32 > size * 2 {
                        add(format!("{c} is too large, or too high or low"));
                    }
                }
            }
            _ => add("nobody reads this".into()),
        }
    }
    found
}

/// Something above or below letters
fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

fn read(path: &Path) -> Option<String> {
    let is_ok = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
    std::fs::read_to_string(path).ok().filter(|_| is_ok)
}

/// `Quicksand` for `Quicksand Medium`. Old programs only know four styles for each family, so fonts put other weights into that name.
fn without_weight(family: &str) -> &str {
    const WEIGHTS: [&str; 12] = [
        "Thin", "ExtraLight", "Extra Light", "Light", "Medium", "SemiBold", "Semi Bold", "DemiBold", "ExtraBold", "Extra Bold",
        "Black", "Heavy",
    ];
    // The longest first, as `Light` is the end of `Extra Light`
    let found = WEIGHTS.iter().filter_map(|w| family.strip_suffix(w)?.strip_suffix(' '));
    found.min_by_key(|rest| rest.len()).unwrap_or(family)
}

/// What files for a font begin with: its family without spaces, its weight, and its style
fn name(font: &FontRef, location: &[NormalizedCoord]) -> Option<(String, u16, &'static str)> {
    let of = |id| font.localized_strings(id).english_or_first();
    let typographic = of(StringId::TYPOGRAPHIC_FAMILY_NAME);
    let family: String = match typographic {
        Some(family) => family.chars().collect(),
        None => without_weight(&of(StringId::FAMILY_NAME)?.chars().collect::<String>()).to_owned(),
    };
    let mut family: String = family.chars().filter(|c| c.is_alphanumeric()).collect();
    let attributes = font.attributes();
    // Narrow ones often belong to the same family, but need other letters.
    match attributes.stretch.ratio() {
        wide if wide < 0.95 && !family.contains("Condensed") => family += "Condensed",
        wide if wide > 1.05 && !family.contains("Expanded") => family += "Expanded",
        _ => {}
    }
    let axis = font
        .axes()
        .iter()
        .position(|a| a.tag() == Tag::new(b"wght"));
    let weight = match axis {
        Some(axis) => {
            let has = location.get(axis).map_or(0.0, |c| c.to_f32());
            let away = |weight: &u16| {
                let at = font.axes().location([("wght", f32::from(*weight))]);
                let at = at.coords().get(axis).map_or(0.0, |c| c.to_f32());
                ((at - has).abs() * 10000.0) as u32
            };
            // What is beyond the last weight is the same as that one, and 400 is the one to have then.
            let usual = [400, 700, 500, 600, 300, 800, 200, 900, 100];
            usual.into_iter().min_by_key(away)?
        }
        None => attributes.weight.value().round() as u16,
    };
    let style = match attributes.style {
        Style::Normal => "",
        _ => "-italic",
    };
    Some((family, weight, style))
}

/// Reads lines such as `Inter 400-500 11-16 =1`, or `* 600-900 9-14 +0.3`: a family without spaces or all, weights, sizes, and how
/// wide strokes are, or how much wider than in the font. With `=2/1`, upright ones have 2 pixels, and flat ones 1. The last one that fits counts.
fn parse_rules(text: &str) -> Result<Vec<Rule>, String> {
    let range = |text: &str| {
        let (from, to) = text.split_once('-').unwrap_or((text, text));
        Some(from.parse().ok()?..=to.parse().ok()?)
    };
    let rule = |line: &str| {
        let mut parts = line.split_whitespace();
        let family = parts.next()?;
        let (weights, sizes) = (range(parts.next()?)?, range(parts.next()?)?);
        let strokes = parts.next()?;
        let strokes = match strokes.strip_prefix('=') {
            Some(widths) => {
                let (upright, flat) = widths.split_once('/').unwrap_or((widths, widths));
                let width = |text: &str| {
                    let width = text.parse::<f32>().ok();
                    width.filter(|w| (1.0..=16.0).contains(w))
                };
                Strokes::Exactly(width(upright)?, width(flat)?)
            }
            None => {
                let by = strokes.parse::<f32>().ok()?;
                let is_ok = strokes.starts_with(['+', '-']) && by.abs() <= 4.0;
                Strokes::Wider(is_ok.then_some(by)?)
            }
        };
        parts.next().is_none().then(|| Rule {
            family: (family != "*").then(|| family.to_owned()),
            weights,
            sizes,
            strokes,
        })
    };
    let lines = text.lines().enumerate();
    let lines = lines.map(|(i, line)| (i + 1, line.split('#').next().unwrap_or("").trim()));
    lines
        .filter(|(_, line)| !line.is_empty())
        .map(|(i, line)| rule(line).ok_or(format!("line {i}: this isn't a rule")))
        .collect()
}

/// Reads the part of the yaff format that we need: `u+0041:` or `'A':`, rows of `.` and `@`, and `left-bearing`, `right-bearing`,
/// `shift-up` and `right-kerning` below them. All else that starts a line is about the font, and isn't used.
pub fn parse(text: &str) -> Result<Vec<Letter>, String> {
    let mut all: Vec<Letter> = Vec::new();
    let mut labels: Vec<char> = Vec::new();
    let mut rows: Vec<&str> = Vec::new();
    let (mut left, mut up, mut right, mut pairs) = (0, 0, None, None::<Vec<(char, i32)>>);
    // A last line that ends the last letter
    for (number, line) in text.lines().chain(["end: "]).enumerate() {
        let error = |what: &str| Err(format!("line {}: {what}", number + 1));
        let inner = line.trim();
        if inner.is_empty() || line.starts_with('#') {
            continue;
        }
        let whole = |value: &str| {
            let value = value.trim().parse::<i32>().ok();
            value.filter(|v| v.unsigned_abs() as usize <= MAX_SIDE)
        };
        if line.starts_with([' ', '\t']) {
            let pair = inner.rsplit_once(char::is_whitespace);
            let pair = pair.and_then(|(label, by)| Some((character(label.trim())?, whole(by)?)));
            if let (Some(pairs), Some(pair)) = (&mut pairs, pair) {
                pairs.push(pair);
            } else if inner == "right-kerning:" {
                pairs = Some(Vec::new());
            } else if let Some((key, value)) = inner.split_once(':') {
                match (key, whole(value)) {
                    ("left-bearing", Some(value)) => left = value,
                    ("right-bearing", Some(value)) => right = Some(value),
                    ("shift-up", Some(value)) => up = value,
                    ("left-bearing" | "right-bearing" | "shift-up", None) => {
                        return error("this isn't a number");
                    }
                    _ => {}
                }
            } else if !labels.is_empty() && inner != "-" {
                if !inner.bytes().all(|b| matches!(b, b'.' | b'@')) {
                    return error("rows only have . and @");
                }
                let is_even = rows.first().is_none_or(|first| first.len() == inner.len());
                if !is_even || inner.len() > MAX_SIDE || rows.len() >= MAX_SIDE {
                    return error("all rows of a letter need the same length");
                }
                rows.push(inner);
            }
            continue;
        }
        if !rows.is_empty() || pairs.is_some() {
            let height = rows.len() as i32;
            let glyph = (height > 0).then(|| HardGlyph {
                left,
                top: -up - height,
                width: rows[0].len() as u32,
                height: height as u32,
                pixels: rows
                    .iter()
                    .flat_map(|r| r.bytes().map(|b| b == b'@'))
                    .collect(),
            });
            let pairs = pairs.take().unwrap_or_default();
            all.extend(labels.drain(..).map(|c| Letter {
                c,
                glyph: glyph.clone(),
                right,
                pairs: pairs.clone(),
            }));
            rows.clear();
            (left, up, right) = (0, 0, None);
        }
        let label = inner.strip_suffix(':').map(str::trim);
        let is_character = label.is_some_and(|l| l.starts_with(['u', 'U', '\'']) && l.len() > 2);
        match label.and_then(character) {
            Some(c) => labels.push(c),
            None if is_character => return error("only single characters can be changed"),
            None => labels.clear(),
        }
    }
    Ok(all)
}

/// `u+0041` or `'A'`
fn character(label: &str) -> Option<char> {
    if let Some(quoted) = label.strip_prefix('\'').and_then(|l| l.strip_suffix('\'')) {
        let mut chars = quoted.chars();
        return chars.next().filter(|_| chars.next().is_none());
    }
    let code = label
        .strip_prefix("u+")
        .or_else(|| label.strip_prefix("U+"))?;
    char::from_u32(u32::from_str_radix(code, 16).ok()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn weights_are_no_part_of_a_family() {
        let of = |name: &str| super::without_weight(name).to_owned();
        assert_eq!(of("Quicksand Medium"), "Quicksand");
        assert_eq!(of("Lato Extra Light"), "Lato");
        assert_eq!(of("Highlight"), "Highlight");
        assert_eq!(of("Source Serif 4"), "Source Serif 4");
    }
}
