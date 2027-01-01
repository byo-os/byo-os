//! What someone has chosen, and which fonts and styles there are to choose from.

use std::cmp::Reverse;

use byo::Prop;
use byo_kit::find::rank;
use byo_kit::native::Native;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, tr_later, tr_now};

use crate::answer;
use crate::library::{Family, Library};

/// The usual sizes
pub const SIZES: [f64; 17] = [
    9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 48.0, 64.0, 72.0,
    96.0,
];

/// How small and large text can be
pub const RANGE: (f64, f64) = (1.0, 999.0);

/// The font of the system in which all letters are as wide as each other, as in CSS. The other one has no name.
pub const MONO: &str = "monospace";

/// All that there is to choose, besides the family
const PARTS: [&str; 4] = ["search", "style", "size", "preview"];

/// Lists of families: what a category is, and what it is called
const CATEGORIES: [(&str, &str); 7] = [
    ("sans-serif", tr_later!("Sans serif")),
    ("serif", tr_later!("Serif")),
    (MONO, tr_later!("Monospaced")),
    ("handwriting", tr_later!("Handwriting")),
    ("display", tr_later!("font", "Display")),
    ("symbols", tr_later!("Symbols")),
    ("emoji", tr_later!("Emoji")),
];

/// One of the styles of a family
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub weight: u16,
    pub is_italic: bool,
    /// In percent of the normal width
    pub stretch: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            weight: 400,
            is_italic: false,
            stretch: 100.0,
        }
    }
}

impl Look {
    /// For a `text`
    pub fn props(&self) -> Vec<Prop> {
        let mut props = vec![val("font-weight", self.weight.to_string())];
        if self.is_italic {
            props.push(val("font-style", "italic"));
        }
        if self.stretch != 100.0 {
            props.push(val("font-stretch", format!("{}%", self.stretch)));
        }
        props
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// Empty for the font of the system
    pub family: String,
    pub size: f64,
    pub look: Look,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 14.0,
            look: Look::default(),
        }
    }
}

/// A size that someone has typed, or that an app says
pub fn size_of(text: &str) -> Option<f64> {
    let size: f64 = text.trim().replace(',', ".").parse().ok()?;
    let size = (size * 100.0).round() / 100.0;
    (size >= RANGE.0 && size <= RANGE.1).then_some(size)
}

impl Choice {
    /// What an app says
    pub fn read(props: &[Prop]) -> Self {
        let usual = Look::default();
        Self {
            family: get(props, "family").unwrap_or_default().trim().to_owned(),
            size: get(props, "size").and_then(size_of).unwrap_or(14.0),
            look: Look {
                weight: number(props, "weight")
                    .map_or(usual.weight, |w| w.round().clamp(1.0, 1000.0) as u16),
                is_italic: has(props, "italic") && get(props, "italic") != Some("false"),
                stretch: number(props, "stretch")
                    .map_or(usual.stretch, |s| s.clamp(25.0, 400.0) as f32),
            },
        }
    }

    /// The app says something new. What it hasn't changed stays as people have chosen it.
    pub fn follow(&mut self, old: &Self, new: &Self) {
        if new.family != old.family {
            self.family.clone_from(&new.family);
        }
        if new.size != old.size {
            self.size = new.size;
        }
        if new.look != old.look {
            self.look = new.look;
        }
    }
}

/// What an app wants people to choose from
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Only fonts of these, or of all if there are none
    pub categories: Vec<String>,
    parts: Vec<&'static str>,
    pub sizes: Vec<f64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            categories: Vec::new(),
            parts: PARTS.to_vec(),
            sizes: SIZES.to_vec(),
        }
    }
}

fn words(list: &str) -> impl Iterator<Item = &str> {
    let words = list.split(|c: char| c == ',' || c.is_whitespace());
    words.filter(|w| !w.is_empty())
}

impl Limits {
    pub fn read(props: &[Prop]) -> Self {
        let categories = words(get(props, "category").unwrap_or_default());
        let categories = categories.filter(|c| CATEGORIES.iter().any(|(name, _)| name == c));
        let parts = get(props, "parts").map(|parts| {
            let is_wanted = |part: &&&str| words(parts).any(|w| w == **part);
            PARTS.iter().filter(is_wanted).copied().collect()
        });
        let sizes = words(get(props, "sizes").unwrap_or_default());
        let mut sizes: Vec<_> = sizes.filter_map(size_of).take(100).collect();
        sizes.sort_by(f64::total_cmp);
        sizes.dedup();
        if sizes.is_empty() {
            sizes = SIZES.to_vec();
        }
        Self {
            categories: categories.map(str::to_owned).collect(),
            parts: parts.unwrap_or_else(|| PARTS.to_vec()),
            sizes,
        }
    }

    pub fn has(&self, part: &str) -> bool {
        self.parts.contains(&part)
    }

    /// Whether the font of the system without a name is the one with letters of the same width.
    pub fn is_mono(&self) -> bool {
        self.categories == [MONO]
    }

    /// Whether the dialog of the platform can show exactly this. It can have either everything or only families.
    pub fn can_platform(&self, native: &Native) -> bool {
        let widget = match (self.has("style"), self.has("size")) {
            (true, true) => "font-dialog",
            (false, false) => "font-family-dialog",
            _ => return false,
        };
        let has_category =
            self.categories.is_empty() || (self.is_mono() && !native.has("no-monospaced"));
        has_category && native.has_panel(widget)
    }

    fn allows(&self, category: &str) -> bool {
        self.categories.is_empty() || self.categories.iter().any(|c| c == category)
    }
}

/// One in the list of families
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry {
    /// The font of the system, whichever that is
    System,
    /// The same for programs and terminals
    Mono,
    /// Which one of the library
    Family(usize),
}

impl Entry {
    /// What the app gets to know
    pub fn family(self, library: &Library) -> &str {
        match self {
            Self::System => "",
            Self::Mono => MONO,
            Self::Family(i) => library.families.get(i).map_or("", |f| f.name.as_str()),
        }
    }
}

/// What people know a family as
pub fn label<'a>(family: &'a str, limits: &Limits) -> &'a str {
    match family {
        "" if !limits.is_mono() => tr!("System font"),
        "" | MONO => tr!("System monospaced"),
        name => name,
    }
}

/// For `font-family`, unless the name has something in it that would end it.
fn quoted(name: &str) -> Option<String> {
    let is_usable = !name.contains([',', '"', '\'', '$', '\\']);
    is_usable.then(|| format!("\"{name}\""))
}

/// Have a `text` be in a family.
pub fn put_family(props: &mut Vec<Prop>, class: &str, family: &str, limits: &Limits) {
    let is_mono = family == MONO || (family.is_empty() && limits.is_mono());
    let class = match is_mono {
        true => format!("{class} font-mono"),
        false => class.to_owned(),
    };
    props.push(val("class", class));
    if !is_mono && !family.is_empty() {
        props.extend(quoted(family).map(|f| val("font-family", f)));
    }
}

fn is_usable(family: &Family) -> bool {
    !family.is_disabled() && quoted(&family.name).is_some()
}

/// The lists that there is something in: what each is, and what it is called
pub fn categories(
    library: &Library,
    recent: &[String],
    limits: &Limits,
) -> Vec<(&'static str, &'static str)> {
    let has_any = |category: &str| {
        let mut all = library.families.iter().filter(|f| is_usable(f));
        all.any(|f| f.first().style.category == category)
    };
    let mut kinds: Vec<_> = CATEGORIES
        .into_iter()
        .filter(|(c, _)| limits.allows(c) && has_any(c))
        .collect();
    if kinds.len() < 2 {
        // It would be the same as all of them.
        kinds.clear();
    }
    let mut all = vec![("all", tr!("All fonts"))];
    if !entries(library, recent, limits, "recent", "").is_empty() {
        all.push(("recent", tr!("Recently used")));
    }
    all.extend(
        kinds
            .into_iter()
            .map(|(kind, label)| (kind, tr_now!(label))),
    );
    all
}

/// The families in one of these lists that are what someone has typed. The best is the first then.
pub fn entries(
    library: &Library,
    recent: &[String],
    limits: &Limits,
    category: &str,
    text: &str,
) -> Vec<Entry> {
    let is_in = |family: &Family| {
        let own = family.first().style.category;
        is_usable(family) && limits.allows(own) && (own == category || category == "all")
    };
    let mut all = Vec::new();
    if category == "recent" {
        let at = |name: &String| {
            let mut families = library.families.iter();
            families.position(|f| f.name == *name && is_usable(f))
        };
        let known = recent.iter().filter_map(at);
        let known = known.filter(|i| limits.allows(library.families[*i].first().style.category));
        all.extend(known.map(Entry::Family));
    } else {
        let is_mono = limits.is_mono();
        let own = if is_mono { MONO } else { "sans-serif" };
        if category == "all" || category == own {
            all.push(Entry::System);
        }
        if !is_mono && limits.allows(MONO) && ["all", MONO].contains(&category) {
            all.push(Entry::Mono);
        }
        let families = library.families.iter().enumerate();
        let families = families.filter(|(_, f)| is_in(f));
        all.extend(families.map(|(i, _)| Entry::Family(i)));
    }
    if text.trim().is_empty() {
        return all;
    }
    let ranked = all.into_iter().filter_map(|entry| {
        let name = label(entry.family(library), limits);
        Some((rank(&[name], text)?, entry))
    });
    let mut ranked: Vec<_> = ranked.collect();
    ranked.sort_by_key(|(rank, _)| Reverse(*rank));
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

/// A style, and what the font calls it
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub name: String,
    pub look: Look,
}

/// The styles of a family. Those of fonts that nobody knows are the usual four.
pub fn styles(family: Option<&Family>) -> Vec<Named> {
    let fonts = family.into_iter().flat_map(|f| &f.fonts);
    let fonts = fonts.filter(|f| !f.is_disabled);
    let named = fonts.flat_map(answer::named).map(|style| {
        let small = style.name.to_lowercase();
        let says_it = ["italic", "oblique", "slanted"];
        let says_it = says_it.iter().any(|word| small.contains(word));
        Named {
            name: match style.is_italic && !says_it {
                true => tr!("{style} Italic", style = style.name),
                false => style.name,
            },
            look: Look {
                weight: style.weight.round() as u16,
                is_italic: style.is_italic,
                stretch: style.stretch,
            },
        }
    });
    let mut all: Vec<_> = named.collect();
    if all.is_empty() {
        let usual = [
            (tr!("Regular"), tr!("Italic"), 400),
            (tr!("Bold"), tr!("Bold Italic"), 700),
        ];
        all.extend(usual.into_iter().flat_map(|(name, italic, weight)| {
            let look = |is_italic| Look {
                weight,
                is_italic,
                ..Look::default()
            };
            [(name, false), (italic, true)].map(|(name, is_italic)| Named {
                name: name.to_owned(),
                look: look(is_italic),
            })
        }));
    }
    let order = |named: &Named| {
        let Look {
            weight,
            is_italic,
            stretch,
        } = named.look;
        ((stretch * 100.0) as u32, weight, is_italic)
    };
    all.sort_by_key(order);
    // Optical sizes and so on aren't styles of their own here.
    all.dedup_by_key(|named| order(named));
    all
}

/// The style that is most like another one
pub fn closest(styles: &[Named], look: Look) -> Option<usize> {
    let distance = |named: &Named| {
        let other = named.look;
        let stretch = (other.stretch - look.stretch).abs() as u32;
        let weight = other.weight.abs_diff(look.weight);
        // Of two that are as close, the one that isn't between the usual ones
        let is_usual = other.weight == 400 || other.weight == 700;
        (
            stretch,
            other.is_italic != look.is_italic,
            weight,
            Reverse(is_usual),
        )
    };
    let all = styles.iter().enumerate();
    all.min_by_key(|(_, named)| distance(named)).map(|(i, _)| i)
}

/// Something to read in a font. What it doesn't have letters for would be in another one.
pub fn sample(family: Option<&Family>) -> String {
    let Some(style) = family.map(|f| &f.first().style) else {
        return PANGRAM.to_owned();
    };
    if style.category == "emoji" {
        return "😀 🎉 🐱 🍕 🚲".to_owned();
    }
    match style.scripts.first() {
        Some(&"Latn") | None => PANGRAM.to_owned(),
        Some(_) if style.scripts.contains(&"Latn") => PANGRAM.to_owned(),
        Some(script) => {
            let letters = crate::kind::letters(script).chars();
            letters.map(String::from).collect::<Vec<_>>().join(" ")
        }
    }
}

// It has all letters, which a translation wouldn't have.
const PANGRAM: &str = "The quick brown fox jumps over the lazy dog"; // Not translated

/// Whether the name of a family can be read in its own font
pub fn has_letters(family: &Family) -> bool {
    family.first().style.scripts.contains(&"Latn")
}

/// What an app hears
pub fn told(choice: &Choice, style: Option<&str>, limits: &Limits) -> Vec<Prop> {
    let mut props = vec![val("family", choice.family.as_str())];
    if limits.has("size") {
        props.push(val("size", choice.size.to_string()));
    }
    if limits.has("style") {
        let look = choice.look;
        props.push(val("weight", look.weight.to_string()));
        if look.is_italic {
            props.push(flag("italic"));
        }
        if look.stretch != 100.0 {
            props.push(val("stretch", look.stretch.to_string()));
        }
        props.extend(style.map(|s| val("style", s)));
    }
    props
}
