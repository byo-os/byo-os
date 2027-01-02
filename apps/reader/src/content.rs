//! HTML of articles and books as blocks of text with styles, which `paper.rs` shows with our own views.
//!
//! Only what is known here gets through: text, links, pictures, lists, quotes, code and simple tables. So there are no scripts,
//! forms, frames or styles of others, whatever is in a file. Of style sheets, only what matters for the meaning counts, such as
//! `italic` and `center`, see [`Sheet`].

use std::ops::Range;

use byo_feeds::markup::{self, Element, Node};
use byo_kit::mirror::Writing;
use serde::{Deserialize, Serialize};

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const UNDERLINE: u8 = 16;
/// How a word is read, which is next to it in brackets
pub const QUIET: u8 = 32;

/// Longer texts and more blocks are cut into several, or left out.
const LONGEST: usize = 8_000;
const MOST_BLOCKS: usize = 50_000;
const DEEPEST_LIST: u8 = 6;

/// How many characters are laid out at once, at most and at least
const PART: usize = 40_000;
const SMALL_PART: usize = 12_000;
const PART_BLOCKS: usize = 350;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Text,
    Heading(u8),
    Quote,
    Pre,
    /// In a list, with its sign or number, which is empty for what follows in the same item
    Item(String),
    Caption,
    /// The key for `pictures.rs`, and what is said about it
    Picture {
        key: String,
        alt: String,
    },
    Rule,
    /// A row of a table
    Row {
        cells: Vec<Rich>,
        is_head: bool,
    },
}

/// Text, with ranges in characters
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rich {
    pub text: String,
    pub spans: Vec<(Range<usize>, u8)>,
    pub links: Vec<(Range<usize>, String)>,
}

impl Rich {
    pub fn count(&self) -> usize {
        self.text.chars().count()
    }

    fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    fn push(&mut self, text: &str, style: u8, link: Option<&str>) {
        if text.is_empty() {
            return;
        }
        let start = self.count();
        self.text += text;
        let range = start..start + text.chars().count();
        if style != 0 {
            match self.spans.last_mut() {
                Some((last, s)) if last.end == start && *s == style => last.end = range.end,
                _ => self.spans.push((range.clone(), style)),
            }
        }
        if let Some(link) = link {
            match self.links.last_mut() {
                Some((last, l)) if last.end == start && l == link => last.end = range.end,
                _ => self.links.push((range, link.to_owned())),
            }
        }
    }

    /// Without spaces at the end
    fn trim(&mut self) {
        let text = self.text.trim_end_matches([' ', '\n', '\t']);
        self.text.truncate(text.len());
        let count = self.count();
        for (range, _) in &mut self.spans {
            range.end = range.end.min(count);
        }
        for (range, _) in &mut self.links {
            range.end = range.end.min(count);
        }
        self.spans.retain(|(r, _)| r.start < r.end);
        self.links.retain(|(r, _)| r.start < r.end);
    }

    pub fn link_at(&self, at: usize) -> Option<&str> {
        let found = self.links.iter().find(|(r, _)| r.contains(&at));
        found.map(|(_, link)| link.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub rich: Rich,
    /// How far in it is, in lists and quotes
    pub level: u8,
    pub align: Align,
    /// The `id`s of what begins here, for links to it
    pub anchors: Vec<String>,
}

impl Block {
    pub fn new(kind: Kind, rich: Rich) -> Self {
        Self {
            kind,
            rich,
            level: 0,
            align: Align::Start,
            anchors: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn plain(kind: Kind, text: &str) -> Self {
        let mut rich = Rich::default();
        rich.push(text, 0, None);
        Self::new(kind, rich)
    }

    /// What someone copies, reads aloud or looks for
    pub fn text(&self) -> String {
        match &self.kind {
            Kind::Row { cells, .. } => {
                let cells: Vec<_> = cells.iter().map(|c| c.text.as_str()).collect();
                cells.join("\t")
            }
            Kind::Picture { alt, .. } => alt.clone(),
            _ => self.rich.text.clone(),
        }
    }

    pub fn count(&self) -> usize {
        match &self.kind {
            // Something to count with, also for how far someone is
            Kind::Picture { .. } | Kind::Rule => 1,
            Kind::Row { .. } => self.text().chars().count(),
            _ => self.rich.count(),
        }
    }
}

/// What addresses in a file mean. `None` leaves a link or picture out.
pub struct Places<'a> {
    pub link: &'a dyn Fn(&str) -> Option<String>,
    pub picture: &'a dyn Fn(&str) -> Option<String>,
}

// -- Style sheets --------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Look {
    is_bold: Option<bool>,
    is_italic: Option<bool>,
    is_mono: Option<bool>,
    is_struck: Option<bool>,
    is_hidden: bool,
    align: Option<Align>,
    writing: Option<Writing>,
}

impl Look {
    /// From `font-style: italic; text-align: center`
    fn read(text: &str) -> Self {
        let mut look = Self::default();
        for rule in text.split(';') {
            let Some((name, value)) = rule.split_once(':') else {
                continue;
            };
            let value = value.trim().to_ascii_lowercase();
            let value = value.trim_end_matches("!important").trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "font-weight" => {
                    let number = value.parse::<u32>().ok().map(|w| w >= 600);
                    look.is_bold = number.or(match value {
                        "bold" | "bolder" => Some(true),
                        "normal" | "lighter" => Some(false),
                        _ => None,
                    });
                }
                "font-style" => look.is_italic = Some(matches!(value, "italic" | "oblique")),
                "font-family" => {
                    look.is_mono = Some(value.contains("mono") || value.contains("courier"))
                }
                "text-decoration" => look.is_struck = Some(value.contains("line-through")),
                // Books still have the names from before it was a standard.
                "writing-mode" | "-epub-writing-mode" | "-webkit-writing-mode" => {
                    look.writing = match value {
                        "vertical-rl" | "tb-rl" | "tb" => Some(Writing::VerticalRl),
                        "vertical-lr" | "tb-lr" => Some(Writing::VerticalLr),
                        "horizontal-tb" | "lr-tb" | "lr" => Some(Writing::Horizontal),
                        _ => look.writing,
                    }
                }
                "display" => look.is_hidden = value == "none",
                "visibility" => look.is_hidden |= value == "hidden",
                "text-align" => {
                    look.align = match value {
                        "center" => Some(Align::Center),
                        "right" | "end" => Some(Align::End),
                        "left" | "start" | "justify" => Some(Align::Start),
                        _ => None,
                    }
                }
                _ => {}
            }
        }
        look
    }

    /// What `other` says counts more.
    fn add(&mut self, other: Self) {
        self.is_bold = other.is_bold.or(self.is_bold);
        self.is_italic = other.is_italic.or(self.is_italic);
        self.is_mono = other.is_mono.or(self.is_mono);
        self.is_struck = other.is_struck.or(self.is_struck);
        self.is_hidden |= other.is_hidden;
        self.align = other.align.or(self.align);
        self.writing = other.writing.or(self.writing);
    }
}

/// The rules of a book that are about one tag, one class or both, such as `p.note`. All others are left out.
#[derive(Debug, Clone, Default)]
pub struct Sheet(Vec<(String, String, Look)>);

const MOST_RULES: usize = 5_000;

impl Sheet {
    pub fn add(&mut self, css: &str) {
        let mut text = String::with_capacity(css.len());
        let mut rest = css;
        while let Some((before, after)) = rest.split_once("/*") {
            text += before;
            rest = after.split_once("*/").map_or("", |(_, after)| after);
        }
        text += rest;
        let mut rest = text.as_str();
        while let Some((names, after)) = rest.split_once('{') {
            // What is before it can have ended without a block, such as `@import`.
            let names = names.rsplit(';').next().unwrap_or_default().trim();
            if names.starts_with('@') {
                // Of `@media` and so on, neither the rules nor the end are taken for others.
                let mut depth = 1;
                let end = after.find(|c: char| {
                    depth += match c {
                        '{' => 1,
                        '}' => -1,
                        _ => 0,
                    };
                    depth == 0
                });
                rest = end.map_or("", |end| &after[end + 1..]);
                continue;
            }
            let (rules, after) = after.split_once('}').unwrap_or((after, ""));
            rest = after;
            let look = Look::read(rules);
            if look == Look::default() {
                continue;
            }
            for name in names.split(',') {
                let name = name.trim();
                let is_plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
                if name.is_empty() || !name.chars().all(is_plain) || self.0.len() >= MOST_RULES {
                    continue;
                }
                let (tag, class) = name.split_once('.').unwrap_or((name, ""));
                if !class.contains('.') {
                    self.0
                        .push((tag.to_ascii_lowercase(), class.to_owned(), look));
                }
            }
        }
    }

    /// The rules of another one come after these.
    pub fn join(&mut self, other: &Self) {
        self.0.extend_from_slice(&other.0);
    }

    fn look(&self, element: &Element) -> Look {
        let mut look = Look::default();
        if !self.0.is_empty() {
            let classes = element.get("class").unwrap_or_default();
            // Those with a class count more than those without.
            for has_class in [false, true] {
                for (tag, class, rules) in
                    self.0.iter().filter(|(_, c, _)| c.is_empty() != has_class)
                {
                    let is_tag = tag.is_empty() || *tag == element.name;
                    let is_class =
                        class.is_empty() || classes.split_whitespace().any(|c| c == class);
                    if is_tag && is_class {
                        look.add(*rules);
                    }
                }
            }
        }
        if let Some(own) = element.get("style") {
            look.add(Look::read(own));
        }
        look
    }
}

// -- Blocks --------------------------------------------------------------------------

/// What holds for all in an element
#[derive(Clone)]
struct Inside {
    style: u8,
    link: Option<String>,
    kind: Kind,
    level: u8,
    align: Align,
    is_fixed: bool,
}

struct Builder<'a> {
    places: &'a Places<'a>,
    sheet: &'a Sheet,
    blocks: Vec<Block>,
    now: Rich,
    /// What `now` is, once there is something in it
    about: Option<(Kind, u8, Align)>,
    anchors: Vec<String>,
}

/// How a page is written, if it says so: what its first elements have, or the first one in those, as some have a `div` for all of it
pub fn writing(root: &Element, sheet: &Sheet) -> Option<Writing> {
    let mut found = None;
    let mut next = Some(root);
    while let Some(element) = next {
        // What a paragraph says is only about that.
        if !matches!(
            &*element.name,
            "html" | "body" | "div" | "section" | "article" | "main" | ""
        ) {
            break;
        }
        found = sheet.look(element).writing.or(found);
        next = element.children.iter().find_map(|n| match n {
            Node::Element(e) if e.name != "head" => Some(e),
            _ => None,
        });
    }
    found
}

/// All that is in an element, as blocks
pub fn read(element: &Element, places: &Places, sheet: &Sheet) -> Vec<Block> {
    let mut builder = Builder {
        places,
        sheet,
        blocks: Vec::new(),
        now: Rich::default(),
        about: None,
        anchors: Vec::new(),
    };
    let inside = Inside {
        style: 0,
        link: None,
        kind: Kind::Text,
        level: 0,
        align: Align::Start,
        is_fixed: false,
    };
    builder.all(element, &inside);
    builder.end();
    // An `id` after the last text
    if let Some(last) = builder.blocks.last_mut() {
        last.anchors.append(&mut builder.anchors);
    }
    builder.blocks
}

impl Builder<'_> {
    /// The text so far is a block.
    fn end(&mut self) {
        let mut rich = std::mem::take(&mut self.now);
        let about = self.about.take();
        rich.trim();
        let Some((kind, level, align)) = about.filter(|_| !rich.is_empty()) else {
            return;
        };
        self.push(Block {
            kind,
            rich,
            level,
            align,
            anchors: Vec::new(),
        });
    }

    fn push(&mut self, mut block: Block) {
        if self.blocks.len() < MOST_BLOCKS {
            block.anchors = std::mem::take(&mut self.anchors);
            self.blocks.push(block);
        }
    }

    fn text(&mut self, text: &str, inside: &Inside) {
        if self.about.is_none() {
            if text.trim().is_empty() {
                return;
            }
            self.about = Some((inside.kind.clone(), inside.level, inside.align));
        }
        let mut clean = String::with_capacity(text.len());
        for c in text.chars() {
            let last = clean
                .chars()
                .next_back()
                .or(self.now.text.chars().next_back());
            match c {
                '\r' | '\u{ad}' | '\u{feff}' => {}
                '\n' if inside.is_fixed => clean.push('\n'),
                '\t' if inside.is_fixed => clean += "    ",
                ' ' | '\n' | '\t' | '\u{c}' if !inside.is_fixed => {
                    if last.is_some_and(|l| l != ' ' && l != '\n') {
                        clean.push(' ');
                    }
                }
                c if c.is_control() => {}
                c => clean.push(c),
            }
        }
        let style = inside.style;
        self.now.push(&clean, style, inside.link.as_deref());
        // Nobody writes such paragraphs, but there are files without any.
        if self.now.text.len() > LONGEST && (inside.is_fixed || clean.ends_with([' ', '.'])) {
            self.end();
        }
    }

    fn all(&mut self, element: &Element, inside: &Inside) {
        for node in &element.children {
            match node {
                Node::Text(text) => self.text(text, inside),
                Node::Element(e) => self.element(e, inside),
            }
        }
    }

    fn element(&mut self, e: &Element, inside: &Inside) {
        let name = e.name.as_str();
        if let Some(id) = e.value("id").or(e.value("name").filter(|_| name == "a")) {
            // What is there already is before it, unless it is in the same text.
            if markup::is_block(name) {
                self.end();
            }
            self.anchors.push(id.to_owned());
        }
        let is_hidden =
            e.get("hidden").is_some() || e.get("aria-hidden") == Some("true") && name != "img";
        let look = self.sheet.look(e);
        if is_hidden || look.is_hidden {
            return;
        }
        match name {
            "br" => {
                if self.about.is_some() {
                    self.now.text = self.now.text.trim_end_matches(' ').to_owned();
                    self.now.push("\n", 0, None);
                }
                return;
            }
            "hr" => {
                self.end();
                return self.push(Block::new(Kind::Rule, Rich::default()));
            }
            "img" | "image" => return self.picture(e, inside),
            // The cover of many books is a drawing with a picture in it.
            "svg" => {
                if let Some(image) = e.find("image") {
                    self.picture(image, inside);
                }
                return;
            }
            "table" => return self.table(e, inside),
            "picture" => {
                if let Some(image) = e.find("img") {
                    self.picture(image, inside);
                }
                return;
            }
            // What is in it is there for those without scripts, and pictures that load later often are only there.
            "noscript" => {
                if let Some(image) = e.find("img") {
                    self.picture(image, inside);
                }
                return;
            }
            "form" => {}
            _ if markup::is_hidden(name) => return,
            _ => {}
        }
        let mut new = inside.clone();
        match name {
            "b" | "strong" | "th" => new.style |= BOLD,
            "i" | "em" | "cite" | "dfn" | "var" => new.style |= ITALIC,
            "code" | "kbd" | "samp" | "tt" => new.style |= CODE,
            "s" | "strike" | "del" => new.style |= STRIKE,
            "u" | "ins" => new.style |= UNDERLINE,
            "a" => {
                if let Some(link) = e.value("href").and_then(|to| (self.places.link)(to)) {
                    new.link = Some(link);
                }
            }
            _ => {}
        }
        for (is_on, style) in [
            (look.is_bold, BOLD),
            (look.is_italic, ITALIC),
            (look.is_mono, CODE),
            (look.is_struck, STRIKE),
        ] {
            match is_on {
                Some(true) => new.style |= style,
                Some(false) => new.style &= !style,
                None => {}
            }
        }
        if let Some(align) = look
            .align
            .or_else(|| (name == "center").then_some(Align::Center))
        {
            new.align = align;
        }
        match name {
            "sup" => return self.raised(e, &new),
            // How the characters before it are read. What is for browsers that don't know it isn't needed.
            "rp" => return,
            "rt" => {
                new.style |= QUIET;
                self.text("（", &new);
                self.all(e, &new);
                return self.text("）", &new);
            }
            "ul" | "ol" | "menu" | "dir" => return self.list(e, &new),
            "q" => {
                self.text("“", &new);
                self.all(e, &new);
                return self.text("”", &new);
            }
            _ => {}
        }
        let is_block = markup::is_block(name)
            || matches!(
                name,
                "li" | "dt" | "dd" | "body" | "html" | "caption" | "summary" | "figcaption"
            );
        if !is_block {
            return self.all(e, &new);
        }
        self.end();
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                new.kind = Kind::Heading(name.as_bytes()[1] - b'0');
                // They are bold by themselves.
                new.style &= !BOLD;
            }
            "blockquote" => new.kind = Kind::Quote,
            "pre" => {
                new.kind = Kind::Pre;
                new.is_fixed = true;
                new.style &= !CODE;
            }
            "figcaption" | "caption" => new.kind = Kind::Caption,
            "dt" => new.style |= BOLD,
            "dd" => new.level = (new.level + 1).min(DEEPEST_LIST),
            _ => {}
        }
        self.all(e, &new);
        self.end();
    }

    /// Notes of books have small numbers, which would be a part of the word otherwise.
    fn raised(&mut self, e: &Element, inside: &Inside) {
        const SMALL: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
        let text = e.text();
        let text = text.trim();
        let digit = |c: char| c.to_digit(10).map(|d| SMALL[d as usize]);
        let small: Option<String> = text.chars().map(digit).collect();
        // The link can be in it.
        let link = e
            .find("a")
            .and_then(|a| (self.places.link)(a.value("href")?));
        let ids = e.find("a").and_then(|a| a.value("id"));
        self.anchors.extend(ids.map(str::to_owned));
        let new = Inside {
            link: link.or(inside.link.clone()),
            ..inside.clone()
        };
        match small.filter(|s| !s.is_empty()) {
            Some(small) => self.text(&small, &new),
            None => self.all(e, inside),
        }
    }

    fn list(&mut self, e: &Element, inside: &Inside) {
        self.end();
        let is_inner = matches!(inside.kind, Kind::Item(_));
        let level = (inside.level + u8::from(is_inner)).min(DEEPEST_LIST);
        let mut number = e
            .get("start")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(1);
        for node in &e.children {
            let Node::Element(item) = node else {
                continue;
            };
            let mut new = Inside {
                level,
                kind: Kind::Item(String::new()),
                ..inside.clone()
            };
            if item.name != "li" {
                self.element(item, &new);
                continue;
            }
            let sign = match e.name.as_str() {
                "ol" => {
                    number = item
                        .get("value")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(number);
                    let sign = format!("{number}.");
                    number = number.saturating_add(1);
                    sign
                }
                _ => ["•", "◦", "▪"][usize::from(level) % 3].to_owned(),
            };
            let before = self.blocks.len();
            self.anchors.extend(item.value("id").map(str::to_owned));
            new.style = inside.style;
            self.all(item, &new);
            self.end();
            // Only the first text of an item has a sign.
            let first = self.blocks[before..]
                .iter_mut()
                .find(|b| !matches!(b.kind, Kind::Picture { .. }));
            if let Some(Block {
                kind: kind @ (Kind::Item(_) | Kind::Text),
                ..
            }) = first
            {
                *kind = Kind::Item(sign);
            }
        }
    }

    fn picture(&mut self, e: &Element, inside: &Inside) {
        if is_tiny(e) {
            return;
        }
        // Many pages load them later with a script, and have nothing useful in `src`.
        let late = [
            "data-src",
            "data-original",
            "data-lazy-src",
            "src",
            "xlink:href",
            "href",
        ];
        let found = late
            .iter()
            .find_map(|n| (self.places.picture)(e.value(n).filter(|v| !v.starts_with("data:"))?));
        let found = found.or_else(|| {
            let set = e.value("srcset").or(e.value("data-srcset"))?;
            // The last one is mostly the largest.
            let last = set.split(", ").last()?.split_whitespace().next()?;
            (self.places.picture)(last)
        });
        let Some(key) = found else {
            return;
        };
        self.end();
        let alt = markup::line(e.value("alt").unwrap_or_default());
        let mut rich = Rich::default();
        // What is around it can be a link, which isn't followed, as people only want to see it.
        rich.push(&alt, 0, None);
        self.push(Block {
            kind: Kind::Picture { key, alt },
            rich,
            level: inside.level,
            align: Align::Center,
            anchors: Vec::new(),
        });
    }

    fn table(&mut self, e: &Element, inside: &Inside) {
        self.end();
        let mut rows = Vec::new();
        rows_of(e, &mut rows);
        let width = rows.iter().map(|r| r.elements().count()).max().unwrap_or(0);
        // Those with one column, or with whole pages in them, are only for where something is.
        let is_layout = !(2..=12).contains(&width) || e.find("table").is_some() || {
            let mut most = 0;
            e.each(&mut |c| {
                if matches!(c.name.as_str(), "td" | "th") {
                    most = most.max(c.elements().filter(|p| markup::is_block(&p.name)).count());
                }
            });
            most > 3
        };
        if is_layout {
            let plain = Inside {
                kind: Kind::Text,
                ..inside.clone()
            };
            for row in &rows {
                for cell in row.elements() {
                    self.end();
                    self.all(cell, &plain);
                }
            }
            return self.end();
        }
        if let Some(caption) = e.child("caption") {
            self.element(caption, inside);
        }
        for row in rows {
            let is_head = row.elements().all(|c| c.name == "th");
            let mut cells: Vec<Rich> = row.elements().map(|cell| self.cell(cell, inside)).collect();
            cells.resize(width, Rich::default());
            if cells.iter().any(|c| !c.is_empty()) {
                self.push(Block::new(Kind::Row { cells, is_head }, Rich::default()));
            }
        }
    }

    /// One text, whatever is in it
    fn cell(&self, cell: &Element, inside: &Inside) -> Rich {
        let mut inner = Builder {
            places: self.places,
            sheet: self.sheet,
            blocks: Vec::new(),
            now: Rich::default(),
            about: None,
            anchors: Vec::new(),
        };
        let plain = Inside {
            kind: Kind::Text,
            level: 0,
            ..inside.clone()
        };
        inner.all(cell, &plain);
        inner.end();
        let mut all = Rich::default();
        for block in inner.blocks {
            if !all.text.is_empty() {
                all.push("\n", 0, None);
            }
            let start = all.count();
            all.text += &block.rich.text;
            let moved = |r: &Range<usize>| r.start + start..r.end + start;
            all.spans
                .extend(block.rich.spans.iter().map(|(r, s)| (moved(r), *s)));
            all.links
                .extend(block.rich.links.iter().map(|(r, l)| (moved(r), l.clone())));
        }
        all
    }
}

fn rows_of<'a>(e: &'a Element, rows: &mut Vec<&'a Element>) {
    for child in e.elements() {
        match child.name.as_str() {
            "tr" => rows.push(child),
            "tbody" | "thead" | "tfoot" => rows_of(child, rows),
            _ => {}
        }
    }
}

/// Pictures of one pixel are only there to know who has read something.
fn is_tiny(e: &Element) -> bool {
    let side = |name: &str| {
        let text = e.value(name)?.trim_end_matches("px");
        text.parse::<f64>().ok()
    };
    let is_small = |n: Option<f64>| n.is_some_and(|n| n <= 2.0);
    let style = e.get("style").unwrap_or_default().replace(' ', "");
    let is_small_too = [
        "width:1px",
        "height:1px",
        "width:0",
        "height:0",
        "display:none",
    ];
    is_small(side("width"))
        || is_small(side("height"))
        || is_small_too
            .iter()
            .any(|s| style.split(';').any(|r| r == *s))
}

/// Where to cut a chapter, so that not all of a long one has to be laid out at once: before headings if possible
pub fn parts(blocks: &[Block]) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, block) in blocks.iter().enumerate() {
        let is_good = matches!(block.kind, Kind::Heading(_)) && size >= SMALL_PART;
        if i > start && (is_good || size >= PART || i - start >= PART_BLOCKS) {
            parts.push(start..i);
            (start, size) = (i, 0);
        }
        size += block.count();
    }
    parts.push(start..blocks.len());
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(html: &str) -> Vec<Block> {
        let web = |to: &str| byo_feeds::address::join("https://a.org/x/", to);
        let places = Places {
            link: &web,
            picture: &web,
        };
        read(&markup::html(html), &places, &Sheet::default())
    }

    fn short(html: &str) -> Vec<String> {
        let one = |b: &Block| match &b.kind {
            Kind::Text => b.rich.text.clone(),
            Kind::Heading(level) => format!("h{level} {}", b.rich.text),
            Kind::Item(sign) => format!("{}{sign} {}", " ".repeat(b.level.into()), b.rich.text),
            Kind::Picture { key, alt } => format!("[{key} {alt}]"),
            Kind::Row { .. } => b.text(),
            kind => format!("{kind:?} {}", b.rich.text),
        };
        blocks(html).iter().map(one).collect()
    }

    #[test]
    fn texts() {
        assert_eq!(
            short(
                "<h1>A  <b>b</b></h1>\n<p>One\n two<br> three</p>four<div><p>five</p></div><script>x</script><style>y</style>"
            ),
            ["h1 A b", "One two\nthree", "four", "five"]
        );
        assert_eq!(
            short("<pre>a\n  b</pre><hr><blockquote><p>c</p></blockquote>"),
            ["Pre a\n  b", "Rule ", "Quote c"]
        );
        assert_eq!(
            short("word<sup><a href='#1'>12</a></sup> x<sup>th</sup>"),
            ["word¹² xth"]
        );
        assert_eq!(
            short("<p>&nbsp;</p><p> </p><p aria-hidden='true'>x</p>"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn lists_and_tables() {
        assert_eq!(
            short("<ol start=3><li>a<li><p>b</p><p>c</p><ul><li>d</ul></ol>"),
            ["3. a", "4. b", " c", " ◦ d"]
        );
        assert_eq!(
            short("<table><tr><th>a<th>b<tr><td>c<td>d</table>"),
            ["a\tb", "c\td"]
        );
        assert_eq!(short("<table><tr><td><p>a</p><p>b</p></table>"), ["a", "b"]);
    }

    #[test]
    fn pictures() {
        assert_eq!(
            short(
                "<p>a<img src='b.png' alt='B'>c<img src=/t.gif width=1 height=1><img src='data:x' data-src='/d.png'></p>"
            ),
            [
                "a",
                "[https://a.org/x/b.png B]",
                "c",
                "[https://a.org/d.png ]"
            ]
        );
        assert_eq!(
            short("<svg><image xlink:href='c.jpg'></image></svg>"),
            ["[https://a.org/x/c.jpg ]"]
        );
    }

    #[test]
    fn styles_and_links() {
        let all =
            blocks("<p>a <i>b <b>c</b></i> <a href='/l'>d</a><a href='javascript:x'>e</a> </p>");
        let rich = &all[0].rich;
        assert_eq!(rich.text, "a b c de");
        assert_eq!(rich.spans, [(2..4, ITALIC), (4..5, ITALIC | BOLD)]);
        assert_eq!(rich.links, [(6..7, "https://a.org/l".to_owned())]);
        assert_eq!(
            (rich.link_at(6), rich.link_at(7)),
            (Some("https://a.org/l"), None)
        );

        let mut sheet = Sheet::default();
        sheet.add(
            "/* p {display:none} */ @import 'x'; @media print { p { display: none } } .it, span.x > b { font-style: italic }\
             p.c { text-align: center } .gone { display: none } i { font-style: normal }",
        );
        let none = |_: &str| None;
        let places = Places {
            link: &none,
            picture: &none,
        };
        let page = markup::xml(
            "<body><p class='c'><span class='a it'>x</span><i>y</i><b class='gone'>z</b></p></body>",
        );
        let all = read(&page, &places, &sheet);
        assert_eq!(
            (all[0].rich.text.as_str(), all[0].align),
            ("xy", Align::Center)
        );
        assert_eq!(all[0].rich.spans, [(0..1, ITALIC)]);
    }

    #[test]
    fn readings_of_words() {
        let all = blocks("<p><ruby>漢字<rp>(</rp><rt>かんじ</rt><rp>)</rp></ruby>だ</p>");
        assert_eq!(all[0].rich.text, "漢字（かんじ）だ");
        assert_eq!(all[0].rich.spans, [(2..7, QUIET)]);
    }

    #[test]
    fn how_it_is_written() {
        let of = |html: &str, css: &str| {
            let mut sheet = Sheet::default();
            sheet.add(css);
            writing(&markup::xml(html), &sheet)
        };
        let page = "<html class='v'><head><title>a</title></head><body><p>a</p></body></html>";
        assert_eq!(of(page, ""), None);
        let css = "html.v { -epub-writing-mode: vertical-rl } p { writing-mode: horizontal-tb }";
        assert_eq!(
            of(page, "html.v { -epub-writing-mode: vertical-rl }"),
            Some(Writing::VerticalRl)
        );
        // That is only about a paragraph.
        assert_eq!(of(page, css), Some(Writing::VerticalRl));
        assert_eq!(
            of(page, "body { writing-mode: vertical-lr }"),
            Some(Writing::VerticalLr)
        );
    }

    #[test]
    fn places_in_it() {
        let all = blocks("<h2 id='a'>A</h2><p>b <a id='c'></a>c</p><p id='d'>d</p>");
        let ids: Vec<_> = all.iter().map(|b| b.anchors.join(" ")).collect();
        assert_eq!(ids, ["a", "c", "d"]);
    }

    #[test]
    fn long_chapters() {
        let text = |count: usize| Block::plain(Kind::Text, &"x".repeat(count));
        let heading = || Block::plain(Kind::Heading(2), "x");
        let all = [
            heading(),
            text(100),
            heading(),
            text(20_000),
            heading(),
            text(30_000),
            text(20_000),
            text(1),
        ];
        assert_eq!(parts(&all), [0..4, 4..7, 7..8]);
        assert_eq!(parts(&[]), [0..0]);
    }
}
