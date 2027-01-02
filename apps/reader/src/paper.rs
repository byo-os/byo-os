//! Text to read, as our own views: how it looks, where its lines and pages are, and what is selected in it.
//!
//! The compositor lays out the blocks, and says how high each is (`!resize`). All of our lines in a block are equally high, so
//! that is enough to know where each line is, and to begin a new page between two of them. A page is a window onto the column
//! of all blocks, which is moved up, and as high as the lines that fit.

use std::ops::Range;

use byo::Prop;
use byo_kit::mirror::Writing;
use byo_kit::out::val;
use byo_kit::page::{Page, Part};
use byo_kit::tr;
use serde::{Deserialize, Serialize};

use crate::content::{Align, BOLD, Block, CODE, ITALIC, Kind, QUIET, Rich, STRIKE, UNDERLINE};
use crate::pictures::{Pictures, State};

/// How far each level is to the right, in pixels
const LEVEL: usize = 22;
/// How wide the sign of an item is, at least
const SIGN: usize = 24;

/// A place in a text: the block, and the character in it
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    pub block: usize,
    pub at: usize,
}

impl Spot {
    pub fn new(block: usize, at: usize) -> Self {
        Self { block, at }
    }
}

/// The colors to read with
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    /// Classes of what is behind the text, which are empty for that of the window
    pub back: &'static str,
    /// The same for a page that lies on others
    pub paper: &'static str,
    pub text: &'static str,
    pub faint: &'static str,
    pub link: &'static str,
    pub selected: &'static str,
    pub line: &'static str,
    /// What is behind code
    pub card: &'static str,
}

impl Colors {
    pub fn find(name: &str) -> Self {
        match name {
            "light" => Self {
                back: "bg-[#ffffff]",
                paper: "bg-[#ffffff]",
                text: "text-[#1d1d1f]",
                faint: "text-[#6e6e73]",
                link: "text-[#0a5fc2]",
                selected: "bg-[#b5d6fc]",
                line: "[#dcdce0]",
                card: "bg-[#f4f4f6]",
            },
            "sepia" => Self {
                back: "bg-[#f7eedd]",
                paper: "bg-[#f7eedd]",
                text: "text-[#43372a]",
                faint: "text-[#806f59]",
                link: "text-[#8f4f12]",
                selected: "bg-[#e2cca2]",
                line: "[#dfd0b5]",
                card: "bg-[#efe3cc]",
            },
            "gray" => Self {
                back: "bg-[#4a4a4d]",
                paper: "bg-[#4a4a4d]",
                text: "text-[#ececee]",
                faint: "text-[#bcbcc2]",
                link: "text-[#a9cdfa]",
                selected: "bg-[#5d7ba6]",
                line: "[#6a6a6e]",
                card: "bg-[#57575b]",
            },
            "dark" => Self {
                back: "bg-[#1b1b1d]",
                paper: "bg-[#1b1b1d]",
                text: "text-[#d6d6da]",
                faint: "text-[#98989f]",
                link: "text-[#7fb2f5]",
                selected: "bg-[#34517c]",
                line: "[#3a3a3e]",
                card: "bg-[#262629]",
            },
            _ => Self {
                back: "",
                paper: "bg-surface",
                text: "text-fg",
                faint: "text-fg-muted",
                link: "text-accent",
                selected: "bg-selected",
                line: "line",
                card: "bg-control/50",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Of ordinary text, in pixels
    pub size: f64,
    /// How high a line is, as a multiple of the size
    pub leading: f64,
    /// Empty for the font of the system
    pub family: String,
    pub is_justified: bool,
    pub colors: Colors,
    /// How wide the column is, or how high if lines go down
    pub width: f64,
    /// How high pictures can be, or how wide
    pub height: f64,
}

/// Something in another color
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub from: Spot,
    pub to: Spot,
    pub class: String,
}

/// One line, or something that can't be cut
#[derive(Debug, Clone, Copy, PartialEq)]
struct Atom {
    top: f64,
    bottom: f64,
    block: usize,
    line: usize,
    /// How many lines the block has
    lines: usize,
    /// It belongs to what comes next, as headings do.
    keeps: bool,
}

/// Where everything is, once all blocks have said how high they are
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    atoms: Vec<Atom>,
    counts: Vec<usize>,
    /// Where each block begins, with the space above it
    starts: Vec<f64>,
    pub height: f64,
}

impl Layout {
    /// The blocks that one sees between two places, and where the first one begins
    pub fn blocks_in(&self, (top, bottom): (f64, f64)) -> (Range<usize>, f64) {
        let before = |y: f64| self.starts.partition_point(|s| *s <= y);
        let first = before(top + 0.5).saturating_sub(1);
        let end = before(bottom - 0.5).max(first);
        let start = self.starts.get(first).copied().unwrap_or(0.0);
        (first..end, start)
    }

    fn index_of(&self, spot: Spot) -> Option<usize> {
        let start = self.atoms.partition_point(|a| a.block < spot.block);
        let atom = self.atoms.get(start)?;
        let count = self.counts.get(spot.block).copied().unwrap_or(0).max(1);
        let line = (spot.at * atom.lines / count).min(atom.lines - 1);
        let is_same = atom.block == spot.block;
        Some(if is_same { start + line } else { start })
    }

    /// About where a character is. It is only exact for the first ones of a line that `spot_at` has found.
    pub fn y_of(&self, spot: Spot) -> f64 {
        self.index_of(spot).map_or(0.0, |i| self.atoms[i].top)
    }

    /// The first line that isn't above `y`
    pub fn spot_at(&self, y: f64) -> Spot {
        let i = self.atoms.partition_point(|a| a.bottom <= y + 1.0);
        let Some(atom) = self.atoms.get(i).or(self.atoms.last()) else {
            return Spot::default();
        };
        let count = self.counts[atom.block];
        Spot::new(atom.block, (atom.line * count).div_ceil(atom.lines))
    }

    /// The top and bottom of each page. There is always one.
    pub fn pages(&self, height: f64) -> Vec<(f64, f64)> {
        let mut pages = Vec::new();
        let mut first = 0;
        while let Some(start) = self.atoms.get(first) {
            let fits = |a: &Atom| a.bottom - start.top <= height + 0.5;
            let mut end = first + self.atoms[first..].iter().take_while(|a| fits(a)).count();
            if end == first {
                // Something that is larger than a page is cut.
                let mut top = start.top;
                while start.bottom - top > height && height >= 1.0 && pages.len() < 100_000 {
                    pages.push((top, top + height));
                    top += height;
                }
                pages.push((top, start.bottom));
                first += 1;
                continue;
            }
            if end < self.atoms.len() {
                let full = end;
                // No heading without its text, and no first line alone
                let is_bad = |i: usize| {
                    let last = &self.atoms[i];
                    last.keeps || last.line == 0 && last.lines > 2
                };
                while end > first + 1 && is_bad(end - 1) {
                    end -= 1;
                }
                if end == first + 1 && is_bad(first) {
                    end = full;
                }
            }
            pages.push((start.top, self.atoms[end - 1].bottom));
            first = end;
        }
        if pages.is_empty() {
            pages.push((0.0, 0.0));
        }
        pages
    }
}

/// How large the text of a kind is, and how high its lines are, as a multiple of that
fn size_of(kind: &Kind, style: &Style) -> (f64, f64) {
    let (times, leading) = match kind {
        Kind::Heading(1) => (1.7, 1.2),
        Kind::Heading(2) => (1.4, 1.25),
        Kind::Heading(3) => (1.2, 1.3),
        Kind::Heading(_) => (1.05, 1.35),
        Kind::Pre => (0.85, 1.45),
        Kind::Caption => (0.82, 1.4),
        Kind::Row { .. } => (0.88, 1.4),
        _ => (1.0, style.leading),
    };
    ((style.size * times).round(), leading)
}

/// The space before a block, in pixels
fn space(before: Option<&Block>, block: &Block, style: &Style) -> usize {
    let Some(before) = before else {
        return 0;
    };
    let both_are = |f: fn(&Kind) -> bool| f(&before.kind) && f(&block.kind);
    let times = match &block.kind {
        Kind::Heading(1 | 2) => 1.7,
        Kind::Heading(_) => 1.3,
        Kind::Item(_) if both_are(|k| matches!(k, Kind::Item(_))) => 0.35,
        Kind::Row { .. } if both_are(|k| matches!(k, Kind::Row { .. })) => 0.0,
        Kind::Caption => 0.4,
        Kind::Picture { .. } | Kind::Rule | Kind::Row { .. } => 1.1,
        _ => match before.kind {
            Kind::Heading(_) => 0.55,
            Kind::Picture { .. } | Kind::Caption | Kind::Rule | Kind::Row { .. } => 1.1,
            _ => 0.8,
        },
    };
    (style.size * times).round() as usize
}

/// What is above and below the text in the same box
fn frame(kind: &Kind) -> (usize, usize) {
    match kind {
        Kind::Pre => (10, 10),
        // With a line of one pixel
        Kind::Row { .. } => (6, 7),
        _ => (0, 0),
    }
}

/// Something to read, and what someone does with it
pub struct Paper {
    /// The start of all IDs
    pub id: String,
    /// Another one for each text, so that nothing of the last one is taken for the new one
    pub number: u64,
    pub blocks: Vec<Block>,
    /// The language of the text, such as `ja`, or empty. Chinese characters look different in each.
    pub language: String,
    /// Where lines go. All that is called a height here is from line to line, so it is a width if they go down.
    pub writing: Writing,
    heights: Vec<Option<f64>>,
    /// Something is higher or lower than before.
    is_moved: bool,
    layout: Option<Layout>,
    /// Where someone has begun to select, and where they are now
    pub selection: Option<(Spot, Spot)>,
}

impl Paper {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            number: 0,
            blocks: Vec::new(),
            language: String::new(),
            writing: Writing::Horizontal,
            heights: Vec::new(),
            is_moved: false,
            layout: None,
            selection: None,
        }
    }

    pub fn set(&mut self, blocks: Vec<Block>) {
        self.number += 1;
        self.heights = vec![None; blocks.len()];
        self.blocks = blocks;
        self.layout = None;
        self.is_moved = true;
        self.selection = None;
    }

    pub fn name(&self, what: &str) -> String {
        format!("{}-{what}", self.id)
    }

    /// The view that the blocks are in, which is another one for each text
    pub fn lines(&self) -> String {
        format!("{}-lines-{}", self.id, self.number)
    }

    /// The block of an ID such as `b1-text-3-12`, unless it is of a text that isn't shown any more. On a page, it is
    /// `b1-p7text-3-12`.
    pub fn block_of(&self, id: &str, what: &str) -> Option<usize> {
        let id = id.rsplit(':').next()?;
        let rest = id.strip_prefix(&*self.id)?.strip_prefix('-')?;
        let on_page = rest
            .strip_prefix('p')
            .map(|r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
        // Only the column says how high they are.
        let rest = on_page
            .filter(|r| what != "in" && r.starts_with(what))
            .unwrap_or(rest);
        let mut parts = rest.strip_prefix(what)?.strip_prefix('-')?.split('-');
        let number: u64 = parts.next()?.parse().ok()?;
        let block = parts.next()?.parse().ok()?;
        (number == self.number && block < self.blocks.len()).then_some(block)
    }

    /// The key of the picture if there is nothing else, as on the cover of a book
    pub fn cover(&self) -> Option<&str> {
        match &self.blocks[..] {
            [
                Block {
                    kind: Kind::Picture { key, .. },
                    ..
                },
            ] => Some(key),
            _ => None,
        }
    }

    /// That picture, as large as the page. Until it is there, or if there is none, one sees what is said about it.
    pub fn draw_cover(&self, key: &str, space: (f64, f64), pictures: &mut Pictures) -> Part {
        let id = format!("{}-cover-{}", self.id, self.number);
        let alt = self.blocks.first().map(Block::text).unwrap_or_default();
        Part::new("view", id, |id, page| {
            let State::Ready { prop, size } = pictures.get(key) else {
                let class = "absolute inset-0 items-center justify-center p-6";
                return page.view(id, class, |page| {
                    page.text(&format!("{id}-alt"), &alt, "text-sm text-center opacity-60");
                });
            };
            let (left, top, width, height) = filling(size, space);
            let mut props = vec![
                val("class", "absolute"),
                val("left", format!("{left:.2}")),
                val("top", format!("{top:.2}")),
                val("width", format!("{width:.2}")),
                val("height", format!("{height:.2}")),
            ];
            props.extend((!alt.is_empty()).then(|| val("aria-label", &*alt)));
            props.push(prop);
            page.put("view", id, &props);
        })
    }

    // -- Where everything is ---------------------------------------------------------

    /// A block says how high it is. Returns whether it was one.
    pub fn measured(&mut self, id: &str, height: f64) -> bool {
        let Some(at) = self.block_of(id, "in") else {
            return false;
        };
        let old = self.heights[at].replace(height);
        if old.is_none_or(|old| (old - height).abs() > 0.1) {
            self.is_moved = true;
            self.layout = None;
        }
        true
    }

    /// Whether something has moved since this was asked the last time, and all is known now
    pub fn settle(&mut self, style: &Style) -> bool {
        if !self.is_moved || self.heights.iter().any(Option::is_none) {
            return false;
        }
        self.is_moved = false;
        self.layout = Some(self.compute(style));
        true
    }

    /// The style is another one, so all has to be computed again.
    pub fn restyle(&mut self) {
        self.is_moved = true;
        self.layout = None;
    }

    pub fn layout(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }

    fn compute(&self, style: &Style) -> Layout {
        let mut atoms = Vec::new();
        let mut starts = Vec::new();
        let mut y = 0.0;
        for (i, block) in self.blocks.iter().enumerate() {
            let before = i.checked_sub(1).map(|b| &self.blocks[b]);
            let (above, below) = frame(&block.kind);
            starts.push(y);
            y += space(before, block, style) as f64;
            let height = self.heights[i].unwrap_or(0.0);
            let is_text = !matches!(
                block.kind,
                Kind::Picture { .. } | Kind::Rule | Kind::Row { .. }
            );
            let (size, leading) = size_of(&block.kind, style);
            let lines = match is_text {
                true => (height / (size * leading)).round().max(1.0) as usize,
                false => 1,
            };
            let pitch = height / lines as f64;
            let start = y + above as f64;
            for line in 0..lines {
                atoms.push(Atom {
                    top: if line == 0 {
                        y
                    } else {
                        start + pitch * line as f64
                    },
                    bottom: match line + 1 == lines {
                        true => start + height + below as f64,
                        false => start + pitch * (line + 1) as f64,
                    },
                    block: i,
                    line,
                    lines,
                    keeps: matches!(block.kind, Kind::Heading(_)),
                });
            }
            y = start + height + below as f64;
        }
        Layout {
            atoms,
            counts: self.blocks.iter().map(Block::count).collect(),
            starts,
            height: y,
        }
    }

    // -- Selecting -----------------------------------------------------------------

    /// What an answer to `?text-hit` means
    pub fn hit(&self, target: &str, index: usize) -> Option<Spot> {
        let block = self.block_of(target, "text")?;
        let at = match &self.blocks[block].kind {
            // The number after that is the cell.
            Kind::Row { cells, .. } => {
                let cell = target.rsplit('-').next()?.parse::<usize>().ok()?;
                let before = cells.iter().take(cell).map(|c| c.count() + 1);
                before.sum::<usize>() + index
            }
            _ => index,
        };
        Some(Spot::new(block, at.min(self.blocks[block].count())))
    }

    /// From the first to the last character, if something is selected
    pub fn selected(&self) -> Option<(Spot, Spot)> {
        let (a, b) = self.selection?;
        (a != b).then(|| (a.min(b), a.max(b)))
    }

    /// The characters of a block that are in a range
    pub fn part(&self, i: usize, from: Spot, to: Spot) -> Range<usize> {
        let count = self.blocks[i].count();
        let start = if from.block == i {
            from.at.min(count)
        } else {
            0
        };
        let end = if to.block == i {
            to.at.min(count)
        } else {
            count
        };
        match from.block <= i && i <= to.block && start < end {
            true => start..end,
            false => 0..0,
        }
    }

    pub fn text(&self, from: Spot, to: Spot) -> String {
        let last = to.block.min(self.blocks.len().saturating_sub(1));
        let parts = (from.block..=last)
            .filter(|i| *i < self.blocks.len())
            .map(|i| {
                let range = self.part(i, from, to);
                let text = self.blocks[i].text();
                text.chars()
                    .skip(range.start)
                    .take(range.len())
                    .collect::<String>()
            });
        parts
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn selected_text(&self) -> String {
        self.selected()
            .map_or(String::new(), |(from, to)| self.text(from, to))
    }

    pub fn select_word(&mut self, spot: Spot) {
        let text = self.blocks[spot.block].text();
        let byte = text
            .char_indices()
            .nth(spot.at)
            .map_or(text.len(), |(i, _)| i);
        let word = byo_kit::text_tools::words_at(&text, byte..byte);
        let at = |byte: usize| Spot::new(spot.block, text[..byte].chars().count());
        self.selection = Some((at(word.start), at(word.end)));
    }

    pub fn select_paragraph(&mut self, spot: Spot) {
        let end = self.blocks[spot.block].count();
        self.selection = Some((Spot::new(spot.block, 0), Spot::new(spot.block, end)));
    }

    pub fn select_all(&mut self) {
        let last = self.blocks.len().saturating_sub(1);
        let end = self.blocks.last().map_or(0, Block::count);
        self.selection = Some((Spot::default(), Spot::new(last, end)));
    }

    pub fn link_at(&self, spot: Spot) -> Option<&str> {
        self.blocks.get(spot.block)?.rich.link_at(spot.at)
    }

    // -- Drawing -------------------------------------------------------------------

    /// All blocks, for the view that they are in
    pub fn draw(&self, style: &Style, marks: &[Mark], pictures: &mut Pictures) -> Vec<Part> {
        self.draw_some(0..self.blocks.len(), "", style, marks, pictures)
    }

    /// The same without what is selected or marked, to find out how high all of it is
    pub fn column(&self, style: &Style, pictures: &mut Pictures) -> Vec<Part> {
        let blocks = self.blocks.iter().enumerate().map(|(i, block)| {
            let before = i.checked_sub(1).map(|b| &self.blocks[b]);
            let above = space(before, block, style);
            self.block((i, ""), block, above, style, String::new(), pictures)
        });
        blocks.collect()
    }

    /// Some of them once more, such as those of a page. `on` is in their IDs, such as `p7`.
    pub fn draw_some(
        &self,
        range: Range<usize>,
        on: &str,
        style: &Style,
        marks: &[Mark],
        pictures: &mut Pictures,
    ) -> Vec<Part> {
        let mut all = marks.to_vec();
        all.extend(self.selected().map(|(from, to)| Mark {
            from,
            to,
            class: style.colors.selected.to_owned(),
        }));
        let blocks = self.blocks.iter().enumerate();
        let blocks = blocks.take(range.end).skip(range.start);
        let blocks = blocks.map(|(i, block)| {
            let before = i.checked_sub(1).map(|b| &self.blocks[b]);
            let above = space(before, block, style);
            let marks = self.marks(i, &all);
            self.block((i, on), block, above, style, marks, pictures)
        });
        blocks.collect()
    }

    fn marks(&self, i: usize, all: &[Mark]) -> String {
        let parts = all.iter().filter(|m| m.from.block <= i && i <= m.to.block);
        let parts = parts.filter_map(|m| {
            let range = self.part(i, m.from, m.to);
            (!range.is_empty()).then(|| format!("{}-{} {}", range.start, range.end, m.class))
        });
        parts.collect::<Vec<_>>().join(", ")
    }

    fn block(
        &self,
        (i, on): (usize, &str),
        block: &Block,
        above: usize,
        style: &Style,
        marks: String,
        pictures: &mut Pictures,
    ) -> Part {
        let colors = &style.colors;
        let name = |what: &str| format!("{}-{on}{what}-{}-{i}", self.id, self.number);
        let left = usize::from(block.level) * LEVEL;
        let (size, leading) = size_of(&block.kind, style);
        let align = match (block.align, style.is_justified) {
            (Align::Center, _) => " text-center",
            (Align::End, _) => " text-end",
            (Align::Start, true)
                if matches!(block.kind, Kind::Text | Kind::Item(_) | Kind::Quote) =>
            {
                " text-justify"
            }
            _ => "",
        };
        let color = match block.kind {
            Kind::Caption | Kind::Quote => colors.faint,
            _ => colors.text,
        };
        let weight = match &block.kind {
            Kind::Heading(_) | Kind::Row { is_head: true, .. } => " font-semibold",
            Kind::Pre => " font-mono",
            _ => "",
        };
        let class = format!(
            "text-[{size}px] leading-[{leading}] {color}{weight}{align} inline-full break-words"
        );
        let text = |id: &str, rich: &Rich, marks: String, page: &mut Page| {
            let mut props = vec![val("content", &*rich.text), val("class", &*class)];
            let spans = spans(rich, colors);
            props.extend((!spans.is_empty()).then(|| val("spans", spans)));
            props.extend((!marks.is_empty()).then(|| val("marks", marks)));
            let is_own = !style.family.is_empty() && block.kind != Kind::Pre;
            props.extend(is_own.then(|| val("font-family", &*style.family)));
            let is_known = !self.language.is_empty();
            props.extend(is_known.then(|| val("lang", &*self.language)));
            page.put("text", id, &props);
        };
        // What is measured
        let inner = |class: &str| {
            let mut props = vec![val("class", format!("flex-1 min-inline-0 {class}"))];
            props.extend(on.is_empty().then(|| val("events", "resize")));
            props
        };
        Part::new("view", name("block"), |id, page| {
            let class = format!("inline-full flex-row shrink-0 pbs-[{above}px] ps-[{left}px]");
            page.view(id, &class, |page| match &block.kind {
                Kind::Text | Kind::Heading(_) | Kind::Caption => {
                    page.put_with("view", &name("in"), &inner("flex-col"), |page| {
                        text(&name("text"), &block.rich, marks, page);
                    });
                }
                Kind::Quote => {
                    let class = format!(
                        "flex-1 min-inline-0 flex-row ps-4 border-s-2 border-{}",
                        colors.line
                    );
                    page.view(&name("quote"), &class, |page| {
                        page.put_with("view", &name("in"), &inner("flex-col"), |page| {
                            text(&name("text"), &block.rich, marks, page);
                        });
                    });
                }
                Kind::Pre => {
                    let class = format!(
                        "flex-1 min-inline-0 flex-row ps-3 pe-3 pbs-[10px] pbe-[10px] rounded-card {}",
                        colors.card
                    );
                    page.view(&name("code"), &class, |page| {
                        page.put_with("view", &name("in"), &inner("flex-col"), |page| {
                            text(&name("text"), &block.rich, marks, page);
                        });
                    });
                }
                Kind::Item(sign) => {
                    let digits = sign.chars().count();
                    let width = SIGN.max((digits as f64 * size * 0.62 + 6.0) as usize);
                    let class = format!(
                        "inline-[{width}px] shrink-0 select-none text-[{size}px] leading-[{leading}] {}",
                        colors.faint
                    );
                    page.text(&name("sign"), sign, &class);
                    page.put_with("view", &name("in"), &inner("flex-col"), |page| {
                        text(&name("text"), &block.rich, marks, page);
                    });
                }
                Kind::Rule => {
                    page.put_with(
                        "view",
                        &name("in"),
                        &inner("flex-row justify-center"),
                        |page| {
                            let class = format!("inline-24 block-px bg-{}", colors.line);
                            page.view(&name("line"), &class, |_| ());
                        },
                    );
                }
                Kind::Row { cells, .. } => {
                    let class = format!(
                        "flex-1 min-inline-0 flex-row pbs-[6px] pbe-[6px] border-be border-{}",
                        colors.line
                    );
                    page.view(&name("row"), &class, |page| {
                        page.put_with("view", &name("in"), &inner("flex-row gap-4"), |page| {
                            for (c, cell) in cells.iter().enumerate() {
                                page.view(
                                    &format!("{}-{c}", name("cell")),
                                    "flex-1 min-inline-0 flex-col",
                                    |page| {
                                        text(
                                            &format!("{}-{c}", name("text")),
                                            cell,
                                            String::new(),
                                            page,
                                        );
                                    },
                                );
                            }
                        });
                    });
                }
                Kind::Picture { key, alt } => {
                    page.put_with(
                        "view",
                        &name("in"),
                        &inner("flex-row justify-center"),
                        |page| {
                            picture(
                                &name("picture"),
                                (key, alt),
                                (style, self.writing),
                                pictures,
                                page,
                            );
                        },
                    );
                }
            });
        })
    }
}

/// All places of a text in blocks, whether letters are large or small
pub fn find(blocks: &[Block], text: &str, most: usize) -> Vec<(Spot, Spot)> {
    // Letter by letter, as some have another length in lower case.
    let lower = |text: &str| -> Vec<char> {
        text.chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect()
    };
    let text = lower(text.trim());
    let mut found = Vec::new();
    if text.is_empty() {
        return found;
    }
    for (i, block) in blocks.iter().enumerate() {
        let letters = lower(&block.text());
        let mut at = 0;
        while at + text.len() <= letters.len() {
            if letters[at..at + text.len()] != text[..] {
                at += 1;
                continue;
            }
            found.push((Spot::new(i, at), Spot::new(i, at + text.len())));
            if found.len() >= most {
                return found;
            }
            at += text.len();
        }
    }
    found
}

fn spans(rich: &Rich, colors: &Colors) -> String {
    let names = [
        (BOLD, "font-semibold"),
        (ITALIC, "italic"),
        (CODE, "font-mono"),
        (STRIKE, "line-through"),
        (UNDERLINE, "underline"),
        (QUIET, colors.faint),
    ];
    let one = |(range, style): &(Range<usize>, u8)| {
        let names = names.iter().filter(|(s, _)| s & style != 0);
        let names: Vec<_> = names.map(|(_, name)| *name).collect();
        format!("{}-{} {}", range.start, range.end, names.join(" "))
    };
    let links = rich
        .links
        .iter()
        .map(|(r, _)| format!("{}-{} {}", r.start, r.end, colors.link));
    rich.spans
        .iter()
        .map(one)
        .chain(links)
        .collect::<Vec<_>>()
        .join(", ")
}

fn picture(
    id: &str,
    (key, alt): (&str, &str),
    (style, writing): (&Style, Writing),
    pictures: &mut Pictures,
    page: &mut Page,
) {
    let class = format!("text-sm text-center max-inline-full {}", style.colors.faint);
    let (prop, size) = match pictures.get(key) {
        // What is this small only counts who reads it.
        State::Ready {
            size: (0..=3, 0..=3),
            ..
        }
        | State::Loading => {
            return page.view(id, "w-px h-px shrink-0", |_| ());
        }
        State::Ready { prop, size } => (prop, size),
        State::Missing if alt.is_empty() => return page.view(id, "w-px h-px shrink-0", |_| ()),
        State::Missing => return page.text(id, alt, &class),
        State::Blocked => {
            let around = format!(
                "inline-full p-4 rounded-card flex-row justify-center {}",
                style.colors.card
            );
            return page.view(id, &around, |page| {
                let what = if alt.is_empty() {
                    tr!("Image not loaded")
                } else {
                    alt
                };
                page.text(&format!("{id}-blocked"), what, &class);
            });
        }
    };
    // Pictures aren't turned, but what is a width for the text is a height for them.
    let (width, height) = writing.exchanged(fit(writing.exchanged(size), style));
    let mut props: Vec<Prop> = vec![
        val("class", "shrink-0 rounded"),
        val("width", width.to_string()),
        val("height", height.to_string()),
    ];
    props.extend((!alt.is_empty()).then(|| val("aria-label", alt)));
    props.push(prop);
    page.put("view", id, &props);
}

/// Where a cover is on its page: all of that, if it has nearly the same shape. Titles often go up to the edge, so only a bit is cut off,
/// and the rest of the difference is stretched, which nobody notices. With another shape, one sees the cover as it is.
fn filling((width, height): (u32, u32), space: (f64, f64)) -> (f64, f64, f64, f64) {
    /// How different both may be, and how much of that is cut off
    const MOST: f64 = 0.14;
    const CUT: f64 = 0.04;
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let (x, y) = (space.0 / w, space.1 / h);
    let times = x.min(y);
    let (w, h) = match times / x.max(y) >= 1.0 - MOST {
        true => {
            let larger = x.max(y).min(times / (1.0 - CUT));
            ((w * larger).max(space.0), (h * larger).max(space.1))
        }
        false => (w * times, h * times),
    };
    ((space.0 - w) / 2.0, (space.1 - h) / 2.0, w, h)
}

/// How large a picture is shown: never larger than it is, than the column or than a page
fn fit((width, height): (u32, u32), style: &Style) -> (u32, u32) {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let share = (style.width / w).min(style.height / h).clamp(0.0, 1.0);
    (((w * share) as u32).max(1), ((h * share) as u32).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> Style {
        Style {
            size: 20.0,
            leading: 1.5,
            family: String::new(),
            is_justified: false,
            colors: Colors::find(""),
            width: 400.0,
            height: 300.0,
        }
    }

    /// Texts with so many lines each, of 30 pixels, and 10 characters in each line
    fn paper(lines: &[usize]) -> Paper {
        let mut paper = Paper::new("x");
        let blocks = lines
            .iter()
            .map(|n| Block::plain(Kind::Text, &"abcdefghi ".repeat(*n)));
        paper.set(blocks.collect());
        for (i, n) in lines.iter().enumerate() {
            assert!(paper.measured(&format!("reader:x-in-1-{i}"), 30.0 * *n as f64));
        }
        assert!(paper.settle(&style()) && !paper.settle(&style()));
        paper
    }

    #[test]
    fn covers_fill_their_page() {
        // A bit is cut off at the sides, and the rest is stretched.
        let (left, top, width, height) = filling((300, 400), (200.0, 300.0));
        assert!((width - 208.33).abs() < 0.01 && (left + 4.17).abs() < 0.01);
        assert_eq!((top, height), (0.0, 300.0));
        // Nothing is stretched if that is enough.
        let (_, top, width, height) = filling((200, 308), (200.0, 300.0));
        assert!((width, height) == (200.0, 308.0) && top == -4.0);
        // That would be too much here.
        assert_eq!(
            filling((400, 400), (200.0, 300.0)),
            (0.0, 50.0, 200.0, 200.0)
        );
    }

    #[test]
    fn pages_end_between_lines() {
        let paper = paper(&[2, 5]);
        let layout = paper.layout().unwrap();
        // 16 pixels are between them.
        assert_eq!(layout.height, 226.0);
        assert_eq!(layout.pages(150.0), [(0.0, 136.0), (136.0, 226.0)]);
        assert_eq!(layout.pages(1000.0), [(0.0, 226.0)]);
        // The first line of the second one isn't left alone at the end.
        assert_eq!(
            layout.pages(110.0),
            [(0.0, 60.0), (76.0, 166.0), (166.0, 226.0)]
        );
        // Even if nothing fits, it goes on.
        assert!(layout.pages(0.0).len() < 10);
    }

    #[test]
    fn headings_stay_with_their_text() {
        let mut paper = paper(&[2, 1, 3]);
        paper.blocks[1].kind = Kind::Heading(4);
        paper.restyle();
        assert!(paper.settle(&style()));
        let pages = paper.layout().unwrap().pages(130.0);
        assert_eq!(pages[0], (0.0, 60.0));
    }

    #[test]
    fn places_stay() {
        let paper = paper(&[2, 5]);
        let layout = paper.layout().unwrap();
        for (y, spot) in [
            (0.0, (0, 0)),
            (31.0, (0, 10)),
            (60.0, (1, 0)),
            (107.0, (1, 10)),
            (999.0, (1, 40)),
        ] {
            let found = layout.spot_at(y);
            assert_eq!(found, Spot::new(spot.0, spot.1), "{y}");
            assert_eq!(layout.spot_at(layout.y_of(found)), found);
        }
        assert_eq!(layout.y_of(Spot::new(1, 25)), 136.0);
        assert_eq!(layout.y_of(Spot::new(9, 0)), 0.0);
    }

    #[test]
    fn selecting() {
        let mut paper = paper(&[1, 1]);
        assert_eq!(paper.hit("reader:x-text-1-1", 3), Some(Spot::new(1, 3)));
        assert_eq!(paper.hit("reader:x-text-0-1", 3), None);
        paper.selection = Some((Spot::new(1, 3), Spot::new(0, 7)));
        assert_eq!(paper.selected_text(), "hi \nabc");
        assert_eq!(paper.marks(0, &[]), "");
        paper.select_word(Spot::new(1, 4));
        assert_eq!(paper.selected_text(), "abcdefghi");
        let found = find(&paper.blocks, "GHI", 10);
        assert_eq!(
            found,
            [
                (Spot::new(0, 6), Spot::new(0, 9)),
                (Spot::new(1, 6), Spot::new(1, 9))
            ]
        );
        assert!(find(&paper.blocks, "  ", 10).is_empty());
    }

    #[test]
    fn sizes_of_pictures() {
        assert_eq!(fit((800, 400), &style()), (400, 200));
        assert_eq!(fit((100, 600), &style()), (50, 300));
        assert_eq!(fit((10, 10), &style()), (10, 10));
    }
}
