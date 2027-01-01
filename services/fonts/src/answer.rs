//! What others get to know about fonts.
//!
//! Lists are tables: a line with the names of the columns, and then one line for each item, with
//! tabs between the cells. So columns can be added later.

use std::cmp::Reverse;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::find::rank;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::{get, number};
use byo_kit::tr;

use crate::face::{self, Style};
use crate::library::{Family, Font, Library, Owner, open};

/// How many families there are in one answer, at most and usually
const MOST: usize = 10_000;
const USUAL: usize = 1000;

/// How many styles of a family are listed. No real one has as many.
const MAX_STYLES: usize = 500;

/// An answer that worked
#[derive(Debug, Default)]
pub struct Answer {
    pub props: Vec<Prop>,
    /// It may be too large for a prop.
    pub table: Option<String>,
}

fn line(cells: &[&str]) -> String {
    let cells = cells.iter().map(|c| c.replace(['\t', '\n', '\r'], " "));
    cells.collect::<Vec<_>>().join("\t") + "\n"
}

/// `400`, or `100-900`
fn range<T: PartialEq + ToString>((min, max): (T, T)) -> String {
    match min == max {
        true => min.to_string(),
        false => format!("{}-{}", min.to_string(), max.to_string()),
    }
}

/// How many styles people see in a font
fn style_count(style: &Style) -> usize {
    style.instances.len().max(1)
}

fn family_line(family: &Family) -> String {
    let first = family.first();
    let styles = || family.fonts.iter().map(|f| &f.style);
    let count: usize = styles().map(style_count).sum();
    let min = styles().map(|s| s.weight.0).min().unwrap_or(400);
    let max = styles().map(|s| s.weight.1).max().unwrap_or(400);
    let axes: Vec<_> = first.style.axes.iter().map(|a| a.tag.trim_end()).collect();
    let flags = [
        ("italic", styles().any(|s| s.is_italic)),
        ("variable", !axes.is_empty()),
        ("color", first.style.is_color),
        ("disabled", family.is_disabled()),
    ];
    let flags: Vec<_> = flags.iter().filter(|f| f.1).map(|f| f.0).collect();
    line(&[
        &family.name,
        &count.to_string(),
        &range((min, max)),
        &axes.join(" "),
        first.style.category,
        &flags.join(" "),
        &first.style.scripts.join(" "),
        family.from().name(),
        &family.added().to_string(),
        &first.path.to_string_lossy(),
        &first.index.to_string(),
    ])
}

/// The families that someone asks for with `?fonts`
pub fn families(library: &Library, props: &[Prop]) -> Answer {
    let text = get(props, "text").unwrap_or_default().trim();
    let is_wanted = |family: &&Family| {
        let style = &family.first().style;
        get(props, "category").is_none_or(|c| c.split_whitespace().any(|c| c == style.category))
            && get(props, "script").is_none_or(|s| style.scripts.contains(&s))
            && get(props, "from").is_none_or(|f| f == family.from().name())
    };
    let mut all: Vec<_> = library.families.iter().filter(is_wanted).collect();
    if !text.is_empty() {
        let ranked = all.into_iter();
        let ranked = ranked.filter_map(|f| Some((rank(&[f.name.as_str()], text)?, f)));
        let mut ranked: Vec<_> = ranked.collect();
        ranked.sort_by_key(|(rank, _)| Reverse(*rank));
        all = ranked.into_iter().map(|(_, family)| family).collect();
    }
    let count = |name| number(props, name).map(|n| n.max(0.0) as usize);
    let limit = count("limit").unwrap_or(USUAL).min(MOST);
    let part = all.iter().skip(count("offset").unwrap_or(0)).take(limit);
    let lines: Vec<_> = part.map(|f| family_line(f)).collect();
    let head = line(&[
        "family", "styles", "weights", "axes", "category", "flags", "scripts", "from", "added",
        "path", "index",
    ]);
    Answer {
        props: vec![
            val("count", lines.len().to_string()),
            val("total", all.len().to_string()),
            val("version", library.version.as_str()),
        ],
        table: Some(head + &lines.concat()),
    }
}

/// A style that people can choose
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub name: String,
    pub weight: f32,
    pub stretch: f32,
    pub is_italic: bool,
    /// For `font-variation-settings`
    pub variations: String,
}

/// The styles of a font: the ones that a variable font has names for, or else the only one
pub fn named(font: &Font) -> Vec<Named> {
    let style = &font.style;
    let weight = 400u16.clamp(style.weight.0, style.weight.1);
    let stretch = 100f32.clamp(style.stretch.0, style.stretch.1);
    if style.instances.is_empty() {
        return vec![Named {
            name: style.name.clone(),
            weight: weight.into(),
            stretch,
            is_italic: style.is_italic,
            variations: String::new(),
        }];
    }
    let named = style.instances.iter().map(|instance| {
        let value = |tag: &str| {
            let all = instance.values.iter();
            all.clone().find(|(t, _)| t == tag).map(|(_, value)| *value)
        };
        let is_usual = |tag: &str, value: f32| {
            let axis = style.axes.iter().find(|a| a.tag == tag);
            axis.is_none_or(|a| a.default == value)
        };
        // What isn't said adapts to the text, such as the optical size.
        let variations = instance.values.iter();
        let variations = variations.filter(|(tag, v)| tag == "wght" || !is_usual(tag, *v));
        let variations: Vec<_> = variations.map(|(tag, v)| format!("{tag} {v}")).collect();
        let leans =
            value("ital").is_some_and(|i| i > 0.5) || value("slnt").is_some_and(|s| s != 0.0);
        Named {
            name: instance.name.clone(),
            weight: value("wght").unwrap_or(weight.into()),
            stretch: value("wdth").unwrap_or(stretch),
            is_italic: style.is_italic || leans,
            variations: variations.join(", "),
        }
    });
    named.collect()
}

fn style_lines(font: &Font) -> Vec<String> {
    let lines = named(font).into_iter().map(|named| {
        line(&[
            &font.style.family,
            &named.name,
            &(named.weight as u16).to_string(),
            &named.stretch.to_string(),
            if named.is_italic { "italic" } else { "normal" },
            &named.variations,
            &font.path.to_string_lossy(),
            &font.index.to_string(),
            if font.is_disabled { "disabled" } else { "" },
        ])
    });
    lines.collect()
}

/// Which font `?font` and `?glyphs` are about
#[derive(Debug, Clone)]
pub enum Which {
    Family(Vec<Font>),
    /// It doesn't need to be installed.
    File(PathBuf, u32),
}

impl Which {
    pub fn read(library: &Library, props: &[Prop]) -> Result<Self, String> {
        if let Some(path) = get(props, "path").map(PathBuf::from) {
            let index = number(props, "index").unwrap_or(0.0) as u32;
            return match path.is_absolute() {
                true => Ok(Self::File(path, index)),
                false => Err(tr!("The path has to be absolute").into()),
            };
        }
        let name = get(props, "family").ok_or(tr!("No font was specified"))?;
        let family = library.find(name).ok_or(tr!("This font isn’t installed"))?;
        Ok(Self::Family(family.fonts.clone()))
    }

    /// All fonts of a file, or of a family. The best is the first.
    fn fonts(&self) -> Result<Vec<Font>, String> {
        let (path, index) = match self {
            Self::Family(fonts) => return Ok(fonts.clone()),
            Self::File(path, index) => (path, *index),
        };
        let styles = face::styles(&mut open(path)?)?;
        let mut fonts: Vec<_> = styles
            .into_iter()
            .map(|(index, style)| Font {
                path: path.clone(),
                index,
                style,
                from: Owner::User,
                is_disabled: false,
                added: 0,
            })
            .collect();
        fonts.sort_by_key(|f| f.index != index);
        Ok(fonts)
    }
}

/// All about one family, or the fonts in one file
pub fn font(which: &Which, library: &Library) -> Result<Answer, String> {
    let fonts = which.fonts()?;
    let first = fonts.first().ok_or(tr!("This font isn’t installed"))?;
    let about = face::about(&mut open(&first.path)?, first.index)?;
    let style = &first.style;
    let known = library.find(&style.family);

    let mut props = vec![
        val("family", style.family.as_str()),
        val("category", style.category),
        val("scripts", style.scripts.join(" ")),
        val("file", first.path.to_string_lossy()),
        val("index", first.index.to_string()),
        val("glyphs", about.glyphs.to_string()),
    ];
    if let Some(known) = known {
        props.push(val("from", known.from().name()));
        flag_if(&mut props, "disabled", known.is_disabled());
        let has = |s: &Style| {
            let mut all = known.fonts.iter().map(|f| &f.style);
            all.any(|k| (&k.name, k.is_italic) == (&s.name, s.is_italic))
        };
        if fonts.iter().all(|f| has(&f.style)) {
            props.push(flag("installed"));
        }
    }
    flag_if(&mut props, "color", style.is_color);
    props.extend(
        about
            .texts
            .iter()
            .map(|(name, text)| val(name, text.as_str())),
    );

    let axes = style.axes.iter().map(|a| {
        line(&[
            a.tag.trim_end(),
            &a.name,
            &a.min.to_string(),
            &a.max.to_string(),
            &a.default.to_string(),
            if a.is_hidden { "hidden" } else { "" },
        ])
    });
    let head = line(&["tag", "name", "min", "max", "default", "flags"]);
    if !style.axes.is_empty() {
        props.push(val("axes", head + &axes.collect::<String>()));
    }

    let head = line(&[
        "family",
        "name",
        "weight",
        "stretch",
        "style",
        "variations",
        "path",
        "index",
        "flags",
    ]);
    let styles = fonts.iter().flat_map(style_lines).take(MAX_STYLES);
    Ok(Answer {
        props,
        table: Some(head + &styles.collect::<String>()),
    })
}

/// The characters of a font
pub fn glyphs(which: &Which) -> Result<Answer, String> {
    let (path, index) = match which {
        Which::Family(fonts) => {
            let first = fonts.first().ok_or(tr!("This font isn’t installed"))?;
            (&first.path, first.index)
        }
        Which::File(path, index) => (path, *index),
    };
    let all = face::glyphs(&mut open(path)?, index)?;
    let lines = all
        .iter()
        .map(|(c, name)| line(&[&format!("{:04X}", u32::from(*c)), name]));
    Ok(Answer {
        props: vec![val("count", all.len().to_string())],
        table: Some(line(&["code", "name"]) + &lines.collect::<String>()),
    })
}
