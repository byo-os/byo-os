//! What is in a text field, and where everyone is in it.
//!
//! Several seats can edit the same field at once, each with a selection and history of
//! its own. Positions are byte offsets, always between characters as people
//! see them (grapheme clusters).

use std::collections::BTreeMap;
use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// How many edits can be undone, by all seats together.
const MAX_HISTORY: usize = 1000;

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
}

impl Editor {
    pub fn new(text: &str, is_multiline: bool) -> Self {
        Self {
            text: clean(text, is_multiline),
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
        self.history.clear();
        let Self { text, seats, .. } = self;
        for selection in seats.values_mut() {
            selection.anchor = boundary(text, selection.anchor);
            selection.head = boundary(text, selection.head);
        }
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

    // -- editing --------------------------------------------------------------

    /// Change the text, and move all selections along.
    fn replace(&mut self, range: Range<usize>, inserted: &str) {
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
    }

    pub fn edit(&mut self, seat: &str, range: Range<usize>, inserted: &str) {
        if range.is_empty() && inserted.is_empty() {
            return;
        }
        let removed = self.text[range.clone()].to_owned();
        self.replace(range.clone(), inserted);
        self.put_caret(seat, range.start + inserted.len(), false);

        // There is nothing to redo any more.
        for edit in &mut self.history {
            if edit.seat == seat && edit.kind == Kind::Undo {
                edit.reverted = true;
            }
        }
        let group = self.groups.get(seat).copied();
        // Undo words, not letters.
        if let Some(last) = self.history.last_mut()
            && last.group == group
            && last.seat == seat
            && last.kind == Kind::Do
            && !last.reverted
            && removed.is_empty()
            && last.at + last.inserted.len() == range.start
            && !last.inserted.is_empty()
            && !inserted.starts_with(char::is_whitespace)
        {
            last.inserted.push_str(inserted);
            return;
        }
        self.record(Edit {
            seat: seat.to_owned(),
            at: range.start,
            removed,
            inserted: inserted.to_owned(),
            kind: Kind::Do,
            reverted: false,
            id: 0,
            reverts: None,
            group,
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
        let text = clean(text, self.is_multiline);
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

    fn last_group(&self, seat: &str, kind: Kind) -> Option<u64> {
        let mut edits = self.history.iter().rev();
        let last = edits.find(|e| e.seat == seat && e.kind == kind && !e.reverted);
        last?.group
    }

    fn revert_group(&mut self, seat: &str, kind: Kind) {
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
        for later in after {
            // An edit that was reverted since hasn't moved anything, and neither has
            // what reverted it.
            let reverted = |other: &Edit| other.reverts == Some(later.id);
            let reverts = |other: &Edit| later.reverts == Some(other.id);
            if after.iter().any(|o| reverted(o) || reverts(o)) {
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
        self.replace(range, &edit.removed);
        self.put_caret(seat, at + edit.removed.len(), false);
        self.history[index].reverted = true;
        self.record(Edit {
            at,
            removed: edit.inserted,
            inserted: edit.removed,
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
        for _ in 0..20_000 {
            let seat = ["a", "b", "c"][random(3)];
            let (step, yes, extend) = (steps[random(5)], random(2) == 0, random(2) == 0);
            match random(9) {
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
            for selection in e.seats.values() {
                for position in [selection.anchor, selection.head] {
                    assert_eq!(boundary(e.text(), position), position);
                }
            }
        }
    }
}
