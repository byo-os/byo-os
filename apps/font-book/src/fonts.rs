//! What `byo-fonts` says about fonts, see `FONTS.md`.

use byo::Prop;
use byo_kit::props::{get, has, number};

/// More than any list of fonts or characters has
const MAX_TABLE: u64 = 64 * 1024 * 1024;

/// How long a font is a new one, in seconds
const RECENT: u64 = 30 * 24 * 60 * 60;

/// Lines with cells, of which the first has the names of the columns
struct Table<'a> {
    columns: Vec<&'a str>,
    rows: Vec<Vec<&'a str>>,
}

impl<'a> Table<'a> {
    fn read(text: &'a str) -> Self {
        let mut lines = text.lines().map(|l| l.split('\t').collect::<Vec<_>>());
        Self {
            columns: lines.next().unwrap_or_default(),
            rows: lines.collect(),
        }
    }

    /// Make something of each row, for which one can ask by the name of a column.
    fn map<T>(&self, f: impl Fn(&dyn Fn(&str) -> &'a str) -> T) -> Vec<T> {
        let row = |row: &Vec<&'a str>| {
            f(&|name| {
                let column = self.columns.iter().position(|c| *c == name);
                column.and_then(|c| row.get(c).copied()).unwrap_or_default()
            })
        };
        self.rows.iter().map(row).collect()
    }
}

/// The table of an answer, which is in shared memory if it is large
pub fn table_of(props: &[Prop]) -> Result<String, String> {
    if let Some(text) = get(props, "text") {
        return Ok(text.to_owned());
    }
    let path = get(props, "path").ok_or("there is no answer")?;
    let data = byo::memory::read(path, MAX_TABLE).map_err(|e| e.to_string())?;
    String::from_utf8(data).map_err(|e| e.to_string())
}

fn owned(list: &str) -> Vec<String> {
    list.split_whitespace().map(str::to_owned).collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Family {
    pub name: String,
    pub styles: usize,
    pub category: String,
    pub scripts: Vec<String>,
    pub is_mine: bool,
    pub is_disabled: bool,
    pub added: u64,
}

impl Family {
    pub fn read_all(table: &str) -> Vec<Self> {
        Table::read(table).map(|cell| Self {
            name: cell("family").to_owned(),
            styles: cell("styles").parse().unwrap_or(1),
            category: cell("category").to_owned(),
            scripts: owned(cell("scripts")),
            is_mine: cell("from") == "user",
            is_disabled: cell("flags").split(' ').any(|f| f == "disabled"),
            added: cell("added").parse().unwrap_or(0),
        })
    }

    /// Whether it is in a list of the sidebar.
    pub fn is_in(&self, kind: &str, now: u64) -> bool {
        match kind.split_once(' ') {
            Some(("in", script)) => self.scripts.iter().any(|s| s == script),
            _ => match kind {
                "all" => true,
                "mine" => self.is_mine,
                "recent" => self.is_mine && self.added + RECENT > now,
                category => self.category == category,
            },
        }
    }
}

/// For `font-family`, unless the name has something in it that would end it.
pub fn quoted(name: &str) -> Option<String> {
    let is_usable = !name.contains([',', '"', '\'', '$', '\\']);
    is_usable.then(|| format!("\"{name}\""))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub family: String,
    pub name: String,
    pub weight: String,
    /// For `font-variation-settings`
    pub variations: String,
    pub path: String,
    pub index: String,
}

impl Style {
    /// What the style has for an axis
    pub fn value(&self, tag: &str) -> Option<f64> {
        let all = self.variations.split(',');
        let mut all = all.filter_map(|v| v.trim().split_once(' '));
        all.find(|(t, _)| *t == tag)?.1.parse().ok()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Axis {
    pub tag: String,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

impl Axis {
    /// How far a slider goes with each step
    pub fn step(&self) -> f64 {
        match self.max - self.min {
            range if range <= 2.0 => 0.01,
            range if range <= 20.0 => 0.1,
            _ => 1.0,
        }
    }
}

/// All about one family, or a file
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub family: String,
    pub category: String,
    pub scripts: Vec<String>,
    pub file: String,
    pub glyphs: usize,
    pub is_mine: bool,
    pub is_installed: bool,
    pub is_disabled: bool,
    pub sample: String,
    /// What it says about itself: what that is, and the text
    pub texts: Vec<(&'static str, String)>,
    pub axes: Vec<Axis>,
    pub styles: Vec<Style>,
}

impl Details {
    pub fn read(props: &[Prop], table: &str) -> Self {
        const TEXTS: [(&str, &str); 9] = [
            ("version", "Version"),
            ("designer", "Designer"),
            ("designer-url", "Website of the designer"),
            ("maker", "Made by"),
            ("maker-url", "Website"),
            ("description", "Description"),
            ("copyright", "Copyright"),
            ("license", "License"),
            ("license-url", "More about the license"),
        ];
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let axes = Table::read(get(props, "axes").unwrap_or_default());
        let axes = axes.map(|cell| {
            let number = |name| cell(name).parse().unwrap_or(0.0);
            let axis = Axis {
                tag: cell("tag").to_owned(),
                name: cell("name").to_owned(),
                min: number("min"),
                max: number("max"),
                default: number("default"),
            };
            (cell("flags") != "hidden" && axis.min < axis.max).then_some(axis)
        });
        Self {
            family: text("family"),
            category: text("category"),
            scripts: owned(&text("scripts")),
            file: text("file"),
            glyphs: number(props, "glyphs").unwrap_or(0.0) as usize,
            is_mine: get(props, "from") == Some("user"),
            is_installed: has(props, "installed"),
            is_disabled: has(props, "disabled"),
            sample: text("sample"),
            texts: TEXTS
                .iter()
                .filter_map(|(name, label)| Some((*label, get(props, name)?.to_owned())))
                .collect(),
            axes: axes.into_iter().flatten().collect(),
            styles: Table::read(table).map(|cell| Style {
                family: cell("family").to_owned(),
                name: cell("name").to_owned(),
                weight: cell("weight").to_owned(),
                variations: cell("variations").to_owned(),
                path: cell("path").to_owned(),
                index: cell("index").to_owned(),
            }),
        }
    }
}

/// A character, and what it is called
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub text: char,
    pub name: String,
}

impl Glyph {
    pub fn read_all(table: &str) -> Vec<Self> {
        let all = Table::read(table).map(|cell| {
            let code = u32::from_str_radix(cell("code"), 16).ok()?;
            Some(Self {
                text: char::from_u32(code)?,
                name: cell("name").to_owned(),
            })
        });
        all.into_iter().flatten().collect()
    }

    pub fn code(&self) -> String {
        format!("U+{:04X}", u32::from(self.text))
    }

    /// Whether someone may mean it: by itself, its number or its name.
    pub fn is_like(&self, query: &str) -> bool {
        let mut chars = query.chars();
        if (chars.next(), chars.next()) == (Some(self.text), None) {
            return true;
        }
        let query = query.to_uppercase();
        let number = query.strip_prefix("U+").unwrap_or(&query);
        let code = self.code();
        code[2..].trim_start_matches('0') == number.trim_start_matches('0')
            || query.split_whitespace().all(|word| {
                // Arabic has many characters with "a" somewhere.
                match word.len() {
                    1 => self.name.split(' ').any(|n| n == word),
                    _ => self.name.to_uppercase().contains(word),
                }
            })
    }
}

/// What the codes of scripts mean, and a text with most of their letters
const SCRIPTS: [(&str, &str, &str); 32] = [
    (
        "Latn",
        "Latin",
        "The quick brown fox jumps over the lazy dog",
    ),
    ("Grek", "Greek", "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία"),
    (
        "Cyrl",
        "Cyrillic",
        "Съешь ещё этих мягких французских булок",
    ),
    ("Armn", "Armenian", "Բոլոր մարդիկ ծնվում են ազատ"),
    ("Hebr", "Hebrew", "דג סקרן שט בים מאוכזב ולפתע מצא חברה"),
    ("Arab", "Arabic", "نص حكيم له سر قاطع وذو شأن عظيم"),
    ("Syrc", "Syriac", "ܟܠ ܒܪܢܫܐ ܒܪܝܠܗ ܚܐܪܐ"),
    ("Thaa", "Thaana", "ހުރިހާ އިންސާނުން"),
    (
        "Deva",
        "Devanagari",
        "सभी मनुष्यों को गौरव और अधिकारों के मामले में जन्मजात स्वतन्त्रता है",
    ),
    ("Beng", "Bengali", "সমস্ত মানুষ স্বাধীনভাবে জন্মগ্রহণ করে"),
    ("Guru", "Gurmukhi", "ਸਾਰਾ ਮਨੁੱਖੀ ਪਰਿਵਾਰ ਆਜ਼ਾਦ ਹੈ"),
    (
        "Gujr",
        "Gujarati",
        "પ્રતિષ્ઠા અને અધિકારોની દૃષ્ટિએ સર્વ માનવો સમાન છે",
    ),
    ("Orya", "Odia", "ସମସ୍ତ ମଣିଷ ଜନ୍ମରୁ ସ୍ୱାଧୀନ"),
    (
        "Taml",
        "Tamil",
        "மனிதப் பிறவியினர் சகலரும் சுதந்திரமாகவே பிறக்கின்றனர்",
    ),
    ("Telu", "Telugu", "మానవులందరూ స్వతంత్రులుగా జన్మించారు"),
    ("Knda", "Kannada", "ಎಲ್ಲಾ ಮಾನವರೂ ಸ್ವತಂತ್ರರಾಗಿ ಹುಟ್ಟಿದ್ದಾರೆ"),
    ("Mlym", "Malayalam", "മനുഷ്യരെല്ലാവരും സ്വതന്ത്രരായി ജനിച്ചിട്ടുള്ളവരാണ്"),
    ("Sinh", "Sinhala", "සියලු මනුෂ්‍යයෝ නිදහස්ව උපත ලබා ඇත"),
    ("Thai", "Thai", "เป็นมนุษย์สุดประเสริฐเลิศคุณค่า"),
    ("Laoo", "Lao", "ມະນຸດທຸກຄົນເກີດມາມີກຽດສັກສີ"),
    ("Tibt", "Tibetan", "འགྲོ་བ་མིའི་རིགས་རྒྱུད་ཡོངས་ལ"),
    ("Mymr", "Burmese", "လူတိုင်းသည် တူညီ လွတ်လပ်သော"),
    ("Geor", "Georgian", "ყველა ადამიანი იბადება თავისუფალი"),
    ("Ethi", "Ethiopic", "የሰው ልጅ ሁሉ ሲወለድ ነጻ"),
    ("Cher", "Cherokee", "ᏂᎦᏓ ᎠᏂᏴᏫ ᏂᎨᎫᏓᎸᎾ"),
    ("Khmr", "Khmer", "មនុស្សទាំងអស់កើតមកមានសេរីភាព"),
    ("Mong", "Mongolian", "ᠬᠦᠮᠦᠨ ᠪᠦᠷ ᠲᠥᠷᠥᠵᠦ"),
    ("Jpan", "Japanese", "いろはにほへと ちりぬるを 永遠の東京"),
    ("Kore", "Korean", "모든 인간은 태어날 때부터 자유로우며"),
    (
        "Hans",
        "Chinese, simplified",
        "人人生而自由，在尊严和权利上一律平等",
    ),
    (
        "Hant",
        "Chinese, traditional",
        "人人生而自由，在尊嚴和權利上一律平等",
    ),
    ("Yiii", "Yi", "ꋍꏂꊿꃅꄿꐨꐥ"),
];

pub fn script_name(code: &str) -> &str {
    let known = SCRIPTS.iter().find(|s| s.0 == code);
    known.map_or(code, |s| s.1)
}

/// The scripts of these families, with how many there are for each
pub fn scripts_of(families: &[Family]) -> Vec<(&'static str, usize)> {
    let count = |code: &str| families.iter().filter(|f| f.is_in(code, 0)).count();
    let all = SCRIPTS.iter().map(|s| (s.0, count(&format!("in {}", s.0))));
    all.filter(|(_, count)| *count > 0).collect()
}

/// A text for a font that has nothing to say itself
pub fn sample(details: &Details) -> &str {
    if !details.sample.is_empty() {
        return &details.sample;
    }
    // Most have Latin letters as well, but those for one other script are made for that.
    let codes = details.scripts.iter().map(String::as_str);
    let own: Vec<_> = codes
        .filter(|c| !["Latn", "Grek", "Cyrl"].contains(c))
        .collect();
    let is_eastern = |c: &&&str| ["Jpan", "Kore", "Hans", "Hant"].contains(*c);
    let code = match (own.iter().find(is_eastern), own.as_slice()) {
        (Some(code), _) | (None, [code]) => *code,
        _ => "Latn",
    };
    match details.category.as_str() {
        "emoji" => "😀 🐈 🌻 🍎 🚲 ⚽ 💡 ❤️",
        "symbols" => "← ↑ → ↓ ★ ☀ ☂ ✓ ✗ ♥",
        _ => SCRIPTS.iter().find(|s| s.0 == code).map_or("", |s| s.2),
    }
}
