//! What is in files with fonts, without reading more of them than necessary. They can come from
//! anywhere, so nothing in them is believed.

use std::io::{Read, Seek, SeekFrom};

use byo_kit::out::clean;
use byo_kit::tr;
use ttf_parser::cmap::{Format, Subtable};
use ttf_parser::{Face, PlatformId, RawFaceTables, name_id};

use crate::kind::{self, Facts};

/// Larger files aren't fonts, or too large to show. The largest known ones have 40 MB.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;

/// The largest table that isn't outlines
const MAX_TABLE: u64 = 4 * 1024 * 1024;

/// How many fonts one file can have
const MAX_FACES: u32 = 256;

const MAX_AXES: u16 = 64;
const MAX_INSTANCES: usize = 200;

/// The longest name of anything in a font
const MAX_NAME: usize = 120;

/// The longest text in a font, such as its license
const MAX_TEXT: usize = 8000;

#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub tag: String,
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Not for people
    pub is_hidden: bool,
}

/// A style that a variable font has a name for
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub name: String,
    pub values: Vec<(String, f32)>,
}

/// One font of a file: a style of a family, or many of them if it is variable
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub family: String,
    pub name: String,
    pub weight: (u16, u16),
    /// In percent of the normal width
    pub stretch: (f32, f32),
    pub is_italic: bool,
    pub is_color: bool,
    pub category: &'static str,
    /// As in ISO 15924
    pub scripts: Vec<&'static str>,
    pub axes: Vec<Axis>,
    pub instances: Vec<Instance>,
}

/// What people may want to know about a font
#[derive(Debug, Default, Clone, PartialEq)]
pub struct About {
    /// Name of a prop, and the text
    pub texts: Vec<(&'static str, String)>,
    pub glyphs: u16,
}

/// Where the tables of a font are
struct Directory(Vec<([u8; 4], u64, usize)>);

type Tables = Vec<([u8; 4], Vec<u8>)>;

/// These say what a font is. The outlines are most of a file.
const FACTS: [&[u8; 4]; 9] = [
    b"head", b"hhea", b"maxp", b"name", b"OS/2", b"cmap", b"fvar", b"post", b"hmtx",
];

const OUTLINES: [&[u8; 4]; 4] = [b"loca", b"glyf", b"CFF ", b"CFF2"];

/// Those that only fonts in color have
const COLORS: [&[u8; 4]; 4] = [b"COLR", b"CBDT", b"sbix", b"SVG "];

pub fn short(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes(bytes.try_into().ok()?))
}

pub fn long(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn part(file: &mut (impl Read + Seek), at: u64, length: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
    let mut rest = file.by_ref().take(length as u64);
    rest.read_to_end(&mut data).map_err(|e| e.to_string())?;
    match data.len() == length {
        true => Ok(data),
        false => Err(tr!("The file is incomplete").into()),
    }
}

/// Where the fonts in a file start
fn starts(file: &mut (impl Read + Seek)) -> Result<Vec<u64>, String> {
    let head = part(file, 0, 12).map_err(|_| tr!("This file isn’t a font"))?;
    match &head[..4] {
        [0, 1, 0, 0] | b"true" | b"OTTO" => Ok(vec![0]),
        b"ttcf" => {
            let count = long(&head, 8).unwrap_or(0);
            if !(1..=MAX_FACES).contains(&count) {
                return Err(tr!("The file has no fonts, or too many").into());
            }
            let list = part(file, 12, count as usize * 4)?;
            let starts = (0..count as usize).filter_map(|i| long(&list, i * 4));
            Ok(starts.map(u64::from).collect())
        }
        b"wOFF" | b"wOF2" => Err(tr!(
            "Web fonts (WOFF) can’t be installed. Use the TTF or OTF version of this font"
        )
        .into()),
        _ => Err(tr!("This file isn’t a font").into()),
    }
}

impl Directory {
    fn read(file: &mut (impl Read + Seek), start: u64) -> Result<Self, String> {
        let head = part(file, start, 12)?;
        let count = usize::from(short(&head, 4).unwrap_or(0));
        let list = part(file, start + 12, count * 16)?;
        let record = |r: &[u8]| {
            let tag = r[..4].try_into().ok()?;
            Some((tag, u64::from(long(r, 8)?), long(r, 12)? as usize))
        };
        Ok(Self(list.chunks_exact(16).filter_map(record).collect()))
    }

    fn has(&self, tag: &[u8; 4]) -> bool {
        self.0.iter().any(|t| t.0 == *tag)
    }

    fn load(&self, file: &mut (impl Read + Seek), tags: &[&[u8; 4]]) -> Result<Tables, String> {
        let mut tables = Tables::new();
        for (tag, at, length) in &self.0 {
            if tags.contains(&tag) && !tables.iter().any(|t| t.0 == *tag) {
                let most = match OUTLINES.contains(&tag) {
                    true => MAX_FILE,
                    false => MAX_TABLE,
                };
                if *length as u64 > most {
                    return Err(tr!("The file is too large").into());
                }
                tables.push((*tag, part(file, *at, *length)?));
            }
        }
        Ok(tables)
    }
}

fn table<'a>(tables: &'a Tables, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let found = tables.iter().find(|t| t.0 == *tag);
    found.map(|t| t.1.as_slice())
}

fn face(tables: &Tables) -> Result<Face<'_>, String> {
    let get = |tag| table(tables, tag);
    let raw = RawFaceTables {
        head: get(b"head").unwrap_or_default(),
        hhea: get(b"hhea").unwrap_or_default(),
        maxp: get(b"maxp").unwrap_or_default(),
        name: get(b"name"),
        os2: get(b"OS/2"),
        cmap: get(b"cmap"),
        fvar: get(b"fvar"),
        post: get(b"post"),
        hmtx: get(b"hmtx"),
        loca: get(b"loca"),
        glyf: get(b"glyf"),
        cff: get(b"CFF "),
        cff2: get(b"CFF2"),
        ..RawFaceTables::default()
    };
    Face::from_raw_tables(raw).map_err(|_| tr!("The font is damaged or isn’t supported").into())
}

/// A text in a font, in English if there is one
fn text(face: &Face, id: u16, most: usize) -> Option<String> {
    let mut all: Vec<_> = face
        .names()
        .into_iter()
        .filter(|n| n.name_id == id)
        .collect();
    all.sort_by_key(|n| match (n.platform_id, n.language_id) {
        (PlatformId::Windows, 0x409) => 0,
        // Of other countries
        (PlatformId::Windows, l) if l & 0x3ff == 9 => 1,
        (PlatformId::Unicode, _) => 2,
        (PlatformId::Macintosh, 0) => 3,
        _ => 4,
    });
    let text = all.iter().find_map(|n| match n.platform_id {
        // What isn't ASCII depends on the language there.
        PlatformId::Macintosh if n.name.is_ascii() => String::from_utf8(n.name.to_vec()).ok(),
        _ => n.to_string(),
    })?;
    let text = clean(&text.replace("\r\n", "\n").replace('\r', "\n"), most);
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// On one line, so that it can be in a table
fn name(face: &Face, ids: &[u16]) -> Option<String> {
    let name = ids.iter().find_map(|id| text(face, *id, MAX_NAME))?;
    Some(name.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Which characters there are. Of several tables, it is the one with the most.
fn characters<'a>(face: &Face<'a>) -> Option<Subtable<'a>> {
    let all = face.tables().cmap?.subtables.into_iter();
    all.filter_map(|table| {
        let is_symbol = table.platform_id == PlatformId::Windows && table.encoding_id == 0;
        let rank = match table.format {
            // The first isn't for text, and the others have the same character for everything.
            Format::UnicodeVariationSequences(_)
            | Format::MixedCoverage
            | Format::ManyToOneRangeMappings(_) => return None,
            _ if is_symbol => 1,
            _ if !table.is_unicode() => return None,
            Format::SegmentedCoverage(_) => 3,
            _ => 2,
        };
        Some((rank, table))
    })
    .max_by_key(|(rank, _)| *rank)
    .map(|(_, table)| table)
}

fn glyph(table: &Subtable, c: char) -> Option<ttf_parser::GlyphId> {
    table.glyph_index(c.into()).filter(|g| g.0 != 0)
}

fn axes(face: &Face) -> Vec<Axis> {
    let all = face.variation_axes().into_iter().take(MAX_AXES.into());
    let axis = |a: ttf_parser::VariationAxis| {
        let tag = a.tag.to_string();
        // A space or a quote would end it in `font-variation-settings`.
        let is_usable = tag.trim_end().chars().all(|c| c.is_ascii_alphanumeric());
        let is_range = a.min_value <= a.def_value && a.def_value <= a.max_value;
        (is_usable && is_range && a.min_value < a.max_value).then(|| Axis {
            name: name(face, &[a.name_id]).unwrap_or_else(|| tag.clone()),
            tag,
            min: a.min_value,
            max: a.max_value,
            default: a.def_value,
            is_hidden: a.hidden,
        })
    };
    all.filter_map(axis).collect()
}

/// The named styles of a variable font
fn instances(face: &Face, fvar: Option<&[u8]>) -> Option<Vec<Instance>> {
    let fvar = fvar?;
    let field = |at| short(fvar, at).map(usize::from);
    let (start, axes, axis_size) = (field(4)?, field(8)?, field(10)?);
    let (count, size) = (field(12)?, field(14)?);
    if axes > MAX_AXES.into() || size < 4 + 4 * axes {
        return None;
    }
    let tag = |i: usize| {
        let at = start + i * axis_size;
        let tag = fvar.get(at..at + 4)?;
        Some(String::from_utf8_lossy(tag).into_owned())
    };
    let tags: Vec<_> = (0..axes).map(tag).collect::<Option<_>>()?;
    let instance = |i: usize| {
        let at = start + axes * axis_size + i * size;
        let value = |n: usize| {
            let fixed = long(fvar, at + 4 + 4 * n)? as i32;
            Some((tags[n].clone(), (f64::from(fixed) / 65536.0) as f32))
        };
        Some(Instance {
            name: name(face, &[short(fvar, at)?])?,
            values: (0..axes).map(value).collect::<Option<_>>()?,
        })
    };
    Some((0..count.min(MAX_INSTANCES)).filter_map(instance).collect())
}

/// Percent for the classes in fonts
fn percent(class: u16) -> f32 {
    const ALL: [f32; 9] = [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0];
    let index = usize::from(class).wrapping_sub(1);
    ALL.get(index).copied().unwrap_or(100.0)
}

fn style(file: &mut (impl Read + Seek), start: u64) -> Result<Style, String> {
    let directory = Directory::read(file, start)?;
    let tables = directory.load(file, &FACTS)?;
    let face = face(&tables)?;
    if face.number_of_glyphs() == 0 {
        return Err(tr!("The font has no characters").into());
    }
    let table = characters(&face).ok_or(tr!("The font has no characters that can be typed"))?;
    let family = name(&face, &[name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY]);
    let family = family.ok_or(tr!("The font has no name"))?;

    let axes = axes(&face);
    let range = |tag: &str| {
        let axis = axes.iter().find(|a| a.tag == tag);
        axis.map(|a| (a.min, a.max))
    };
    let weight = face.weight().to_number();
    let weight = if weight == 0 { 400 } else { weight.min(1000) };
    let weights = range("wght").map(|(a, b)| (a.clamp(1.0, 1000.0), b.clamp(1.0, 1000.0)));
    let stretch = percent(face.width().to_number());

    let facts = Facts {
        family: &family,
        os2: self::table(&tables, b"OS/2").unwrap_or_default(),
        post: self::table(&tables, b"post").unwrap_or_default(),
        has: &|c| glyph(&table, c).is_some(),
    };
    let scripts = kind::scripts(&facts);
    let is_italic = face.is_italic();
    let category = kind::category(&facts, &scripts).unwrap_or_else(|| {
        // Only few don't say it, so that the outlines are rarely needed.
        let all = [&FACTS[..], &OUTLINES[..]].concat();
        let tables = directory.load(file, &all).unwrap_or_default();
        let face = self::face(&tables).ok();
        let glyph = glyph(&table, 'H');
        let shape = face.zip(glyph).and_then(|(f, g)| kind::shape(&f, g));
        kind::of_shape(shape, is_italic)
    });

    let style = name(&face, &[name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY]);
    Ok(Style {
        // As fonts themselves call it
        name: style.unwrap_or_else(|| "Regular".into()), // Not translated
        weight: weights.map_or((weight, weight), |(a, b)| (a as u16, b as u16)),
        stretch: range("wdth").unwrap_or((stretch, stretch)),
        is_italic,
        is_color: COLORS.iter().any(|t| directory.has(t)),
        category,
        scripts,
        instances: instances(&face, self::table(&tables, b"fvar")).unwrap_or_default(),
        axes,
        family,
    })
}

/// The fonts in a file, with their indexes. Broken ones among them are left out, but it is an
/// error if there is no other.
pub fn styles(file: &mut (impl Read + Seek)) -> Result<Vec<(u32, Style)>, String> {
    let all: Vec<_> = starts(file)?.into_iter().map(|s| style(file, s)).collect();
    let error = all.iter().find_map(|s| s.as_ref().err().cloned());
    let good: Vec<_> = (0..)
        .zip(all)
        .filter_map(|(i, s)| Some((i, s.ok()?)))
        .collect();
    match good.is_empty() {
        true => Err(error.unwrap_or_else(|| tr!("This file isn’t a font").into())),
        false => Ok(good),
    }
}

/// Whether a whole file can be installed. Programs that aren't as careful will read it then.
pub fn check(data: &[u8]) -> Result<Vec<(u32, Style)>, String> {
    let mut file = std::io::Cursor::new(data);
    let starts = starts(&mut file)?;
    for (index, start) in (0..).zip(&starts) {
        let directory = Directory::read(&mut file, *start)?;
        let is_inside = |at: u64, length: usize| at + length as u64 <= data.len() as u64;
        if !directory.0.iter().all(|(_, at, l)| is_inside(*at, *l)) {
            return Err(tr!("The file is incomplete").into());
        }
        Face::parse(data, index).map_err(|e| e.to_string())?;
    }
    let styles = styles(&mut file)?;
    match styles.len() == starts.len() {
        true => Ok(styles),
        false => Err(tr!("One of the fonts in this file is damaged").into()),
    }
}

/// Read one font of a file, to look at it closely.
fn with_face<T>(
    file: &mut (impl Read + Seek),
    index: u32,
    f: impl FnOnce(&Face) -> T,
) -> Result<T, String> {
    let starts = starts(file)?;
    let start = starts
        .get(index as usize)
        .ok_or(tr!("The file doesn’t have this font"))?;
    let tables = Directory::read(file, *start)?.load(file, &FACTS)?;
    Ok(f(&face(&tables)?))
}

pub fn about(file: &mut (impl Read + Seek), index: u32) -> Result<About, String> {
    const TEXTS: [(&str, u16); 10] = [
        ("version", name_id::VERSION),
        ("copyright", name_id::COPYRIGHT_NOTICE),
        ("maker", name_id::MANUFACTURER),
        ("maker-url", name_id::VENDOR_URL),
        ("designer", name_id::DESIGNER),
        ("designer-url", name_id::DESIGNER_URL),
        ("description", name_id::DESCRIPTION),
        ("license", name_id::LICENSE),
        ("license-url", name_id::LICENSE_URL),
        ("sample", name_id::SAMPLE_TEXT),
    ];
    with_face(file, index, |face| About {
        texts: TEXTS
            .iter()
            .filter_map(|(name, id)| Some((*name, text(face, *id, MAX_TEXT)?)))
            .collect(),
        glyphs: face.number_of_glyphs(),
    })
}

/// What a character is called. Those that only one font has are called what it says.
fn describe(c: char, glyph: ttf_parser::GlyphId, face: &Face) -> String {
    let name = unicode_names2::name(c).map(|n| n.to_string());
    let name = name.or_else(|| face.glyph_name(glyph).map(str::to_owned));
    byo_kit::plain::line(&name.unwrap_or_default(), MAX_NAME)
}

/// All characters of a font, and what they are called.
///
/// This asks for each that there could be, as a broken table can list billions of them.
pub fn glyphs(file: &mut (impl Read + Seek), index: u32) -> Result<Vec<(char, String)>, String> {
    with_face(file, index, |face| {
        let Some(table) = characters(face) else {
            return Vec::new();
        };
        let all = ('\0'..=char::MAX).filter(|c| !c.is_control());
        all.filter_map(|c| Some((c, describe(c, glyph(&table, c)?, face))))
            .collect()
    })
}
