//! What a page consists of, whether it is one of ours or a manual page.

use std::ops::Range;

use byo_kit::markdown::{self, Block, Rich};

/// A piece of a page, below the one before it
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub kind: Kind,
    /// How far it is moved to the right, in columns of a terminal
    pub indent: usize,
    /// It follows the one before without much space, such as what an option means after its name.
    pub is_tight: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// From 1, which is the title of a whole page
    Heading(usize, Rich),
    Text(Rich),
    Quote(Rich),
    /// What is before it, such as a bullet, and its text
    Item(String, Rich),
    /// Commands, code and so on, where each character has its place
    Fixed(Rich),
    /// The first row is the header.
    Table(Vec<Vec<Rich>>),
    Rule,
}

impl Piece {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            indent: 0,
            is_tight: false,
        }
    }

    /// All texts in it, in the order that one reads them in
    pub fn texts(&self) -> Vec<&Rich> {
        match &self.kind {
            Kind::Heading(_, rich)
            | Kind::Text(rich)
            | Kind::Quote(rich)
            | Kind::Item(_, rich)
            | Kind::Fixed(rich) => vec![rich],
            Kind::Table(rows) => rows.iter().flatten().collect(),
            Kind::Rule => Vec::new(),
        }
    }

    pub fn heading(&self) -> Option<(usize, &str)> {
        match &self.kind {
            Kind::Heading(level, rich) => Some((*level, &rich.text)),
            _ => None,
        }
    }
}

/// How far one level of a list is moved to the right
const LEVEL: usize = 4;

pub fn of_markdown(text: &str) -> Vec<Piece> {
    let mut before = false;
    let pieces = markdown::read(text).into_iter().map(|block| {
        let mut indent = 0;
        let kind = match block {
            Block::Text(rich) => Kind::Text(rich),
            Block::Heading(level, rich) => Kind::Heading(level, rich),
            Block::Quote(rich) => Kind::Quote(rich),
            Block::Item(depth, sign, rich) => {
                indent = depth * LEVEL;
                Kind::Item(sign, rich)
            }
            Block::Code { text, .. } => Kind::Fixed(Rich {
                text,
                ..Rich::default()
            }),
            Block::Table(rows) => Kind::Table(rows),
            Block::Rule => Kind::Rule,
        };
        let is_item = matches!(kind, Kind::Item(..));
        let is_tight = std::mem::replace(&mut before, is_item) && is_item;
        Piece {
            kind: joined(kind),
            indent,
            is_tight,
        }
    });
    pieces.collect()
}

/// Lines of a file end where it was convenient, not where a paragraph does.
fn joined(mut kind: Kind) -> Kind {
    if let Kind::Text(rich) | Kind::Quote(rich) | Kind::Item(_, rich) = &mut kind {
        rich.text = rich.text.replace('\n', " ");
    }
    kind
}

/// Whether an address is about a heading: `#new-folder` for “New Folder”
pub fn anchor(heading: &str) -> String {
    let mut anchor = String::new();
    for c in heading.to_lowercase().chars() {
        match c {
            c if c.is_alphanumeric() => anchor.push(c),
            ' ' | '-' | '_' => anchor.push('-'),
            _ => {}
        }
    }
    anchor
}

/// The page as plain text
pub fn plain(pieces: &[Piece]) -> String {
    let mut out = String::new();
    for piece in pieces {
        if !out.is_empty() {
            out += if piece.is_tight { "\n" } else { "\n\n" };
        }
        let indent = " ".repeat(piece.indent);
        match &piece.kind {
            Kind::Item(sign, rich) => out += &format!("{indent}{sign} {}", rich.text),
            Kind::Table(rows) => {
                let row = |row: &Vec<Rich>| {
                    let cells: Vec<_> = row.iter().map(|c| &*c.text).collect();
                    cells.join("\t")
                };
                out += &rows.iter().map(row).collect::<Vec<_>>().join("\n");
            }
            Kind::Rule => out += "—",
            _ => {
                let text = piece.texts().first().map_or("", |r| &*r.text);
                let lines: Vec<_> = text.lines().map(|l| format!("{indent}{l}")).collect();
                out += &lines.join("\n");
            }
        }
    }
    out.push('\n');
    out
}

/// More than this can't be counted by anyone.
const MOST: usize = 2000;

/// Where something was found: the piece, which of its texts, and the characters in that
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub piece: usize,
    pub text: usize,
    pub range: Range<usize>,
}

/// The same letter whether it is large or small. Those that become several stay as they are, so that
/// everything is still where it was.
fn fold(c: char) -> char {
    let mut small = c.to_lowercase();
    match (small.next(), small.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

pub fn find(pieces: &[Piece], sought: &str) -> Vec<Found> {
    let sought: String = sought.chars().map(fold).collect();
    let mut all = Vec::new();
    if sought.trim().is_empty() {
        return all;
    }
    let len = sought.chars().count();
    for (piece, content) in pieces.iter().enumerate() {
        for (text, rich) in content.texts().into_iter().enumerate() {
            let folded: String = rich.text.chars().map(fold).collect();
            let (mut byte, mut at) = (0, 0);
            for (start, _) in folded.match_indices(&*sought) {
                at += folded[byte..start].chars().count();
                byte = start;
                all.push(Found {
                    piece,
                    text,
                    range: at..at + len,
                });
                if all.len() == MOST {
                    return all;
                }
            }
        }
    }
    all
}
