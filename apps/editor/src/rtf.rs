//! Reads and writes RTF, as far as a rich `text-field` has the same. Files can come from anywhere, so
//! nothing in them is trusted: groups that are too deep are skipped, and each byte is only looked at once.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crate::pages::Page;
use crate::styles::{BOLD, Block, CODE, ITALIC, Look, Paragraph, STRIKE, UNDERLINE, clean_link};
use byo_kit::mirror::Writing;
use byo_kit::tr_later;

/// Groups in groups. No program needs that many.
const DEPTH: usize = 500;

/// How long names, addresses and so on can be
const NAME: usize = 200;
const ADDRESS: usize = 8192;

/// What programs assume for the size of text, in half points
const SIZE: i32 = 24;

/// More than this can't be edited anyway, so the rest isn't read.
const LETTERS: usize = 2_000_000;
const PARAGRAPHS: usize = 100_000;

const WESTERN: u32 = 1252;
/// Those of `Symbol` and `Wingdings`, which aren't letters
const SYMBOLS: u32 = 2;

/// How the text of a document looks that has no style. The field doesn't show it, but it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    pub font: String,
    /// In half points
    pub size: i32,
}

impl Default for Base {
    fn default() -> Self {
        Self {
            font: "Helvetica".into(),
            size: SIZE,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub paragraphs: Vec<Paragraph>,
    pub base: Base,
    /// Where its lines go, if it says so
    pub writing: Option<Writing>,
    /// What the file has that isn't here
    pub loses: Vec<String>,
}

pub fn is_rtf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"{\\rtf")
}

/// What becomes of the text in a group
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Place {
    #[default]
    Body,
    Skip,
    /// The first one of two versions, of which we want the second
    Versions,
    OldVersion,
    Fonts,
    Colors,
    Styles,
    Lists,
    ListUses,
    /// What a field does, such as `HYPERLINK "https://…"`
    Instruction,
    /// What is before an item of a list
    Marker,
    Generator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Format {
    styles: u8,
    font: i32,
    size: i32,
    /// Which of the links, from 1
    link: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct Layout {
    style: i32,
    /// From 1, or 0 if it is none
    heading: i32,
    list: i32,
    level: i32,
    is_aligned: bool,
    is_indented: bool,
}

/// What a group has of its own
#[derive(Debug, Clone, Copy, Default)]
struct State {
    place: Place,
    format: Format,
    layout: Layout,
    color: i32,
    back: i32,
    is_raised: bool,
    is_hidden: bool,
    /// How many characters after a `\u` are for programs that don't know it
    fallback: usize,
    /// Which of the fields, from 1
    field: usize,
}

#[derive(Debug, Clone, Default)]
struct Font {
    name: String,
    page: Option<u32>,
    is_mono: bool,
}

/// A paragraph, before it is known what its fonts and sizes mean
#[derive(Debug, Default)]
struct Raw {
    layout: Layout,
    runs: Vec<(String, Format)>,
    marker: String,
    /// It comes after a line break in the same paragraph.
    goes_on: bool,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    state: State,
    groups: Vec<State>,
    /// Groups that aren't in `groups` any more
    too_deep: usize,
    /// The next word is only for those who know it.
    is_optional: bool,
    /// Characters that are still to be skipped after a `\u`
    skipping: usize,
    /// The first half of a character
    half: Option<u16>,
    page: u32,
    pages: HashMap<u32, Option<Page>>,
    default_font: i32,
    fonts: HashMap<i32, Font>,
    /// The font or style that is being described
    number: i32,
    name: String,
    colors: Vec<[i32; 3]>,
    rgb: [Option<i32>; 3],
    styles: HashMap<i32, String>,
    /// What lists have before their items
    lists: HashMap<i32, i32>,
    kind: Option<i32>,
    uses: HashMap<i32, i32>,
    list: i32,
    fields: Vec<String>,
    links: Vec<Arc<str>>,
    runs: Vec<(String, Format)>,
    /// Where the last text was
    layout: Layout,
    marker: String,
    goes_on: bool,
    /// TextEdit puts a character after each picture.
    after_picture: bool,
    raw: Vec<Raw>,
    letters: usize,
    /// The last paragraph is there even if it is empty. Others end each with `\par`.
    is_exact: bool,
    /// We wrote it, with this size.
    own: Option<i32>,
    writing: Option<Writing>,
    /// In English, as they are kept in drafts. See [`Document::loses`](crate::doc::Document::loses).
    loses: BTreeSet<&'static str>,
}

/// `None` if it isn't RTF at all.
pub fn read(data: &[u8]) -> Option<Document> {
    is_rtf(data).then(|| {
        let mut reader = Reader::new(data);
        reader.run();
        reader.finish()
    })
}

/// Words that stand for a character
fn symbol(word: &str) -> Option<char> {
    Some(match word {
        "tab" => '\t',
        "emdash" => '—',
        "endash" => '–',
        "lquote" => '‘',
        "rquote" => '’',
        "ldblquote" => '“',
        "rdblquote" => '”',
        "bullet" => '•',
        "emspace" => '\u{2003}',
        "enspace" => '\u{2002}',
        "qmspace" => '\u{2005}',
        "zwj" => '\u{200d}',
        "zwnj" => '\u{200c}',
        "ltrmark" => '\u{200e}',
        "rtlmark" => '\u{200f}',
        _ => return None,
    })
}

/// The code page of a `\fcharset`. `None` is that of the document.
fn page_of(charset: i32) -> Option<u32> {
    Some(match charset {
        0 => WESTERN,
        2 => SYMBOLS,
        77 => 10000,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        254 => 437,
        255 => 850,
        _ => return None,
    })
}

/// Without `-Bold` and so on: on a Mac, these are fonts of their own.
fn usual_name(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((family, style))
            if ["Bold", "Italic", "Oblique"]
                .iter()
                .any(|s| style.contains(s)) =>
        {
            family
        }
        _ => name,
    }
}

fn is_blank(runs: &[(String, Format)]) -> bool {
    runs.iter().all(|(text, _)| text.trim().is_empty())
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            state: State {
                format: Format {
                    size: SIZE,
                    ..Format::default()
                },
                fallback: 1,
                ..State::default()
            },
            groups: Vec::new(),
            too_deep: 0,
            is_optional: false,
            skipping: 0,
            half: None,
            page: WESTERN,
            pages: HashMap::new(),
            default_font: 0,
            fonts: HashMap::new(),
            number: 0,
            name: String::new(),
            colors: Vec::new(),
            rgb: [None; 3],
            styles: HashMap::new(),
            lists: HashMap::new(),
            kind: None,
            uses: HashMap::new(),
            list: 0,
            fields: Vec::new(),
            links: Vec::new(),
            runs: Vec::new(),
            layout: Layout::default(),
            marker: String::new(),
            goes_on: false,
            after_picture: false,
            raw: Vec::new(),
            letters: 0,
            is_exact: false,
            own: None,
            writing: None,
            loses: BTreeSet::new(),
        }
    }

    fn run(&mut self) {
        while let Some(&byte) = self.data.get(self.at) {
            self.at += 1;
            if self.too_deep > 0 {
                match byte {
                    b'{' => self.too_deep += 1,
                    b'}' => self.too_deep -= 1,
                    b'\\' => self.at += 1,
                    _ => {}
                }
                continue;
            }
            match byte {
                b'{' => self.begin(),
                b'}' => self.end(),
                b'\\' => self.control(),
                b'\r' | b'\n' => {}
                byte => self.byte(byte),
            }
        }
    }

    fn begin(&mut self) {
        self.skipping = 0;
        self.is_optional = false;
        if self.groups.len() >= DEPTH {
            self.too_deep = 1;
            self.loses.insert(tr_later!("deeply nested groups"));
            return;
        }
        self.groups.push(self.state);
        if self.state.place == Place::Versions {
            self.state.place = Place::OldVersion;
        }
    }

    fn end(&mut self) {
        self.skipping = 0;
        self.is_optional = false;
        match self.state.place {
            Place::Fonts => self.end_font(),
            Place::Styles => self.end_style(),
            Place::Generator => {
                let mut words = self.name.trim_end_matches(';').split(' ');
                if words.next() == Some("byo-editor") {
                    self.is_exact = true;
                    self.own = words.next().and_then(|w| w.parse().ok());
                    self.writing = words.next().map(Writing::named).or(self.writing);
                }
                self.name.clear();
            }
            _ => {}
        }
        match self.groups.pop() {
            Some(state) if !self.groups.is_empty() => self.state = state,
            // What comes after the document isn't a part of it.
            _ => self.at = self.data.len(),
        }
    }

    fn control(&mut self) {
        let Some(&byte) = self.data.get(self.at) else {
            return;
        };
        if !byte.is_ascii_alphabetic() {
            self.at += 1;
            match byte {
                b'\'' => {
                    let digit = |at: usize| char::from(*self.data.get(at)?).to_digit(16);
                    if let (Some(high), Some(low)) = (digit(self.at), digit(self.at + 1)) {
                        self.at += 2;
                        self.byte((high * 16 + low) as u8);
                    }
                }
                b'*' => self.is_optional = true,
                b'\r' | b'\n' => {
                    // Not twice for both
                    if byte == b'\r' && self.data.get(self.at) == Some(&b'\n') {
                        self.at += 1;
                    }
                    self.end_paragraph(false);
                }
                b'~' => self.letter('\u{a0}'),
                b'_' => self.letter('\u{2011}'),
                b'\\' | b'{' | b'}' | b'\t' => self.byte(byte),
                _ => {}
            }
            return;
        }
        let data = self.data;
        let rest = &data[self.at..];
        let is_letter = |b: &&u8| b.is_ascii_alphabetic();
        let len = rest.iter().take_while(is_letter).count();
        let (word, rest) = rest.split_at(len);
        self.at += len;
        let is_negative =
            rest.first() == Some(&b'-') && rest.get(1).is_some_and(u8::is_ascii_digit);
        let digits = &rest[usize::from(is_negative)..];
        let count = digits.iter().take_while(|b| b.is_ascii_digit()).count();
        let value = (count > 0).then(|| {
            let add = |sum: i32, b: &u8| sum.saturating_mul(10).saturating_add(i32::from(b - b'0'));
            let value = digits[..count].iter().fold(0, add);
            if is_negative { -value } else { value }
        });
        self.at += usize::from(is_negative) + count;
        // A space only ends the word.
        self.at += usize::from(self.data.get(self.at) == Some(&b' '));
        // The longest one that there is has far less than this.
        let word = std::str::from_utf8(word).unwrap_or_default();
        self.word(word, value);
    }

    /// A character that was written as itself or by its number
    fn byte(&mut self, byte: u8) {
        if self.skipping > 0 {
            self.skipping -= 1;
            return;
        }
        let is_body = self.state.place == Place::Body;
        if is_body && std::mem::take(&mut self.after_picture) && byte == 0xac {
            return;
        }
        if byte.is_ascii() {
            return self.put(char::from(byte));
        }
        let page = match self.state.place {
            Place::Body | Place::Marker => {
                let font = self.fonts.get(&self.state.format.font);
                font.and_then(|f| f.page)
            }
            Place::Fonts => self.fonts.get(&self.number).and_then(|f| f.page),
            _ => None,
        };
        let page = page.unwrap_or(self.page);
        if page == SYMBOLS {
            if self.state.place == Place::Body && byte != 0xb7 {
                self.loses.insert(tr_later!("symbols"));
            }
            return self.put('•');
        }
        let table = self.pages.entry(page).or_insert_with(|| Page::new(page));
        let c = table.as_ref().map_or('\u{fffd}', |t| t.decode(byte));
        if c == '\u{fffd}' && self.state.place == Place::Body {
            self.loses
                .insert(tr_later!("characters in an old encoding"));
        }
        self.put(c);
    }

    fn letter(&mut self, c: char) {
        match self.skipping {
            0 => self.put(c),
            _ => self.skipping -= 1,
        }
    }

    fn unicode(&mut self, value: i32) {
        // Numbers above 32767 are often negative, as they had 16 bits.
        let unit = match value {
            -0x8000..=0xffff => (value & 0xffff) as u16,
            _ => {
                let c = u32::try_from(value).ok().and_then(char::from_u32);
                self.half = None;
                self.put(c.unwrap_or('\u{fffd}'));
                self.skipping = self.state.fallback;
                return;
            }
        };
        let first = self.half.take();
        match unit {
            0xd800..=0xdbff => self.half = Some(unit),
            0xdc00..=0xdfff => {
                let both = [first.unwrap_or(unit), unit];
                let c = char::decode_utf16(both).next().and_then(Result::ok);
                self.put(c.unwrap_or('\u{fffd}'));
            }
            _ => self.put(char::from_u32(u32::from(unit)).unwrap_or('\u{fffd}')),
        }
        self.skipping = self.state.fallback;
    }

    /// Something that is written, in the place where we are
    fn put(&mut self, c: char) {
        match self.state.place {
            Place::Body => {}
            Place::Fonts if c == ';' => return self.end_font(),
            Place::Styles if c == ';' => return self.end_style(),
            Place::Fonts | Place::Styles | Place::Generator => {
                if self.name.len() < NAME {
                    self.name.push(c);
                }
                return;
            }
            Place::Colors if c == ';' => {
                self.colors.push(self.rgb.map(|part| part.unwrap_or(0)));
                self.rgb = [None; 3];
                return;
            }
            Place::Instruction => {
                let field = self.state.field.checked_sub(1);
                if let Some(field) = field.and_then(|f| self.fields.get_mut(f))
                    && field.len() < ADDRESS
                {
                    field.push(c);
                }
                return;
            }
            Place::Marker => {
                if self.marker.len() < NAME {
                    self.marker.push(c);
                }
                return;
            }
            _ => return,
        }
        if self.state.is_hidden || (c.is_control() && c != '\t') {
            return;
        }
        self.after_picture = false;
        self.letters += 1;
        if self.letters > LETTERS {
            return self.stop();
        }
        if !c.is_whitespace() {
            self.check_look();
        }
        self.layout = self.state.layout;
        let format = self.state.format;
        match self.runs.last_mut() {
            Some((text, last)) if *last == format => text.push(c),
            _ => self.runs.push((c.into(), format)),
        }
    }

    /// Note what the field can't show about a letter.
    fn check_look(&mut self) {
        // The first color is the usual one, and nobody sees a difference to nearly black on white.
        let of = |number: i32| {
            let number = usize::try_from(number).ok().filter(|n| *n > 0);
            number.and_then(|n| self.colors.get(n))
        };
        let has_color = of(self.state.color).is_some_and(|c| c.iter().any(|part| *part > 48));
        let has_back = of(self.state.back).is_some_and(|c| c.iter().any(|part| *part < 230));
        // Links have their own color.
        if has_back || (has_color && self.state.format.link == 0) {
            // Translators: Colors of text, in a list of what is lost when saving
            self.loses.insert(tr_later!("colors"));
        }
        if self.state.is_raised {
            self.loses.insert(tr_later!("superscript and subscript"));
        }
    }

    fn end_font(&mut self) {
        let name = std::mem::take(&mut self.name).trim().to_owned();
        if name.is_empty() {
            return;
        }
        let small = name.to_lowercase();
        let names = ["courier", "mono", "menlo", "consolas", "monaco"];
        let font = self.fonts.entry(self.number).or_default();
        font.is_mono |= names.iter().any(|n| small.contains(n));
        font.name = name;
    }

    fn end_style(&mut self) {
        let name = std::mem::take(&mut self.name).trim().to_lowercase();
        if !name.is_empty() {
            self.styles.insert(self.number, name);
        }
        // The one without a number is the usual one.
        self.number = 0;
    }

    fn skip(&mut self) {
        self.state.place = Place::Skip;
    }

    fn skip_as(&mut self, lost: &'static str) {
        self.loses.insert(lost);
        self.skip();
    }

    fn word(&mut self, word: &str, value: Option<i32>) {
        let is_optional = std::mem::take(&mut self.is_optional);
        let number = value.unwrap_or(0);
        if word == "bin" {
            let left = self.data.len() - self.at.min(self.data.len());
            self.at += usize::try_from(number).unwrap_or(0).min(left);
            return;
        }
        if let Some(c) = symbol(word) {
            return self.letter(c);
        }
        self.skipping = 0;
        match (self.state.place, word) {
            (Place::OldVersion, "ud") => self.state.place = Place::Body,
            (Place::Skip | Place::OldVersion, _) => {}
            (_, "u") => self.unicode(number),
            (_, "uc") => self.state.fallback = usize::try_from(number).unwrap_or(1),
            (Place::Body, _) => self.body(word, value, is_optional),
            (Place::Fonts, "f") => {
                self.name.clear();
                self.number = number;
            }
            (Place::Fonts, "fcharset") => {
                self.fonts.entry(self.number).or_default().page = page_of(number);
            }
            (Place::Fonts, "fmodern") => {
                self.fonts.entry(self.number).or_default().is_mono = true;
            }
            (Place::Fonts, "fprq") if number == 1 => {
                self.fonts.entry(self.number).or_default().is_mono = true;
            }
            (Place::Colors, "red") => self.rgb[0] = value,
            (Place::Colors, "green") => self.rgb[1] = value,
            (Place::Colors, "blue") => self.rgb[2] = value,
            // Styles of letters and tables have numbers of their own, which are after a star.
            (Place::Styles, "s") if !is_optional => self.number = number,
            (Place::Lists, "list") => self.kind = None,
            (Place::Lists, "levelnfc" | "levelnfcn") => {
                self.kind.get_or_insert(number);
            }
            (Place::Lists, "listid") => {
                self.lists.insert(number, self.kind.unwrap_or(0));
            }
            (Place::ListUses, "listid") => self.list = number,
            (Place::ListUses, "ls") => {
                self.uses.insert(number, self.list);
            }
            _ if is_optional => self.skip(),
            _ => {}
        }
    }

    fn body(&mut self, word: &str, value: Option<i32>, is_optional: bool) {
        let number = value.unwrap_or(0);
        let is_on = value != Some(0);
        match word {
            // Other places
            "fonttbl" => self.state.place = Place::Fonts,
            "colortbl" => self.state.place = Place::Colors,
            "stylesheet" => {
                self.number = 0;
                self.state.place = Place::Styles;
            }
            "listtable" => self.state.place = Place::Lists,
            "listoverridetable" => self.state.place = Place::ListUses,
            "listtext" | "pntext" => {
                self.marker.clear();
                self.state.place = Place::Marker;
            }
            "generator" => {
                self.name.clear();
                self.state.place = Place::Generator;
            }
            "upr" => self.state.place = Place::Versions,
            "field" => {
                self.fields.push(String::new());
                self.state.field = self.fields.len();
            }
            "fldinst" => self.state.place = Place::Instruction,
            "fldrslt" => {
                let field = self.state.field.checked_sub(1);
                let field = field.and_then(|f| self.fields.get(f));
                if let Some(link) = field.and_then(|f| address(f)) {
                    self.links.push(link);
                    self.state.format.link = self.links.len();
                }
            }
            // What we have nothing for
            "pict" | "shppict" | "object" | "shp" | "shpgrp" | "do" => {
                // Translators: In a list of what this file has that the app can’t keep
                self.skip_as(tr_later!("pictures"))
            }
            "NeXTGraphic" => {
                // Translators: In a list of what this file has that the app can’t keep
                self.skip_as(tr_later!("pictures"));
                self.after_picture = true;
            }
            "nonshppict" | "info" | "filetbl" | "tc" | "tcn" | "xe" | "template" => self.skip(),
            "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr"
            | "footerf" => self.skip_as(tr_later!("headers and footers")),
            "footnote" => self.skip_as(tr_later!("footnotes")),
            // Translators: Comments in a document, in a list of what is lost when saving
            "annotation" | "atnauthor" | "atnid" => self.skip_as(tr_later!("comments")),
            _ if is_optional => self.skip(),

            // The document
            "ansicpg" => self.page = u32::try_from(number).unwrap_or(WESTERN),
            "mac" => self.page = 10000,
            "pc" => self.page = 437,
            "pca" => self.page = 850,
            "deff" => {
                self.default_font = number;
                self.state.format.font = number;
            }
            "cocoartf" => self.is_exact = true,
            // Other programs only have a number for the one of Japanese.
            "stextflow" if number == 1 => self.writing = self.writing.or(Some(Writing::VerticalRl)),

            // Letters
            "plain" => {
                self.state.format = Format {
                    font: self.default_font,
                    size: SIZE,
                    styles: 0,
                    link: self.state.format.link,
                };
                self.state.color = 0;
                self.state.back = 0;
                self.state.is_raised = false;
                self.state.is_hidden = false;
            }
            "b" => self.set(BOLD, is_on),
            "i" => self.set(ITALIC, is_on),
            "strike" | "striked" => self.set(STRIKE, is_on),
            "ulnone" => self.set(UNDERLINE, false),
            "ulc" => {}
            _ if word.starts_with("ul") => self.set(UNDERLINE, is_on),
            "f" => self.state.format.font = number,
            "fs" if number > 0 => self.state.format.size = number,
            "cf" => self.state.color = number,
            "highlight" | "cb" | "chcbpat" => self.state.back = number,
            "super" | "sub" => self.state.is_raised = is_on,
            "up" | "dn" => self.state.is_raised = number > 0,
            "nosupersub" => self.state.is_raised = false,
            "v" => self.state.is_hidden = is_on,
            "deleted" => {
                self.state.is_hidden = is_on;
                self.loses.insert(tr_later!("deleted text"));
            }

            // Paragraphs
            "pard" => self.state.layout = Layout::default(),
            "s" => self.state.layout.style = number,
            // 9 is for what isn't a heading.
            "outlinelevel" if (0..9).contains(&number) => self.state.layout.heading = number + 1,
            "ls" => self.state.layout.list = number,
            "ilvl" => self.state.layout.level = number,
            "ql" => self.state.layout.is_aligned = false,
            "qc" | "qr" | "qj" | "qd" => self.state.layout.is_aligned = true,
            "li" | "lin" => self.state.layout.is_indented = number > 0,
            "par" | "sect" => self.end_paragraph(false),
            "line" => self.end_paragraph(true),
            "page" | "column" => {
                self.loses.insert(tr_later!("page breaks"));
                if !self.runs.is_empty() {
                    self.end_paragraph(false);
                }
            }
            "trowd" | "intbl" => {
                self.loses.insert(tr_later!("tables"));
            }
            "cell" | "nestcell" => self.put('\t'),
            "row" | "nestrow" => self.end_paragraph(false),
            _ => {}
        }
    }

    fn set(&mut self, style: u8, is_on: bool) {
        match is_on {
            true => self.state.format.styles |= style,
            false => self.state.format.styles &= !style,
        }
    }

    fn end_paragraph(&mut self, is_line: bool) {
        if self.state.place != Place::Body {
            return;
        }
        self.raw.push(Raw {
            layout: self.state.layout,
            runs: std::mem::take(&mut self.runs),
            marker: std::mem::take(&mut self.marker),
            goes_on: self.goes_on,
        });
        self.goes_on = is_line;
        if self.raw.len() >= PARAGRAPHS {
            self.stop();
        }
    }

    fn stop(&mut self) {
        self.at = self.data.len();
        self.loses
            .insert(tr_later!("everything after the size limit"));
    }

    fn finish(mut self) -> Document {
        let has_rest = !self.runs.is_empty() || !self.marker.is_empty();
        if has_rest || self.is_exact || self.raw.is_empty() {
            // Whatever was around the last text has ended by now.
            let layout = match self.runs.is_empty() {
                true => self.state.layout,
                false => self.layout,
            };
            self.raw.push(Raw {
                layout,
                runs: std::mem::take(&mut self.runs),
                marker: std::mem::take(&mut self.marker),
                goes_on: self.goes_on,
            });
        }
        let (font, size) = self.base();
        let raw = std::mem::take(&mut self.raw).into_iter();
        let paragraphs = raw.map(|raw| self.paragraph(raw, font, size)).collect();
        let name = self
            .fonts
            .get(&font)
            .map(|f| usual_name(&f.name).to_owned());
        let usual = Base::default();
        Document {
            paragraphs,
            base: Base {
                font: name.filter(|n| !n.is_empty()).unwrap_or(usual.font),
                size,
            },
            writing: self.writing,
            loses: self.loses.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    fn is_mono(&self, font: i32) -> bool {
        self.fonts.get(&font).is_some_and(|f| f.is_mono)
    }

    /// Whether they only differ in what is bold and italic
    fn is_same_font(&self, a: i32, b: i32) -> bool {
        let family = |font: i32| {
            let name = self.fonts.get(&font).map_or("", |f| usual_name(&f.name));
            name.trim_end_matches("MT").trim_end_matches("PS")
        };
        a == b || family(a) == family(b)
    }

    /// The font and size that most of the text has. Fonts for code only count if there are no others.
    fn base(&self) -> (i32, i32) {
        if let Some(size) = self.own {
            return (self.default_font, size.clamp(2, 400));
        }
        let mut fonts: HashMap<i32, usize> = HashMap::new();
        let mut sizes: HashMap<(bool, i32), usize> = HashMap::new();
        for (text, format) in self.raw.iter().flat_map(|raw| &raw.runs) {
            let is_mono = self.is_mono(format.font);
            *fonts.entry(format.font).or_default() += text.len();
            *sizes.entry((is_mono, format.size)).or_default() += text.len();
        }
        let font = fonts
            .into_iter()
            .max_by_key(|(font, count)| (!self.is_mono(*font), *count, -i64::from(*font)));
        let size = sizes
            .into_iter()
            .max_by_key(|((is_mono, size), count)| (!is_mono, *count, -i64::from(*size)));
        (
            font.map_or(self.default_font, |(font, _)| font),
            size.map_or(SIZE, |((_, size), _)| size).clamp(2, 400),
        )
    }

    /// What someone meant by how it looks, if there is no style with a name
    fn block(&self, raw: &Raw, size: i32) -> Block {
        let layout = &raw.layout;
        let style = self.styles.get(&layout.style).map_or("", String::as_str);
        let heading = style.strip_prefix("heading ").map(|level| {
            let level = level.split(|c: char| !c.is_ascii_digit()).next();
            level.and_then(|l| l.parse().ok()).unwrap_or(1)
        });
        let heading = heading.or((layout.heading > 0).then_some(layout.heading));
        if let Some(level) = heading {
            return Block::Heading(level.clamp(1, 3) as u8);
        }
        if layout.list > 0 || !raw.marker.trim().is_empty() {
            if raw.goes_on {
                return Block::Plain;
            }
            let list = self.uses.get(&layout.list);
            let kind = list.and_then(|l| self.lists.get(l)).copied();
            let is_number = match kind {
                Some(23) => false,
                Some(0..=22) => true,
                _ => raw.marker.contains(char::is_alphanumeric),
            };
            return if is_number {
                Block::Number
            } else {
                Block::Bullet
            };
        }
        match style {
            "title" => return Block::Heading(1),
            "subtitle" => return Block::Heading(2),
            "list bullet" => return Block::Bullet,
            "list number" => return Block::Number,
            "quote" | "intense quote" | "quotations" | "block text" => return Block::Quote,
            "code" | "html preformatted" | "preformatted text" => return Block::Code,
            _ => {}
        }
        let shown = || raw.runs.iter().filter(|(t, _)| !t.trim().is_empty());
        let least = shown().map(|(_, f)| f.size).min().unwrap_or(size);
        let is_bold = shown().all(|(_, f)| f.styles & BOLD != 0);
        let count: usize = raw.runs.iter().map(|(t, _)| t.len()).sum();
        if count > 300 {
            return Block::Plain;
        }
        match i64::from(least) * 100 / i64::from(size) {
            170.. => Block::Heading(1),
            130.. => Block::Heading(2),
            115.. if is_bold => Block::Heading(3),
            _ => Block::Plain,
        }
    }

    fn paragraph(&mut self, raw: Raw, font: i32, size: i32) -> Paragraph {
        let block = self.block(&raw, size);
        let is_list = matches!(block, Block::Bullet | Block::Number);
        let is_heading = matches!(block, Block::Heading(_));
        if is_list && raw.layout.level > 0 {
            self.loses.insert(tr_later!("list levels"));
        }
        if !is_blank(&raw.runs) {
            if raw.layout.is_aligned {
                // Translators: Alignment of text, in a list of what is lost when saving
                self.loses.insert(tr_later!("alignment"));
            }
            if raw.layout.is_indented && matches!(block, Block::Plain | Block::Heading(_)) {
                // Translators: In a list of what this file has that the app can’t keep. Space before lines
                self.loses.insert(tr_later!("indents"));
            }
        }
        // Headings are bold anyway.
        let is_shown = |text: &str| !text.trim().is_empty();
        let mut shown = raw.runs.iter().filter(|(t, _)| is_shown(t));
        let is_bold = is_heading && shown.all(|(_, f)| f.styles & BOLD != 0);
        let mut runs = Vec::new();
        for (text, format) in raw.runs {
            let is_code = self.is_mono(format.font) && format.font != font;
            let mut styles = format.styles;
            if is_code && block != Block::Code {
                styles |= CODE;
            }
            if is_bold {
                styles &= !BOLD;
            }
            if format.link > 0 {
                styles &= !UNDERLINE;
            }
            let has_other =
                !self.is_same_font(format.font, font) || (format.size != size && !is_heading);
            if has_other && !is_code && is_shown(&text) {
                self.loses.insert(tr_later!("fonts and sizes"));
            }
            let link = format.link.checked_sub(1);
            let link = link.and_then(|l| self.links.get(l).cloned());
            runs.push((text, Look { styles, link }));
        }
        Paragraph { block, runs }
    }
}

/// Where a field leads to, if it is a link: `HYPERLINK "https://…"`
fn address(instruction: &str) -> Option<Arc<str>> {
    let rest = instruction.trim().strip_prefix("HYPERLINK")?.trim_start();
    let link = match rest.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => rest.split_whitespace().next()?,
    };
    // `\l` is a place in the document itself.
    (!link.starts_with('\\')).then(|| clean_link(link))?
}

// -- writing --------------------------------------------------------------------------------------

/// Numbers and names of the styles that we write. Other programs know the first ones.
fn style_of(block: Block) -> (i32, &'static str) {
    match block {
        Block::Heading(1) => (1, "heading 1"),
        Block::Heading(2) => (2, "heading 2"),
        Block::Heading(_) => (3, "heading 3"),
        Block::Quote => (4, "Quote"),
        Block::Code => (5, "Code"),
        _ => (0, "Normal"),
    }
}

pub fn write(paragraphs: &[Paragraph], base: &Base, writing: Option<Writing>) -> Vec<u8> {
    let size = base.size.clamp(2, 400);
    let font: String = base.font.chars().filter(|c| *c != ';').take(60).collect();
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1\n");
    out.push_str("{\\fonttbl{\\f0\\fnil\\fcharset0 ");
    write_text(&font, &mut out);
    out.push_str(";}{\\f1\\fmodern\\fcharset0 Courier New;}}\n{\\stylesheet{\\s0 Normal;}");
    for block in [
        Block::Heading(1),
        Block::Heading(2),
        Block::Heading(3),
        Block::Quote,
        Block::Code,
    ] {
        let (number, name) = style_of(block);
        out.push_str(&format!("{{\\s{number} {name};}}"));
    }
    out.push_str("}\n");
    write_lists(paragraphs, &mut out);
    let named = writing.map_or(String::new(), |w| format!(" {}", w.name()));
    out.push_str(&format!("{{\\*\\generator byo-editor {size}{named};}}\n"));
    if writing == Some(Writing::VerticalRl) {
        out.push_str("\\stextflow1\n");
    }

    // Each list with numbers begins with 1.
    let mut list = 1;
    let mut number = 0;
    for (i, paragraph) in paragraphs.iter().enumerate() {
        if i > 0 {
            out.push_str("\\par\n");
        }
        let block = paragraph.block;
        if block == Block::Number {
            list += i32::from(number == 0);
            number += 1;
        } else {
            number = 0;
        }
        let (style, _) = style_of(block);
        let (font, size) = match block {
            Block::Heading(1) => (0, size * 2),
            Block::Heading(2) => (0, size * 3 / 2),
            Block::Heading(_) => (0, size * 7 / 6),
            Block::Code => (1, size),
            _ => (0, size),
        };
        out.push_str(&format!("\\pard\\plain\\s{style}"));
        match block {
            Block::Heading(level) => {
                out.push_str(&format!("\\outlinelevel{}\\b", level.saturating_sub(1)))
            }
            Block::Quote => out.push_str("\\li720"),
            Block::Bullet => out.push_str("\\ls1\\ilvl0\\fi-360\\li720"),
            Block::Number => out.push_str(&format!("\\ls{list}\\ilvl0\\fi-360\\li720")),
            _ => {}
        }
        out.push_str(&format!("\\f{font}\\fs{size} "));
        match block {
            Block::Bullet => out.push_str("{\\listtext\\u8226 ?\\tab}"),
            Block::Number => out.push_str(&format!("{{\\listtext {number}.\\tab}}")),
            _ => {}
        }
        for (text, look) in &paragraph.runs {
            write_run(text, look, &mut out);
        }
    }
    out.push_str("}\n");
    out.into_bytes()
}

fn write_run(text: &str, look: &Look, out: &mut String) {
    if text.is_empty() {
        return;
    }
    if let Some(link) = &look.link {
        out.push_str("{\\field{\\*\\fldinst{HYPERLINK \"");
        let link = link.replace('"', "%22").replace('\\', "%5C");
        write_text(&link, out);
        out.push_str("\"}}{\\fldrslt");
    }
    let words = [
        (BOLD, "\\b"),
        (ITALIC, "\\i"),
        (UNDERLINE, "\\ul"),
        (STRIKE, "\\strike"),
        (CODE, "\\f1"),
    ];
    let words = words.iter().filter(|(style, _)| look.styles & style != 0);
    let mut words: String = words.map(|(_, word)| *word).collect();
    if look.link.is_some() && look.styles & UNDERLINE == 0 {
        words.push_str("\\ul");
    }
    match words.is_empty() {
        true => write_text(text, out),
        false => {
            out.push('{');
            out.push_str(&words);
            out.push(' ');
            write_text(text, out);
            out.push('}');
        }
    }
    if look.link.is_some() {
        out.push_str("}}");
    }
}

fn write_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => out.extend(['\\', c]),
            '\t' => out.push_str("\\tab "),
            '\u{a0}' => out.push_str("\\~"),
            ' '..='~' => out.push(c),
            c if c.is_control() => {}
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    // They are numbers with a sign.
                    out.push_str(&format!("\\u{}?", *unit as i16));
                }
            }
        }
    }
}

/// The first list has bullets, and there is another one for each that has numbers.
fn write_lists(paragraphs: &[Paragraph], out: &mut String) {
    let is_number = |p: &Paragraph| p.block == Block::Number;
    let starts = paragraphs.iter().enumerate();
    let starts =
        starts.filter(|(i, p)| is_number(p) && (*i == 0 || !is_number(&paragraphs[i - 1])));
    let numbered = starts.count();
    if numbered == 0 && !paragraphs.iter().any(|p| p.block == Block::Bullet) {
        return;
    }
    let level = |kind: i32, text: &str, id: usize| {
        format!(
            "{{\\list\\listtemplateid{id}\\listhybrid{{\\listlevel\\levelnfc{kind}\\levelnfcn{kind}\
             \\leveljc0\\leveljcn0\\levelfollow0\\levelstartat1{text}\\fi-360\\li720}}\
             {{\\listname ;}}\\listid{id}}}"
        )
    };
    out.push_str("{\\*\\listtable");
    let bullet = "{\\leveltext\\'01\\u8226 ?;}{\\levelnumbers;}";
    out.push_str(&level(23, bullet, 1));
    for id in 2..numbered + 2 {
        let number = "{\\leveltext\\'02\\'00.;}{\\levelnumbers\\'01;}";
        out.push_str(&level(0, number, id));
    }
    out.push_str("}\n{\\*\\listoverridetable");
    for id in 1..numbered + 2 {
        out.push_str(&format!(
            "{{\\listoverride\\listid{id}\\listoverridecount0\\ls{id}}}"
        ));
    }
    out.push_str("}\n");
}

#[cfg(test)]
#[path = "rtf_tests.rs"]
mod tests;
