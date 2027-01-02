//! What is in a text field, and where everyone is in it.
//!
//! Several seats can edit the same field at once, each with a selection and history of
//! its own. Positions are byte offsets, always between characters as people
//! see them (grapheme clusters).

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use byo_kit::diff;

use crate::form::Form;
use crate::html::{self, Pasted};
use crate::rich::{self, Block, Look, Run, Runs, Walk, clean_link};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// How many edits can be undone, by all seats together.
const MAX_HISTORY: usize = 1000;

/// If more than that is different, a text is replaced as a whole.
const MOST_EDITS: usize = 200;

/// What a part of unfinished text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    /// As it was typed.
    Raw,
    /// Turned into something else, which can still change.
    Converted,
    /// What the keys that choose something else are about.
    Active,
    /// An accent that waits for its letter.
    Dead,
    /// Not typed, but offered.
    Suggestion,
}

impl SpanKind {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "raw" => Self::Raw,
            "converted" => Self::Converted,
            "active" => Self::Active,
            "dead" => Self::Dead,
            "suggestion" => Self::Suggestion,
            _ => return None,
        })
    }
}

/// Parse a `spans` prop, like `0-2 converted, 2-5 active`. What isn't understood
/// is left out.
pub fn parse_spans(spans: &str) -> Vec<(Range<usize>, SpanKind)> {
    let parse = |span: &str| {
        let (range, kind) = span.trim().split_once(char::is_whitespace)?;
        let (start, end) = range.split_once('-')?;
        let range = start.parse().ok()?..end.parse().ok()?;
        Some((range, SpanKind::from_name(kind.trim())?))
    };
    spans.split(',').filter_map(parse).collect()
}

/// Unfinished text of an input method. It isn't part of the content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composition {
    pub text: String,
    /// In characters, like the spans.
    pub cursor: usize,
    /// What the parts of it are. The rest is raw.
    pub spans: Vec<(Range<usize>, SpanKind)>,
}

/// Where a seat is.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Where it began. The same as `head` if nothing is selected.
    pub anchor: usize,
    /// Where the caret is.
    pub head: usize,
    pub composition: Option<Composition>,
}

impl Selection {
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// How far to go
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Character,
    Word,
    /// To the start or end of what is in one line on the screen. Only the compositor knows where those
    /// are if the text can wrap.
    Line,
    /// Up or down
    Row,
    Page,
    /// To the start or end of what is between two line breaks
    Paragraph,
    /// The same, but on to the next one from there
    Block,
    /// To the start or end of everything.
    All,
}

impl Step {
    /// Whether it depends on where lines wrap
    pub fn needs_layout(self) -> bool {
        matches!(self, Self::Line | Self::Row | Self::Page)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Typed, or typed again.
    Do,
    Undo,
}

/// An edit that happened.
#[derive(Debug, Clone)]
struct Edit {
    seat: String,
    at: usize,
    removed: String,
    inserted: String,
    /// How these looked
    removed_runs: Vec<Run>,
    inserted_runs: Vec<Run>,
    /// What kind of paragraph it was, and is. Nothing else has changed then.
    block: Option<(Block, Block)>,
    kind: Kind,
    /// Another one has reverted it, or never will.
    reverted: bool,
    id: u64,
    /// The one that it has reverted.
    reverts: Option<u64>,
    /// Those with the same number are undone together.
    group: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Editor {
    text: String,
    /// It can have line breaks.
    pub is_multiline: bool,
    /// The number of what seats are doing at the moment, if all of that is to be undone together
    groups: BTreeMap<String, u64>,
    pub seats: BTreeMap<String, Selection>,
    history: Vec<Edit>,
    next_id: u64,
    /// It can have styles.
    pub is_rich: bool,
    /// One can only select and copy.
    pub is_read_only: bool,
    /// What the text has to look like, if it can't be anything
    pub form: Option<Rc<Form>>,
    /// What a line break becomes in one line, if that isn't a space
    pub line_break: Option<char>,
    runs: Runs,
    /// How what each seat types will look, and where, if that isn't as what is before it
    pending: BTreeMap<String, (usize, Look)>,
}

impl Editor {
    pub fn new(text: &str, is_multiline: bool) -> Self {
        let text = clean(text, is_multiline);
        Self {
            runs: Runs::plain(text.len()),
            text,
            is_multiline,
            ..Self::default()
        }
    }

    /// What a seat does until [`Self::end_group`] is undone together.
    pub fn begin_group(&mut self, seat: &str) {
        let id = self.next_id;
        self.next_id += 1;
        self.groups.entry(seat.to_owned()).or_insert(id);
    }

    pub fn end_group(&mut self, seat: &str) {
        self.groups.remove(seat);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replace everything, on behalf of the app.
    pub fn set_text(&mut self, text: &str) {
        self.text = clean(text, self.is_multiline);
        self.runs = Runs::plain(self.text.len());
        self.history.clear();
        let Self { text, seats, .. } = self;
        for selection in seats.values_mut() {
            selection.anchor = boundary(text, selection.anchor);
            selection.head = boundary(text, selection.head);
        }
    }

    /// The same, with styles. See [`Self::styles`].
    pub fn set_rich_text(&mut self, text: &str, spans: &str, paragraphs: &str) {
        self.set_text(text);
        if self.is_rich {
            self.runs = Runs::parse(&self.text, spans, paragraphs);
        }
    }

    /// `spans` and `paragraphs`, as apps get them
    pub fn styles(&self) -> (String, String) {
        self.runs.to_props(&self.text)
    }

    /// All that there is, to see whether it has changed
    pub fn snapshot(&self) -> String {
        if !self.is_rich {
            return self.text.clone();
        }
        let (spans, paragraphs) = self.styles();
        format!("{}\0{spans}\0{paragraphs}", self.text)
    }

    /// The selection of a seat, which is at the end if it is new.
    pub fn seat(&mut self, seat: &str) -> &mut Selection {
        let end = self.text.len();
        self.seats
            .entry(seat.to_owned())
            .or_insert_with(|| Selection {
                anchor: end,
                head: end,
                composition: None,
            })
    }

    /// The position after `count` characters (not graphemes) from `start`.
    pub fn after(&self, start: usize, count: usize) -> usize {
        let rest = &self.text[start..];
        let index = rest
            .char_indices()
            .nth(count)
            .map_or(rest.len(), |(i, _)| i);
        boundary(&self.text, start + index)
    }

    /// The position `count` characters before `end`.
    fn before(&self, end: usize, count: usize) -> usize {
        let mut indices = self.text[..end].char_indices().rev().map(|(i, _)| i);
        match count {
            0 => end,
            _ => indices.nth(count - 1).unwrap_or(0),
        }
    }

    // -- moving ---------------------------------------------------------------

    /// Where the paragraph that a position is in starts and ends
    pub fn paragraph(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |i| at + i);
        start..end
    }

    pub fn step(&self, from: usize, step: Step, forwards: bool) -> usize {
        let text = &self.text;
        let paragraph = self.paragraph(from);
        let mut cursor = GraphemeCursor::new(from, text.len(), true);
        match (step, forwards) {
            (Step::All, true) => text.len(),
            (Step::All, false) => 0,
            (Step::Line | Step::Paragraph | Step::Row | Step::Page, true) => paragraph.end,
            (Step::Line | Step::Paragraph | Step::Row | Step::Page, false) => paragraph.start,
            (Step::Block, true) if paragraph.end > from => paragraph.end,
            (Step::Block, true) if from == text.len() => from,
            (Step::Block, true) => self.paragraph(from + 1).end,
            (Step::Block, false) if paragraph.start < from => paragraph.start,
            (Step::Block, false) => self.paragraph(from.saturating_sub(1)).start,
            (Step::Character, true) => cursor
                .next_boundary(text, 0)
                .ok()
                .flatten()
                .unwrap_or(text.len()),
            (Step::Character, false) => cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0),
            (Step::Word, true) => text[from..]
                .unicode_word_indices()
                .next()
                .map_or(text.len(), |(i, word)| from + i + word.len()),
            (Step::Word, false) => text[..from]
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
        }
    }

    pub fn move_caret(&mut self, seat: &str, step: Step, forwards: bool, extend: bool) {
        let selection = self.seat(seat).clone();
        let range = selection.range();
        let head = match (forwards, step) {
            // The selection collapses to where one is going.
            (false, Step::Character) if !extend && !range.is_empty() => range.start,
            (true, Step::Character) if !extend && !range.is_empty() => range.end,
            _ => self.step(selection.head, step, forwards),
        };
        self.put_caret(seat, head, extend);
    }

    pub fn put_caret(&mut self, seat: &str, position: usize, extend: bool) {
        let position = boundary(&self.text, position);
        let selection = self.seat(seat);
        selection.head = position;
        if !extend {
            selection.anchor = position;
        }
    }

    pub fn select_all(&mut self, seat: &str) {
        self.put_caret(seat, 0, false);
        self.put_caret(seat, self.text.len(), true);
    }

    /// Select all between two line breaks, and the second.
    pub fn select_paragraph(&mut self, seat: &str, position: usize) {
        let range = self.paragraph(position);
        self.put_caret(seat, range.start, false);
        self.put_caret(seat, (range.end + 1).min(self.text.len()), true);
    }

    /// Select the word at a position, or what is between words.
    pub fn select_word(&mut self, seat: &str, position: usize) {
        let mut words = self.text.split_word_bound_indices();
        let word = words.rfind(|(i, _)| *i <= position);
        if let Some((start, word)) = word {
            let end = start + word.len();
            self.put_caret(seat, start, false);
            self.put_caret(seat, end, true);
        }
    }

    /// What each more tap of a finger selects: the word, the sentence, the paragraph and then everything, without those that
    /// aren't more than the one before.
    pub fn units_at(&self, position: usize) -> Vec<Range<usize>> {
        let paragraph = self.paragraph(position);
        let line = &self.text[paragraph.clone()];
        let here = position - paragraph.start;
        let at = |(start, part): (usize, &str)| {
            let part = part.trim_end_matches(['\r', '\n', ' ', '\u{3000}']);
            paragraph.start + start..paragraph.start + start + part.len()
        };
        let sentence = line.split_sentence_bound_indices();
        let sentence = sentence.take_while(|(i, _)| *i <= here).last().map(at);
        let all = [
            self.word_at(position),
            sentence,
            Some(paragraph.clone()),
            Some(0..self.text.len()),
        ];
        let mut units: Vec<Range<usize>> = Vec::new();
        for unit in all.into_iter().flatten().filter(|u| !u.is_empty()) {
            let is_more = |last: &Range<usize>| {
                unit.start <= last.start && unit.end >= last.end && unit != *last
            };
            if units.last().is_none_or(is_more) {
                units.push(unit);
            }
        }
        units
    }

    /// The word that a finger is on, or next to. There may only be space.
    pub fn word_at(&self, position: usize) -> Option<Range<usize>> {
        let paragraph = self.paragraph(position);
        let words = self.text[paragraph.clone()].split_word_bound_indices();
        let words = words.map(|(i, word)| {
            let start = paragraph.start + i;
            (start..start + word.len(), word)
        });
        let words = words.filter(|(range, word)| {
            (range.start..=range.end).contains(&position) && !word.trim().is_empty()
        });
        // Between a word and a comma, it is the word.
        let is_word = |word: &str| word.contains(char::is_alphanumeric);
        words
            .max_by_key(|(range, word)| (is_word(word), range.start))
            .map(|(range, _)| range)
    }

    /// Select that, with the caret at its end.
    pub fn select(&mut self, seat: &str, range: Range<usize>) {
        self.put_caret(seat, range.start, false);
        self.put_caret(seat, range.end, true);
    }

    // -- editing --------------------------------------------------------------

    /// Change the text, and move all selections along. Returns how it looked.
    fn replace(&mut self, range: Range<usize>, inserted: &str, runs: &[Run]) -> Vec<Run> {
        let old = self.runs.replace(range.clone(), runs);
        if self.text[range.clone()] == *inserted {
            return old;
        }
        self.text.replace_range(range.clone(), inserted);
        let moved = |position: usize| {
            if position <= range.start {
                position
            } else if position >= range.end {
                position - range.len() + inserted.len()
            } else {
                range.start
            }
        };
        let Self { text, seats, .. } = self;
        for selection in seats.values_mut() {
            // What is around it may have become one character.
            selection.anchor = boundary(text, moved(selection.anchor));
            selection.head = boundary(text, moved(selection.head));
        }
        old
    }

    // -- styles ---------------------------------------------------------------

    /// How the text in a range looks, with line breaks as parts of their own
    fn parts(&self, range: Range<usize>) -> Vec<(Range<usize>, Look)> {
        let mut parts = Vec::new();
        for (part, look) in self.runs.within(range) {
            let mut at = part.start;
            for line in self.text[part].split_inclusive('\n') {
                let letters = at + line.trim_end_matches('\n').len();
                let end = at + line.len();
                let new = [at..letters, letters..end].into_iter();
                parts.extend(new.filter(|p| !p.is_empty()).map(|p| (p, look.clone())));
                at = end;
            }
        }
        parts
    }

    fn is_line_break(&self, at: usize) -> bool {
        self.text.as_bytes()[at] == b'\n'
    }

    /// How letters look that a seat types now
    pub fn look(&self, seat: &str) -> Look {
        let range = self.seats.get(seat).map_or(0..0, Selection::range);
        if !range.is_empty() {
            // What all of them have
            let all = self.parts(range).into_iter();
            let letters = all.filter(|(part, _)| !self.is_line_break(part.start));
            let mut all = letters.map(|(_, look)| look);
            let first = all.next().unwrap_or_default();
            return all.fold(first, |a, b| Look {
                styles: a.styles & b.styles,
                link: a.link.filter(|l| b.link.as_ref() == Some(l)),
                block: Block::Plain,
            });
        }
        let pending = self.pending.get(seat).filter(|(at, _)| *at == range.start);
        match pending {
            Some((_, look)) => look.clone(),
            None => self.look_after(range.start),
        }
    }

    /// How something looks that is inserted at a position: as what is before it, or at the start of a
    /// paragraph, as what is after it
    fn look_after(&self, at: usize) -> Look {
        let line = self.paragraph(at);
        if line.is_empty() {
            return Look::default();
        }
        let before = at.checked_sub(1).filter(|_| at > line.start);
        let before = self.runs.at(before.unwrap_or(at)).clone();
        // One can write after a link.
        let after = self.runs.at(at);
        Look {
            link: before.link.filter(|l| after.link.as_ref() == Some(l)),
            block: Block::Plain,
            ..before
        }
    }

    /// The kind of paragraph that a position is in
    pub fn block(&self, at: usize) -> Block {
        self.runs.at(self.paragraph(at).end).block
    }

    /// How all of it looks, from its start to its end
    pub fn looks(&self) -> Walk<'_> {
        self.runs.walk()
    }

    pub fn to_html(&self, range: Range<usize>) -> String {
        html::write(&self.text, &self.runs, range)
    }

    /// Change how what is selected looks, or else what is typed next.
    fn restyle(&mut self, seat: &str, change: impl Fn(&mut Look)) {
        if !self.is_rich || self.is_read_only {
            return;
        }
        let range = self.seat(seat).range();
        if range.is_empty() {
            let mut look = self.look(seat);
            change(&mut look);
            self.pending.insert(seat.to_owned(), (range.start, look));
            return;
        }
        let new = self.parts(range.clone()).into_iter();
        let new = new.map(|(part, mut look)| {
            if !self.is_line_break(part.start) {
                change(&mut look);
            }
            (part.len(), look)
        });
        let mut new: Vec<Run> = new.collect();
        rich::merge(&mut new);
        let old = self.runs.replace(range.clone(), &new);
        if old == new {
            return;
        }
        self.forget_undone(seat);
        let text = self.text[range.clone()].to_owned();
        self.record(Edit {
            removed_runs: old,
            inserted_runs: new,
            ..self.new_edit(seat, range.start, text.clone(), text)
        });
    }

    /// Turn a style on, or off if everything has it already.
    pub fn toggle(&mut self, seat: &str, style: u8) {
        let is_on = self.look(seat).styles & style == style;
        self.restyle(seat, |look| match is_on {
            true => look.styles &= !style,
            false => look.styles |= style,
        });
    }

    /// Without an address, it isn't one any more.
    pub fn set_link(&mut self, seat: &str, link: &str) {
        let link = clean_link(link);
        self.restyle(seat, |look| look.link.clone_from(&link));
    }

    /// Turn the paragraphs into something, or back if they are that already.
    pub fn set_block(&mut self, seat: &str, block: Block) {
        if !self.is_rich {
            return;
        }
        let range = self.seat(seat).range();
        // The last one isn't meant if only its line break is selected.
        let last = match range.is_empty() {
            true => range.end,
            false => self
                .step(range.end, Step::Character, false)
                .max(range.start),
        };
        let mut ends = vec![self.paragraph(range.start).end];
        while ends.last().is_some_and(|e| *e < last) {
            ends.push(self.paragraph(ends[ends.len() - 1] + 1).end);
        }
        let is_all = ends.iter().all(|e| self.runs.at(*e).block == block);
        let block = if is_all { Block::Plain } else { block };
        self.grouped(seat, |e| {
            for end in ends {
                e.change_block(seat, end, block);
            }
        });
    }

    /// `at` is somewhere in the paragraph.
    pub fn change_block(&mut self, seat: &str, at: usize, block: Block) {
        let old = self.block(at);
        if old == block || !self.is_rich || self.is_read_only {
            return;
        }
        self.runs.set_block(self.paragraph(at).end, block);
        self.forget_undone(seat);
        self.record(Edit {
            block: Some((old, block)),
            ..self.new_edit(seat, at, String::new(), String::new())
        });
    }

    /// Do something that is undone at once.
    fn grouped(&mut self, seat: &str, act: impl FnOnce(&mut Self)) {
        let is_first = !self.groups.contains_key(seat);
        self.begin_group(seat);
        act(self);
        if is_first {
            self.end_group(seat);
        }
    }

    /// A line break that someone has typed. Lists go on, until there is nothing in the last item.
    pub fn insert_break(&mut self, seat: &str) {
        let range = self.seat(seat).range();
        let line = self.paragraph(range.start);
        let block = self.block(range.start);
        if range.is_empty() && line.is_empty() && block != Block::Plain {
            return self.change_block(seat, range.start, Block::Plain);
        }
        self.insert(seat, "\n", 0, 0);
    }

    /// Turn what was typed at the start of a paragraph into what that means in Markdown.
    pub fn expand_typed(&mut self, seat: &str) {
        let head = self.seat(seat).head;
        let start = self.paragraph(head).start;
        let typed = self.text[start..head].strip_suffix(' ');
        let block = typed.and_then(Block::from_typed);
        let block = block.filter(|_| self.is_rich && self.block(head) == Block::Plain);
        if let Some(block) = block {
            // Undoing this brings back what was typed.
            self.grouped(seat, |e| {
                e.edit(seat, start..head, "");
                e.change_block(seat, start, block);
            });
        }
    }

    pub fn paste(&mut self, seat: &str, pasted: &Pasted) {
        let text = clean(&pasted.text, self.is_multiline);
        if !self.is_rich || text != pasted.text {
            return self.insert(seat, &pasted.text, 0, 0);
        }
        self.seat(seat).composition = None;
        let range = self.seat(seat).range();
        let is_alone = self.paragraph(range.start).start == range.start
            && self.paragraph(range.end).end == range.end;
        self.grouped(seat, |e| {
            e.edit_with(seat, range, &text, &pasted.runs);
            if is_alone {
                let head = e.seat(seat).head;
                e.change_block(seat, head, pasted.block);
            }
        });
    }

    /// Bytes for ranges of characters. Those that aren't in order, or end after the text, are left out.
    pub fn places(&self, ranges: &str) -> Vec<Range<usize>> {
        let mut chars = self.text.char_indices().map(|(i, _)| i);
        let mut count = 0;
        // Goes on from where the last one was.
        let mut place = |to: usize| {
            let at = chars.nth(to.checked_sub(count)?);
            count = to + 1;
            Some(at.unwrap_or(self.text.len()))
        };
        let mut all = Vec::new();
        let mut end = None;
        for range in ranges.split(',') {
            let Some((from, to)) = range.trim().split_once('-') else {
                continue;
            };
            let (Ok(from), Ok(to)) = (from.parse::<usize>(), to.parse::<usize>()) else {
                continue;
            };
            if from >= to || end.is_some_and(|(e, _)| from < e) {
                continue;
            }
            let start = match end {
                Some((last, at)) if last == from => Some(at),
                _ => place(from),
            };
            let (Some(start), Some(stop)) = (start, place(to)) else {
                continue;
            };
            end = Some((to, stop));
            if start < stop {
                all.push(start..stop);
            }
        }
        all
    }

    /// Put the same text in place of each of several ranges, which come one after the other. It is undone
    /// at once.
    pub fn replace_all(&mut self, seat: &str, ranges: &[Range<usize>], inserted: &str) {
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
            return;
        };
        let whole = first.start..last.end;
        let inserted = clean(inserted, false);
        let mut text = String::new();
        let mut runs = Vec::new();
        let mut at = whole.start;
        for range in ranges {
            text.push_str(&self.text[at..range.start]);
            let between = self.runs.within(at..range.start).into_iter();
            runs.extend(between.map(|(part, look)| (part.len(), look)));
            text.push_str(&inserted);
            let mut look = self.runs.at(range.start).clone();
            look.block = Block::Plain;
            runs.push((inserted.len(), look));
            at = range.end;
        }
        self.edit_with(seat, whole, &text, &runs);
    }

    /// Do something that isn't undone together with what was typed around it.
    fn apart(&mut self, seat: &str, act: impl FnOnce(&mut Self)) {
        let had_group = self.groups.remove(seat).is_some();
        self.grouped(seat, act);
        if had_group {
            self.begin_group(seat);
        }
    }

    /// Put another version of a text in its place, which is selected then. Only what is different is changed, so
    /// that the rest keeps its styles.
    pub fn rewrite(&mut self, seat: &str, range: Range<usize>, new: &str) {
        let new = clean(new, self.is_multiline);
        let old = self.text[range.clone()].to_owned();
        let edits = match self.is_rich {
            true => diff::edits(&old, &new),
            false => vec![(0..old.chars().count(), new.clone())],
        };
        let edits = match edits.len() > MOST_EDITS {
            true => vec![(0..old.chars().count(), new.clone())],
            false => edits,
        };
        let place = |at: usize| old.char_indices().nth(at).map_or(old.len(), |(i, _)| i);
        self.apart(seat, |e| {
            // From the end, so that those before stay where they are
            for (chars, text) in edits.iter().rev() {
                let bytes = range.start + place(chars.start)..range.start + place(chars.end);
                e.edit(seat, bytes, text);
            }
        });
        self.put_caret(seat, range.start, false);
        self.put_caret(seat, range.start + new.len(), true);
    }

    /// Put a text into paragraphs of its own after the one that this ends in, and select it.
    pub fn insert_below(&mut self, seat: &str, range: Range<usize>, new: &str) {
        let new = clean(new, self.is_multiline);
        let ends_line = self.text[range.clone()].ends_with('\n');
        let (at, text) = match ends_line {
            true => (range.end, format!("{new}\n")),
            false => (self.paragraph(range.end).end, format!("\n{new}")),
        };
        let start = at + usize::from(!ends_line);
        self.apart(seat, |e| e.edit(seat, at..at, &text));
        self.put_caret(seat, start, false);
        self.put_caret(seat, start + new.len(), true);
    }

    /// Put a text that has the right form in the place of all, such as once someone is done with it.
    pub fn settle(&mut self, seat: &str, new: &str) {
        let old = &self.text;
        if old == new || self.is_read_only {
            return;
        }
        // Only what is different, so that it can be undone together with what was typed
        let same = old.char_indices().zip(new.chars());
        let same = same.take_while(|((_, a), b)| a == b);
        let start = same.map(|((i, a), _)| i + a.len_utf8()).last().unwrap_or(0);
        let (rest, new_rest) = (&old[start..], &new[start..]);
        let same = rest.chars().rev().zip(new_rest.chars().rev());
        let same = same.take_while(|(a, b)| a == b);
        let end: usize = same.map(|(a, _)| a.len_utf8()).sum();
        let range = start..old.len() - end;
        let inserted = new[start..new.len() - end].to_owned();
        let runs = [(inserted.len(), Look::default())];
        self.edit_with(seat, range, &inserted, &runs);
    }

    pub fn edit(&mut self, seat: &str, range: Range<usize>, inserted: &str) {
        if let Some(form) = self.form.clone() {
            let inserted = clean(inserted, false);
            if range.is_empty() && inserted.is_empty() {
                return;
            }
            // What can't be there isn't taken at all.
            if let Some(shaped) = form.edit(&self.text, range, &inserted) {
                self.settle(seat, &shaped.text);
                self.put_caret(seat, shaped.caret, false);
            }
            return;
        }
        let broken = self.line_break.filter(|_| inserted.contains('\n'));
        let broken = broken.map(|c| inserted.replace('\n', &c.to_string()));
        let inserted = broken.as_deref().unwrap_or(inserted);
        let one_line = (!self.is_multiline).then(|| clean(inserted, false));
        let inserted = one_line.as_deref().unwrap_or(inserted);
        let mut look = Look::default();
        if self.is_rich {
            let pending = self.pending.get(seat).filter(|(at, _)| *at == range.start);
            look = match pending {
                Some((_, look)) => look.clone(),
                None if range.is_empty() => self.look_after(range.start),
                None => self.runs.at(range.start).clone(),
            };
            look.block = Block::Plain;
        }
        // Each line break is for the kind of paragraph that it ends. Nothing goes on being a heading.
        let block = self.block(range.start);
        let next = match block {
            Block::Heading(_) => Block::Plain,
            _ => block,
        };
        let break_of = |block| {
            let look = Look::default();
            (1, Look { block, ..look })
        };
        let mut runs = Vec::new();
        for (i, line) in inserted.split('\n').enumerate() {
            match i {
                0 => {}
                1 => runs.push(break_of(block)),
                _ => runs.push(break_of(next)),
            }
            runs.push((line.len(), look.clone()));
        }
        let is_end = range.end == self.paragraph(range.end).end;
        if next != block && runs.len() > 1 && is_end {
            return self.grouped(seat, |e| {
                e.edit_with(seat, range, inserted, &runs);
                let head = e.seat(seat).head;
                e.change_block(seat, head, next);
            });
        }
        self.edit_with(seat, range, inserted, &runs);
    }

    fn edit_with(&mut self, seat: &str, range: Range<usize>, inserted: &str, runs: &[Run]) {
        // A paragraph that gets more from the next one stays what it is.
        let line = self.paragraph(range.start);
        let block = self.runs.at(line.end).block;
        let is_joined =
            range.start > line.start && range.end > line.end && !inserted.contains('\n');
        if self.is_rich && is_joined && self.block(range.end) != block {
            return self.grouped(seat, |e| {
                e.edit_alone(seat, range.clone(), inserted, runs);
                e.change_block(seat, range.start, block);
            });
        }
        self.edit_alone(seat, range, inserted, runs);
    }

    fn new_edit(&self, seat: &str, at: usize, removed: String, inserted: String) -> Edit {
        Edit {
            seat: seat.to_owned(),
            at,
            removed,
            inserted,
            removed_runs: Vec::new(),
            inserted_runs: Vec::new(),
            block: None,
            kind: Kind::Do,
            reverted: false,
            id: 0,
            reverts: None,
            group: self.groups.get(seat).copied(),
        }
    }

    /// There is nothing to redo any more.
    fn forget_undone(&mut self, seat: &str) {
        for edit in &mut self.history {
            if edit.seat == seat && edit.kind == Kind::Undo {
                edit.reverted = true;
            }
        }
    }

    fn edit_alone(&mut self, seat: &str, range: Range<usize>, inserted: &str, runs: &[Run]) {
        if range.is_empty() && inserted.is_empty() || self.is_read_only {
            return;
        }
        let removed = self.text[range.clone()].to_owned();
        let old = self.replace(range.clone(), inserted, runs);
        self.pending.remove(seat);
        self.put_caret(seat, range.start + inserted.len(), false);

        self.forget_undone(seat);
        let group = self.groups.get(seat).copied();
        // Undo words, not letters.
        if let Some(last) = self.history.last_mut()
            && last.group == group
            && last.seat == seat
            && last.kind == Kind::Do
            && !last.reverted
            // Something that was redone has to stay as long as what it stands for.
            && last.reverts.is_none()
            && removed.is_empty()
            && last.at + last.inserted.len() == range.start
            && !last.inserted.is_empty()
            // That was only about how it looks.
            && last.removed != last.inserted
            && !inserted.starts_with(char::is_whitespace)
        {
            last.inserted.push_str(inserted);
            last.inserted_runs.extend(runs.iter().cloned());
            return;
        }
        self.record(Edit {
            removed_runs: old,
            inserted_runs: runs.to_vec(),
            ..self.new_edit(seat, range.start, removed, inserted.to_owned())
        });
    }

    fn record(&mut self, mut edit: Edit) {
        edit.id = self.next_id;
        self.next_id += 1;
        if self.history.len() == MAX_HISTORY {
            self.history.remove(0);
        }
        self.history.push(edit);
    }

    /// Insert text in place of the selection, and as many characters around it.
    pub fn insert(&mut self, seat: &str, text: &str, before: usize, after: usize) {
        self.seat(seat).composition = None;
        let range = self.seat(seat).range();
        let range = self.before(range.start, before)..self.after(range.end, after);
        let text = match self.line_break {
            // `edit` needs the line breaks.
            Some(_) => text.to_owned(),
            None => clean(text, self.is_multiline),
        };
        self.edit(seat, range, &text);
    }

    /// Delete the selection, or else one step.
    #[cfg(test)]
    pub fn delete(&mut self, seat: &str, step: Step, forwards: bool) {
        let selection = self.seat(seat).clone();
        let mut range = selection.range();
        if range.is_empty() {
            let other = self.step(selection.head, step, forwards);
            range = selection.head.min(other)..selection.head.max(other);
        }
        self.edit(seat, range, "");
    }

    pub fn undo(&mut self, seat: &str) {
        self.revert_group(seat, Kind::Do);
    }

    pub fn redo(&mut self, seat: &str) {
        self.revert_group(seat, Kind::Undo);
    }

    /// Whether there is something that the seat has done, and something that it has undone. Others
    /// may still have changed the same text since.
    pub fn history(&self, seat: &str) -> (bool, bool) {
        let has = |kind| {
            let mut edits = self.history.iter();
            edits.any(|e| e.kind == kind && !e.reverted && e.seat == seat)
        };
        (has(Kind::Do), has(Kind::Undo))
    }

    fn last_group(&self, seat: &str, kind: Kind) -> Option<u64> {
        let mut edits = self.history.iter().rev();
        let last = edits.find(|e| e.seat == seat && e.kind == kind && !e.reverted);
        last?.group
    }

    fn revert_group(&mut self, seat: &str, kind: Kind) {
        if self.is_read_only {
            return;
        }
        let group = self.last_group(seat, kind);
        while self.revert(seat, kind) && group.is_some() && self.last_group(seat, kind) == group {}
    }

    /// Revert the seat's last edit of a kind. Those of others stay, unless they have
    /// changed the same text, in which case this does nothing. Returns whether it did.
    fn revert(&mut self, seat: &str, kind: Kind) -> bool {
        let mut edits = self.history.iter().enumerate().rev();
        let last = edits.find(|(_, e)| e.seat == seat && e.kind == kind && !e.reverted);
        let Some((index, edit)) = last else {
            return false;
        };
        let edit = edit.clone();

        let mut at = edit.at;
        let after = &self.history[index + 1..];
        // An edit that was reverted since hasn't moved anything, and neither has what reverted it. If that was
        // reverted as well, the first one counts again.
        let mut void = HashSet::new();
        for later in after.iter().rev().filter(|e| e.reverts.is_some()) {
            let reverted = after.iter().find(|e| Some(e.id) == later.reverts);
            if let Some(reverted) = reverted.filter(|_| !void.contains(&later.id)) {
                void.extend([later.id, reverted.id]);
            }
        }
        for later in after {
            if void.contains(&later.id) {
                continue;
            }
            if later.at + later.removed.len() <= at {
                at = at - later.removed.len() + later.inserted.len();
            }
        }
        let range = at..at + edit.inserted.len();
        if self.text.get(range.clone()) != Some(edit.inserted.as_str()) {
            return false;
        }
        if let Some((old, new)) = edit.block {
            let end = self.paragraph(at.min(self.text.len())).end;
            if self.runs.at(end).block != new {
                return false;
            }
            self.runs.set_block(end, old);
            self.put_caret(seat, at, false);
        } else {
            let is_same = edit.removed == edit.inserted;
            self.replace(range, &edit.removed, &edit.removed_runs);
            self.put_caret(seat, at, false);
            self.put_caret(seat, at + edit.removed.len(), is_same);
        }
        self.history[index].reverted = true;
        self.record(Edit {
            at,
            removed: edit.inserted,
            inserted: edit.removed,
            removed_runs: edit.inserted_runs,
            inserted_runs: edit.removed_runs,
            block: edit.block.map(|(old, new)| (new, old)),
            kind: match kind {
                Kind::Do => Kind::Undo,
                Kind::Undo => Kind::Do,
            },
            reverts: Some(edit.id),
            ..edit
        });
        true
    }
}

/// The closest position before or at `index` that a caret can be at.
fn boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    let mut cursor = GraphemeCursor::new(index, text.len(), true);
    match cursor.is_boundary(text, 0) {
        Ok(false) => cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0),
        _ => index,
    }
}

/// Without what one can't see. Fields with one line have no line breaks.
fn clean(text: &str, is_multiline: bool) -> String {
    let text = text.replace("\r\n", "\n");
    if !is_multiline {
        return text.replace(char::is_control, " ");
    }
    let text = text.replace('\r', "\n");
    text.replace(|c: char| c.is_control() && !matches!(c, '\n' | '\t'), " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str) -> Editor {
        let mut editor = Editor::new(text, false);
        editor.seat("a");
        editor
    }

    fn head(editor: &Editor, seat: &str) -> usize {
        editor.seats[seat].head
    }

    #[test]
    fn undo_after_someone_else_has_redone() {
        let mut e = editor("");
        e.insert("a", "world", 0, 0);
        e.put_caret("b", 0, false);
        e.insert("b", "hello ", 0, 0);
        e.undo("b");
        e.redo("b");
        assert_eq!(e.text(), "hello world");
        e.undo("a");
        assert_eq!(e.text(), "hello ");
        e.redo("a");
        assert_eq!(e.text(), "hello world");
        // What people can't change stays also with this.
        e.is_read_only = true;
        e.undo("a");
        assert_eq!(e.text(), "hello world");
    }

    #[test]
    fn styles_of_several_paragraphs() {
        let mut e = Editor::new("", true);
        e.is_rich = true;
        e.set_rich_text("one\ntwo", "0-3 bold", "");
        e.put_caret("a", 0, false);
        e.put_caret("a", 7, true);
        let bold = |e: &Editor| (e.look("a").styles & rich::BOLD != 0, e.styles().0);
        assert!(!bold(&e).0);
        e.toggle("a", rich::BOLD);
        assert_eq!(bold(&e), (true, "0-3 bold, 4-7 bold".into()));
        e.toggle("a", rich::BOLD);
        assert_eq!(bold(&e), (false, String::new()));
        e.undo("a");
        assert!(bold(&e).0);
    }

    #[test]
    fn steps_are_what_people_see() {
        let mut e = editor("a👩‍👩‍👧e\u{301}");
        e.delete("a", Step::Character, false);
        assert_eq!(e.text(), "a👩‍👩‍👧");
        e.delete("a", Step::Character, false);
        assert_eq!(e.text(), "a");

        let mut e = editor("one two  three");
        e.move_caret("a", Step::Word, false, false);
        assert_eq!(head(&e, "a"), 9);
        e.delete("a", Step::Word, false);
        assert_eq!(e.text(), "one three");
        e.move_caret("a", Step::All, false, false);
        e.move_caret("a", Step::Word, true, true);
        e.insert("a", "1", 0, 0);
        assert_eq!(e.text(), "1 three");
    }

    #[test]
    fn selections_collapse_to_their_sides() {
        let mut e = editor("abcd");
        e.put_caret("a", 1, false);
        e.put_caret("a", 3, true);
        e.move_caret("a", Step::Character, false, false);
        assert_eq!(e.seats["a"].range(), 1..1);
        e.put_caret("a", 3, true);
        e.move_caret("a", Step::Character, true, false);
        assert_eq!(e.seats["a"].range(), 3..3);
        e.select_word("a", 2);
        assert_eq!(e.seats["a"].range(), 0..4);
    }

    #[test]
    fn input_methods_replace_what_is_around_the_caret() {
        let mut e = editor("cafe!");
        e.put_caret("a", 4, false);
        e.insert("a", "é", 1, 0);
        assert_eq!(e.text(), "café!");
        e.insert("a", "", 100, 100);
        assert_eq!(e.text(), "");
    }

    #[test]
    fn seats_stay_where_they_are_while_others_edit() {
        let mut e = editor("hello world");
        e.put_caret("a", 5, false);
        e.put_caret("b", 6, false);
        e.insert("a", ", big", 0, 0);
        assert_eq!(&e.text()[head(&e, "b")..], "world");
        // Typing where someone else is leaves them before it.
        e.put_caret("b", 5, false);
        e.put_caret("a", 5, false);
        e.insert("a", "x", 0, 0);
        assert_eq!((head(&e, "a"), head(&e, "b")), (6, 5));
        // What they are in disappears.
        e.put_caret("b", 3, false);
        e.select_all("a");
        e.delete("a", Step::Character, true);
        assert_eq!(head(&e, "b"), 0);
    }

    #[test]
    fn everyone_undoes_their_own() {
        let mut e = editor("");
        for c in ["o", "n", "e", " ", "t", "w", "o"] {
            e.insert("a", c, 0, 0);
        }
        e.put_caret("b", 0, false);
        e.insert("b", "zero ", 0, 0);
        assert_eq!(e.text(), "zero one two");
        e.undo("a");
        assert_eq!(e.text(), "zero one");
        e.undo("a");
        assert_eq!(e.text(), "zero ");
        e.undo("a");
        e.redo("a");
        assert_eq!(e.text(), "zero one");
        e.undo("b");
        assert_eq!(e.text(), "one");
        e.redo("a");
        assert_eq!(e.text(), "one two");
        e.insert("a", "!", 0, 0);
        e.redo("a");
        assert_eq!(e.text(), "one two!");
        e.redo("b");
        assert_eq!(e.text(), "zero one two!");
    }

    #[test]
    fn paragraphs() {
        let mut e = Editor::new("one\r\n\n\tthree\u{7}", true);
        assert_eq!(e.text(), "one\n\n\tthree ");
        e.put_caret("a", 1, false);
        let mut go = |step, forwards| {
            e.move_caret("a", step, forwards, false);
            head(&e, "a")
        };
        assert_eq!(go(Step::Paragraph, true), 3);
        assert_eq!(go(Step::Paragraph, true), 3);
        assert_eq!(go(Step::Block, true), 4);
        assert_eq!(go(Step::Block, true), 12);
        assert_eq!(go(Step::Block, true), 12);
        assert_eq!(go(Step::Block, false), 5);
        assert_eq!(go(Step::Block, false), 4);
        assert_eq!(go(Step::Block, false), 0);
        assert_eq!(go(Step::Block, false), 0);
        e.select_paragraph("a", 1);
        assert_eq!(e.seats["a"].range(), 0..4);
    }

    #[test]
    fn styles() {
        let mut e = Editor::new("one two\nthree", true);
        e.is_rich = true;
        e.put_caret("a", 0, false);
        e.put_caret("a", 3, true);
        e.toggle("a", crate::rich::BOLD);
        assert_eq!(e.styles().0, "0-3 bold");
        // What comes after it looks the same, unless one turns that off.
        e.put_caret("a", 3, false);
        e.insert("a", "s", 0, 0);
        e.toggle("a", crate::rich::BOLD);
        e.toggle("a", crate::rich::ITALIC);
        e.insert("a", "x", 0, 0);
        assert_eq!(e.styles().0, "0-4 bold, 4-5 italic");
        e.undo("a");
        assert_eq!(e.styles().0, "0-3 bold");
        e.undo("a");
        assert_eq!(e.styles().0, "");
        assert_eq!(e.seat("a").range(), 0..3);
        e.redo("a");
        assert_eq!(e.styles().0, "0-3 bold");

        e.set_block("a", Block::Heading(1));
        e.put_caret("a", 7, false);
        e.insert_break("a");
        e.insert("a", "- ", 0, 0);
        e.expand_typed("a");
        e.insert("a", "x", 0, 0);
        e.insert_break("a");
        assert_eq!(e.text(), "one two\nx\n\nthree");
        assert_eq!(e.styles().1, "0 heading-1, 1 bullet, 2 bullet");
        e.insert_break("a");
        assert_eq!(e.styles().1, "0 heading-1, 1 bullet");
        // The next one becomes a part of the heading.
        e.put_caret("a", 8, false);
        e.delete("a", Step::Character, false);
        assert_eq!(e.text(), "one twox\n\nthree");
        assert_eq!(e.styles().1, "0 heading-1");
        e.undo("a");
        assert_eq!(e.styles().1, "0 heading-1, 1 bullet");
        e.select_all("a");
        let html = e.to_html(0..e.text().len());
        e.paste("a", &html::read(&html));
        assert_eq!(e.styles().1, "0 heading-1, 1 bullet");
        assert_eq!(e.styles().0, "0-3 bold");
    }

    #[test]
    fn many_are_replaced_at_once() {
        let mut e = Editor::new("é one\ntwo one one", true);
        e.is_rich = true;
        e.put_caret("a", 0, false);
        let ranges = e.places("2-5, 10-13, 3-4, x, 14-17, 90-99");
        assert_eq!(ranges, [3..6, 11..14, 15..18]);
        e.replace_all("a", &ranges, "three");
        assert_eq!(e.text(), "é three\ntwo three three");
        e.undo("a");
        assert_eq!(e.text(), "é one\ntwo one one");
        assert_eq!(e.places("0-1, 1-2"), [0..2, 2..3]);
    }

    #[test]
    fn other_versions() {
        let text = "é This are bold.\nNext";
        let mut e = Editor::new(text, true);
        e.is_rich = true;
        e.put_caret("a", 3, false);
        e.put_caret("a", 7, true);
        e.toggle("a", 1);
        let styles = e.styles();
        // Something that was typed before, in a group that still goes on
        e.begin_group("a");
        e.put_caret("a", text.len(), false);
        e.insert("a", "!", 0, 0);
        e.rewrite("a", 0..17, "é This is bold.");
        assert_eq!(e.text(), "é This is bold.\nNext!");
        assert_eq!(e.seat("a").range(), 0..16);
        // What stays has its style.
        assert_eq!(e.styles().0, styles.0);
        e.undo("a");
        assert_eq!(e.text(), "é This are bold.\nNext!");

        e.insert_below("a", 0..3, "Sum");
        assert_eq!(e.text(), "é This are bold.\nSum\nNext!");
        assert_eq!(e.seat("a").range(), 18..21);
        e.undo("a");
        e.insert_below("a", 0..18, "Sum");
        assert_eq!(e.text(), "é This are bold.\nSum\nNext!");
        let mut e = editor("one two");
        e.rewrite("a", 4..7, "a\nb");
        assert_eq!(e.text(), "one a b");
    }

    #[test]
    fn groups_are_undone_together() {
        let mut e = editor("");
        e.insert("a", "x", 0, 0);
        e.begin_group("a");
        e.insert("a", "one ", 0, 0);
        e.insert("a", " two", 0, 0);
        e.delete("a", Step::Character, false);
        e.end_group("a");
        assert_eq!(e.text(), "xone  tw");
        e.undo("a");
        assert_eq!(e.text(), "x");
        e.redo("a");
        assert_eq!(e.text(), "xone  tw");
        e.undo("a");
        e.undo("a");
        assert_eq!(e.text(), "");
    }

    /// Whatever happens, positions stay valid and nothing panics.
    #[test]
    fn random_edits() {
        let mut seed = 1u32;
        let mut random = move |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        let texts = [
            "a",
            " ",
            "é",
            "e\u{301}",
            "👩‍👩‍👧",
            "\u{301}",
            "日本",
            "\n",
            "🇧",
            "🇷",
        ];
        let steps = [
            Step::Character,
            Step::Word,
            Step::All,
            Step::Block,
            Step::Line,
        ];
        let mut e = Editor::new("", true);
        e.is_rich = true;
        for _ in 0..20_000 {
            let seat = ["a", "b", "c"][random(3)];
            let (step, yes, extend) = (steps[random(5)], random(2) == 0, random(2) == 0);
            match random(11) {
                9 => e.toggle(seat, 1 << random(5)),
                10 => e.set_block(seat, [Block::Bullet, Block::Heading(1)][random(2)]),
                0..4 => e.insert(
                    seat,
                    texts[random(texts.len())],
                    random(9) / 8,
                    random(9) / 8,
                ),
                4 => e.delete(
                    seat,
                    if random(9) > 0 { Step::Character } else { step },
                    yes,
                ),
                5 => e.move_caret(seat, step, yes, extend),
                6 => e.put_caret(seat, random(40), extend),
                7 => e.undo(seat),
                _ => e.redo(seat),
            }
            let looks = e.looks().within(0..e.text.len() + 1);
            assert_eq!(looks.last().map(|(r, _)| r.end), Some(e.text.len() + 1));
            for (range, look) in looks {
                assert!(e.text.is_char_boundary(range.start));
                let ends = |i| e.text.as_bytes().get(i).is_none_or(|b| *b == b'\n');
                assert!(look.block == Block::Plain || range.clone().all(ends));
            }
            for selection in e.seats.values() {
                for position in [selection.anchor, selection.head] {
                    assert_eq!(boundary(e.text(), position), position);
                }
            }
        }
    }
}
