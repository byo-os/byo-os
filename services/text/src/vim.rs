//! Keys as in Vim, for fields with several lines.
//!
//! What is typed, and keys with Command, work as everywhere else. What was copied elsewhere can be put
//! with `p`, and what is yanked can be pasted elsewhere, but what is deleted stays here.

use std::ops::Range;
use std::time::{Duration, Instant};

use byo::protocol::Prop;

use crate::edit::{Editor, Step};
use crate::{flag, prop};
use byo_kit::trc;

/// What stands for one press of Tab, with `>`
const INDENT: &str = "    ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    Replace,
    Visual,
    VisualLine,
}

/// What was deleted or yanked last
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub is_lines: bool,
}

/// What was copied elsewhere, if that was after the last yank
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copied {
    Nothing,
    Text(String),
    /// Its owner has to be asked.
    Elsewhere,
}

/// Something that came from a person, to do it again
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key(Vec<Prop>),
    Text(String),
}

/// What has to be done besides changing the text
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub is_handled: bool,
    /// Others should be able to paste it.
    pub copied: Option<String>,
    /// Insert at the caret what was copied elsewhere.
    pub paste: bool,
    /// Do all of this again.
    pub replay: Vec<Input>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Upper,
    Lower,
    Swap,
}

/// What a motion takes along
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Up to the character, but not that itself
    Before,
    Including,
    Lines,
}

/// Keys that need another one
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    /// `g`
    G,
    Find {
        forwards: bool,
        is_till: bool,
    },
    Replace,
    /// `i` or `a` after an operator or when something is selected
    Object {
        is_around: bool,
    },
    /// `z`
    View,
}

/// Finding a letter in the line
#[derive(Debug, Clone, Copy)]
struct Find {
    letter: char,
    forwards: bool,
    is_till: bool,
}

#[derive(Debug, Default)]
pub struct Vim {
    pub mode: Mode,
    /// Where the selection began, and where the caret is, on a character each.
    anchor: usize,
    cursor: usize,
    /// The selection that this has made. If there is another one, someone has used the pointer.
    made: Option<Range<usize>>,
    count: Option<usize>,
    operator: Option<(Operator, Option<usize>)>,
    wait: Option<Wait>,
    /// What was typed of a command so far
    typed: String,
    last_find: Option<Find>,
    /// What is being typed after `/`, and whether it goes forwards
    searching: Option<(String, bool)>,
    last_search: Option<(String, bool)>,
    /// The column that `j` and `k` want to be in. The end of the line if it is the largest.
    column: Option<usize>,
    /// What the command that is being typed consists of, and the last that has changed something
    recording: Vec<Input>,
    last_change: Vec<Input>,
    is_replaying: bool,
    /// The text before the command
    before: Option<String>,
    /// How often to insert what is typed, and that
    repeat: usize,
    inserted: String,
    /// The command only undoes another one, or does it again.
    is_undoing: bool,
    /// When Escape was pressed last, if nothing else was since then
    escaped: Option<Instant>,
}

/// Many press Escape more than once, to be sure that they are in normal mode. In several lines, the next one is only for others, such as to
/// close something, after this long.
const SURE: Duration = Duration::from_secs(1);

// -- Places in text ----------------------------------------------------------------

fn next(e: &Editor, at: usize) -> usize {
    e.step(at, Step::Character, true)
}

fn prev(e: &Editor, at: usize) -> usize {
    e.step(at, Step::Character, false)
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

/// Letters, signs and spaces. With `is_big`, only what is between spaces counts.
fn class(c: char, is_big: bool) -> u8 {
    match c {
        c if c.is_whitespace() => 0,
        _ if is_big => 1,
        c if c.is_alphanumeric() || c == '_' => 1,
        _ => 2,
    }
}

fn is_empty_line(text: &str, at: usize) -> bool {
    char_at(text, at).is_none_or(|c| c == '\n') && char_before(text, at).is_none_or(|c| c == '\n')
}

/// `w`
fn next_word(text: &str, mut at: usize, is_big: bool) -> usize {
    let start = char_at(text, at).map(|c| class(c, is_big));
    if let Some(start) = start.filter(|s| *s > 0) {
        while char_at(text, at).is_some_and(|c| class(c, is_big) == start) {
            at += char_at(text, at).map_or(0, char::len_utf8);
        }
    }
    let first = at;
    while let Some(c) = char_at(text, at).filter(|c| c.is_whitespace()) {
        if at > first && is_empty_line(text, at) {
            break;
        }
        at += c.len_utf8();
    }
    at
}

/// `b`
fn word_before(text: &str, mut at: usize, is_big: bool) -> usize {
    while let Some(c) = char_before(text, at).filter(|c| c.is_whitespace()) {
        at -= c.len_utf8();
        if is_empty_line(text, at) {
            return at;
        }
    }
    let kind = char_before(text, at).map(|c| class(c, is_big));
    while let Some(c) = char_before(text, at).filter(|c| Some(class(*c, is_big)) == kind) {
        at -= c.len_utf8();
    }
    at
}

/// `e`: on the last character of a word
fn word_end(text: &str, at: usize, is_big: bool) -> usize {
    let mut to = at + char_at(text, at).map_or(0, char::len_utf8);
    while let Some(c) = char_at(text, to).filter(|c| c.is_whitespace()) {
        to += c.len_utf8();
    }
    let Some(kind) = char_at(text, to).map(|c| class(c, is_big)) else {
        return at.max(text.len() - char_before(text, text.len()).map_or(0, char::len_utf8));
    };
    let mut last = to;
    while let Some(c) = char_at(text, to).filter(|c| class(*c, is_big) == kind) {
        last = to;
        to += c.len_utf8();
    }
    last
}

/// `ge`
fn word_end_before(text: &str, mut at: usize, is_big: bool) -> usize {
    let kind = char_at(text, at).map(|c| class(c, is_big));
    if kind != Some(0) {
        while let Some(c) = char_before(text, at).filter(|c| Some(class(*c, is_big)) == kind) {
            at -= c.len_utf8();
        }
    }
    while let Some(c) = char_before(text, at).filter(|c| c.is_whitespace()) {
        at -= c.len_utf8();
    }
    at - char_before(text, at).map_or(0, char::len_utf8)
}

/// The first character of a line that isn't a space
fn first_letter(e: &Editor, at: usize) -> usize {
    let line = e.paragraph(at);
    let rest = &e.text()[line.clone()];
    line.start
        + rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len())
}

/// Down by lines, or up if it is negative. `None` if there aren't that many.
fn line_at(e: &Editor, at: usize, by: isize) -> Option<usize> {
    let mut start = e.paragraph(at).start;
    for _ in 0..by.unsigned_abs() {
        start = match by > 0 {
            true => Some(e.paragraph(start).end + 1).filter(|s| *s <= e.text().len())?,
            false => e.paragraph(start.checked_sub(1)?).start,
        };
    }
    Some(start)
}

/// The bracket that belongs to the next one in the line
fn matching(e: &Editor, at: usize) -> Option<usize> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let text = e.text();
    let rest = &text[at..e.paragraph(at).end];
    let is_bracket = |c: char| PAIRS.iter().any(|(a, b)| c == *a || c == *b);
    let at = at + rest.find(is_bracket)?;
    let found = char_at(text, at)?;
    let (open, close) = *PAIRS.iter().find(|(a, b)| found == *a || found == *b)?;
    let mut depth = 0;
    let mut count = |c: char| {
        depth += i32::from(c == open) - i32::from(c == close);
        depth == 0 && (c == open || c == close)
    };
    if found == open {
        let mut all = text[at..].char_indices();
        all.find(|(_, c)| count(*c)).map(|(i, _)| at + i)
    } else {
        let mut all = text[..at + 1].char_indices().rev();
        all.find(|(_, c)| count(*c)).map(|(i, _)| i)
    }
}

/// What is between two signs around a place, and with `is_around`, these, too
fn between(e: &Editor, at: usize, sign: char, is_around: bool) -> Option<Range<usize>> {
    let text = e.text();
    let (open, close) = match sign {
        '(' | ')' | 'b' => ('(', ')'),
        '{' | '}' | 'B' => ('{', '}'),
        '[' | ']' => ('[', ']'),
        '<' | '>' => ('<', '>'),
        quote => {
            // They look the same at both ends, so they are counted from the start of the line.
            let line = e.paragraph(at);
            let all = text[line.clone()].match_indices(quote);
            let all: Vec<usize> = all.map(|(i, _)| line.start + i).collect();
            let pair = all.as_chunks::<2>().0.iter().find(|p| at <= p[1])?;
            let end = pair[1] + quote.len_utf8();
            return Some(match is_around {
                true => pair[0]..end,
                false => pair[0] + quote.len_utf8()..pair[1],
            });
        }
    };
    let mut depth = 0;
    let before = text[..at].char_indices().rev().find(|(_, c)| {
        depth += i32::from(*c == close) - i32::from(*c == open);
        depth < 0
    });
    let start = match char_at(text, at) {
        Some(c) if c == open => at,
        _ => before?.0,
    };
    let mut depth = 0;
    let (end, _) = text[start..].char_indices().find(|(_, c)| {
        depth += i32::from(*c == open) - i32::from(*c == close);
        depth == 0
    })?;
    let end = start + end;
    Some(match is_around {
        true => start..end + 1,
        false => start + 1..end,
    })
}

/// `iw` and so on. Also whether it is made of whole lines.
fn object(e: &Editor, at: usize, sign: char, is_around: bool) -> Option<(Range<usize>, bool)> {
    let text = e.text();
    match sign {
        'w' | 'W' => {
            let line = e.paragraph(at);
            let kind = |c: char| class(c, sign == 'W');
            let here = char_at(text, at).filter(|c| *c != '\n').map(kind)?;
            let is_same = |c: char, k: u8| c != '\n' && kind(c) == k;
            let start_of = |mut at: usize, k| {
                while let Some(c) = char_before(text, at).filter(|c| is_same(*c, k)) {
                    at -= c.len_utf8();
                }
                at
            };
            let end_of = |mut at: usize, k| {
                while let Some(c) = char_at(text, at).filter(|c| is_same(*c, k)) {
                    at += c.len_utf8();
                }
                at
            };
            let (mut start, mut end) = (start_of(at, here), end_of(at, here));
            if is_around {
                let after = char_at(text, end).filter(|_| end < line.end).map(kind);
                match (here, after) {
                    (0, Some(after)) => end = end_of(end, after),
                    (_, Some(0)) => end = end_of(end, 0),
                    // The space before it, if there is none after it
                    _ => start = start_of(start, 0),
                }
            }
            Some((start..end, false))
        }
        'p' => {
            let is_blank = |at: usize| text[e.paragraph(at)].trim().is_empty();
            let kind = is_blank(at);
            let mut start = e.paragraph(at).start;
            while let Some(before) = line_at(e, start, -1).filter(|b| is_blank(*b) == kind) {
                start = before;
            }
            let mut last = e.paragraph(at).start;
            while let Some(after) = line_at(e, last, 1).filter(|a| is_blank(*a) == kind) {
                last = after;
            }
            if is_around {
                while let Some(after) = line_at(e, last, 1).filter(|a| is_blank(*a) != kind) {
                    last = after;
                }
            }
            Some((start..e.paragraph(last).end, true))
        }
        '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | 'b' | 'B' => {
            between(e, at, sign, is_around).map(|r| (r, false))
        }
        _ => None,
    }
}

fn swap_case(text: &str) -> String {
    let swap = |c: char| -> String {
        match c.is_lowercase() {
            true => c.to_uppercase().collect(),
            false => c.to_lowercase().collect(),
        }
    };
    text.chars().map(swap).collect()
}

// -- Commands ----------------------------------------------------------------------

impl Vim {
    /// What to show about it
    pub fn status(&self) -> String {
        if let Some((text, forwards)) = &self.searching {
            return format!("{}{text}", if *forwards { '/' } else { '?' });
        }
        let name = match self.mode {
            // Translators: These are the modes of the editor Vim.
            Mode::Normal => trc!("vim", "Normal"),
            Mode::Insert => trc!("vim", "Insert"),
            Mode::Replace => trc!("vim", "Replace"),
            Mode::Visual => trc!("vim", "Visual"),
            Mode::VisualLine => trc!("vim", "Visual line"),
        };
        match self.typed.is_empty() {
            true => name.to_owned(),
            false => format!("{name}  {}", self.typed),
        }
    }

    /// A field with one line starts in insert mode, as one is there to type something short.
    pub fn new(is_multiline: bool) -> Self {
        Self {
            mode: match is_multiline {
                true => Mode::Normal,
                false => Mode::Insert,
            },
            repeat: 1,
            ..Self::default()
        }
    }

    pub fn is_inserting(&self) -> bool {
        matches!(self.mode, Mode::Insert | Mode::Replace)
    }

    fn is_visual(&self) -> bool {
        matches!(self.mode, Mode::Visual | Mode::VisualLine)
    }

    /// The character that the caret is on, if it isn't between two
    pub fn block(&self, e: &Editor, seat: &str) -> Option<usize> {
        match self.mode {
            Mode::Insert => None,
            // Something else may have changed the text or the selection, such as the menu.
            _ if self.is_visual() && self.is_as_made(e, seat) => Some(self.cursor),
            _ => e.seats.get(seat).map(|s| s.head),
        }
    }

    /// Whether what is selected is still what visual mode has selected
    fn is_as_made(&self, e: &Editor, seat: &str) -> bool {
        let range = e.seats.get(seat).map(|s| s.range());
        let mut ends = [self.anchor, self.cursor].into_iter();
        self.made.is_some() && self.made == range && ends.all(|i| e.text().is_char_boundary(i))
    }

    /// See whether the pointer has selected something, or the text isn't what it was.
    pub fn sync(&mut self, e: &mut Editor, seat: &str) {
        let range = e.seat(seat).range();
        if self.is_inserting() {
            return;
        }
        if self.is_visual() && self.is_as_made(e, seat) {
            return;
        }
        if range.is_empty() {
            self.mode = Mode::Normal;
            self.rest(e, seat);
        } else {
            self.mode = Mode::Visual;
            let head = e.seat(seat).head;
            let last = prev(e, range.end);
            (self.anchor, self.cursor) = match head == range.start {
                true => (last, range.start),
                false => (range.start, last),
            };
            self.made = Some(range);
        }
    }

    /// In normal mode, the caret is on a character, and not after the last one of a line.
    fn rest(&mut self, e: &mut Editor, seat: &str) {
        let head = e.seat(seat).head;
        let line = e.paragraph(head);
        let head = match head == line.end && !line.is_empty() {
            true => prev(e, head),
            false => head,
        };
        e.put_caret(seat, head, false);
    }

    fn cursor(&self, e: &mut Editor, seat: &str) -> usize {
        match self.is_visual() {
            true => self.cursor,
            false => e.seat(seat).head,
        }
    }

    /// Select from the anchor to the cursor.
    fn show(&mut self, e: &mut Editor, seat: &str) {
        let (start, last) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        let mut range = start..next(e, last);
        if self.mode == Mode::VisualLine {
            range = e.paragraph(start).start..next(e, e.paragraph(last).end);
        }
        let (anchor, head) = match self.cursor < self.anchor {
            true => (range.end, range.start),
            false => (range.start, range.end),
        };
        e.put_caret(seat, anchor, false);
        e.put_caret(seat, head, true);
        self.made = Some(range);
    }

    fn go(&mut self, e: &mut Editor, seat: &str, to: usize) {
        if self.is_visual() {
            self.cursor = to;
            self.show(e, seat);
        } else {
            e.put_caret(seat, to, false);
            self.rest(e, seat);
        }
    }

    fn clear(&mut self) {
        self.count = None;
        self.operator = None;
        self.wait = None;
        self.typed.clear();
    }

    /// Something was typed that isn't a command.
    pub fn typed(&mut self, text: &str) {
        if !self.is_inserting() {
            return;
        }
        self.inserted.push_str(text);
        if !self.is_replaying {
            self.recording.push(Input::Text(text.to_owned()));
        }
    }

    pub fn set_replaying(&mut self, is_replaying: bool) {
        self.is_replaying = is_replaying;
    }

    /// Someone left the field, or it isn't used like this any more.
    pub fn reset(&mut self, e: &mut Editor, seat: &str) {
        e.end_group(seat);
        *self = Self {
            last_change: std::mem::take(&mut self.last_change),
            last_search: self.last_search.take(),
            ..Self::new(e.is_multiline)
        };
    }

    fn insert_mode(&mut self, e: &mut Editor, seat: &str, at: usize) {
        self.repeat = self.count.unwrap_or(1).min(1000);
        self.inserted.clear();
        self.mode = Mode::Insert;
        e.put_caret(seat, at, false);
    }

    /// A key, before anything else looks at it.
    pub fn key(
        &mut self,
        e: &mut Editor,
        seat: &str,
        props: &[Prop],
        register: &mut Option<Register>,
        copied: &Copied,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let key = prop(props, "key").unwrap_or_default();
        let ctrl = flag(props, "mod-ctrl");
        // These are what they are everywhere.
        if flag(props, "mod-meta") || flag(props, "mod-alt") {
            return outcome;
        }
        self.sync(e, seat);
        let is_escape = key == "Escape" || (ctrl && key == "[");
        let is_again = self.escaped.take().is_some_and(|at| at.elapsed() < SURE) && e.is_multiline;
        if self.is_inserting() {
            if is_escape {
                self.leave_insert(e, seat);
                self.escaped = Some(Instant::now());
                outcome.is_handled = true;
            } else if !self.is_replaying {
                // Text comes by itself.
                if key.chars().count() > 1 || ctrl {
                    if key == "Backspace" {
                        self.inserted.pop();
                    }
                    self.recording.push(Input::Key(props.to_vec()));
                }
            }
            return outcome;
        }
        let is_idle = self.typed.is_empty() && self.searching.is_none();
        if is_idle && !self.is_replaying && !self.is_visual() {
            self.recording.clear();
        }
        if !self.is_replaying {
            self.recording.push(Input::Key(props.to_vec()));
        }
        if self.before.is_none() {
            self.before = Some(e.text().to_owned());
            e.begin_group(seat);
        }
        if self.searching.is_some() {
            outcome.is_handled = true;
            self.search_key(e, seat, props, is_escape);
        } else if is_escape {
            // With nothing to leave, it is for others, such as to close something.
            outcome.is_handled = !is_idle || self.is_visual() || is_again;
            self.escaped = outcome.is_handled.then(Instant::now);
            self.clear();
            if self.is_visual() {
                let to = self.cursor;
                self.mode = Mode::Normal;
                self.go(e, seat, to);
            }
        } else {
            outcome.is_handled = self.command(e, seat, key, ctrl, register, copied, &mut outcome);
        }
        let is_done = self.typed.is_empty() && self.searching.is_none();
        if is_done && !self.is_inserting() {
            self.finish(e, seat);
        }
        outcome
    }

    /// A command is over. If it has changed something, `.` does it again.
    fn finish(&mut self, e: &mut Editor, seat: &str) {
        e.end_group(seat);
        let has_changed = self.before.take().is_some_and(|b| b != e.text());
        let is_undoing = std::mem::take(&mut self.is_undoing);
        if has_changed && !is_undoing && !self.is_replaying && !self.is_visual() {
            self.last_change = std::mem::take(&mut self.recording);
        }
    }

    fn leave_insert(&mut self, e: &mut Editor, seat: &str) {
        if !self.is_replaying {
            self.recording
                .push(Input::Key(vec![Prop::val("key", "Escape")]));
        }
        let text = std::mem::take(&mut self.inserted);
        for _ in 1..self.repeat {
            e.insert(seat, &text, 0, 0);
        }
        self.repeat = 1;
        self.mode = Mode::Normal;
        let head = e.seat(seat).head;
        if head > e.paragraph(head).start {
            let to = prev(e, head);
            e.put_caret(seat, to, false);
        }
        self.finish(e, seat);
    }

    fn search_key(&mut self, e: &mut Editor, seat: &str, props: &[Prop], is_escape: bool) {
        let Some((mut text, forwards)) = self.searching.take() else {
            return;
        };
        match prop(props, "key").unwrap_or_default() {
            _ if is_escape => return self.clear(),
            "Enter" => {
                if !text.is_empty() {
                    self.last_search = Some((text, forwards));
                }
                let count = self.count.unwrap_or(1);
                let to = self.search(e, seat, true, count);
                self.end_motion(e, seat, to.map(|t| (t, Reach::Before)), &mut None);
                return;
            }
            "Backspace" => {
                if text.pop().is_none() {
                    return self.clear();
                }
            }
            _ => text.push_str(prop(props, "text").unwrap_or_default()),
        }
        self.searching = Some((text, forwards));
    }

    /// Where the text that was searched for last is next
    fn search(&self, e: &mut Editor, seat: &str, is_same: bool, count: usize) -> Option<usize> {
        let (what, forwards) = self.last_search.as_ref()?;
        // Large letters only matter if there are some.
        let is_exact = what.chars().any(char::is_uppercase);
        let lower = |t: &str| match is_exact {
            true => t.to_owned(),
            false => t
                .chars()
                .map(|c| {
                    let small = c.to_lowercase().next().unwrap_or(c);
                    if small.len_utf8() == c.len_utf8() {
                        small
                    } else {
                        c
                    }
                })
                .collect(),
        };
        let (text, what) = (lower(e.text()), lower(what));
        let mut at = self.cursor(e, seat);
        for _ in 0..count {
            at = match *forwards == is_same {
                true => {
                    let from = next(e, at);
                    let after = text[from..].find(&what).map(|i| from + i);
                    after.or_else(|| text.find(&what))?
                }
                false => text[..at].rfind(&what).or_else(|| text.rfind(&what))?,
            };
        }
        Some(at)
    }

    /// Undo or redo as often as asked. The caret goes to where the text changes.
    fn go_back(&mut self, e: &mut Editor, seat: &str, is_undo: bool) {
        let old = e.text().to_owned();
        for _ in 0..self.count.unwrap_or(1) {
            match is_undo {
                true => e.undo(seat),
                false => e.redo(seat),
            }
        }
        if e.text() != old {
            let is_same = |((_, a), b): &((usize, char), char)| a == b;
            let mut both = e.text().char_indices().zip(old.chars());
            let first = both.find(|c| !is_same(c)).map(|((i, _), _)| i);
            let at = first.unwrap_or(old.len().min(e.text().len()));
            e.put_caret(seat, at, false);
        }
    }

    /// Returns whether it was one of ours.
    #[expect(clippy::too_many_arguments, reason = "all are needed for some command")]
    fn command(
        &mut self,
        e: &mut Editor,
        seat: &str,
        key: &str,
        ctrl: bool,
        register: &mut Option<Register>,
        copied: &Copied,
        outcome: &mut Outcome,
    ) -> bool {
        let at = self.cursor(e, seat);
        if ctrl {
            let lines = 12 * self.count.unwrap_or(1) as isize;
            let to = match key {
                "d" => lines,
                "u" => -lines,
                "f" => 2 * lines,
                "b" => -2 * lines,
                "r" => {
                    self.is_undoing = true;
                    self.go_back(e, seat, false);
                    self.clear();
                    self.rest(e, seat);
                    return true;
                }
                // Copying and so on, as everywhere
                _ => {
                    self.clear();
                    return false;
                }
            };
            self.clear();
            let last = |e: &Editor| e.paragraph(e.text().len()).start;
            let rows = |by: isize| {
                (1..=by.abs())
                    .rev()
                    .find_map(|n| line_at(e, at, n * by.signum()))
            };
            let to = rows(to).unwrap_or(if to > 0 { last(e) } else { 0 });
            let to = first_letter(e, to);
            self.go(e, seat, to);
            return true;
        }
        let mut chars = key.chars();
        let letter = match (chars.next(), chars.next()) {
            (Some(c), None) => c,
            _ => match key {
                "Backspace" | "ArrowLeft" => 'h',
                "Enter" => '+',
                "ArrowRight" => 'l',
                "ArrowDown" => 'j',
                "ArrowUp" => 'k',
                "Home" => '0',
                "End" => '$',
                "Delete" => 'x',
                "Shift" | "Control" | "Alt" | "Meta" | "CapsLock" => return false,
                _ => {
                    self.clear();
                    return false;
                }
            },
        };
        // With one line, these are for others, such as to submit it, or for the list below a search field.
        if !e.is_multiline && matches!(key, "Enter" | "ArrowUp" | "ArrowDown") {
            self.clear();
            return false;
        }
        self.typed.push(letter);

        if let Some(wait) = self.wait.take() {
            return self.second_key(e, seat, wait, letter, register, outcome);
        }
        if let Some(digit) = letter
            .to_digit(10)
            .filter(|d| *d > 0 || self.count.is_some())
        {
            let count = self.count.unwrap_or(0) * 10 + digit as usize;
            self.count = Some(count.min(99_999));
            return true;
        }
        if self.operator.is_some() || self.is_visual() {
            match letter {
                'i' | 'a' => {
                    self.wait = Some(Wait::Object {
                        is_around: letter == 'a',
                    });
                    return true;
                }
                _ => {}
            }
        }
        if let Some(to) = self.motion(e, seat, at, letter) {
            if self.wait.is_some() || self.searching.is_some() {
                return true;
            }
            outcome.copied = self.end_motion(e, seat, to, register);
            return true;
        }
        if self.is_visual() {
            self.visual_command(e, seat, letter, register, copied, outcome);
            return true;
        }
        let operator = match letter {
            'd' => Some(Operator::Delete),
            'c' => Some(Operator::Change),
            'y' => Some(Operator::Yank),
            '>' => Some(Operator::Indent),
            '<' => Some(Operator::Outdent),
            _ => None,
        };
        if let Some((pending, count)) = self.operator {
            if operator == Some(pending) {
                // Twice is for lines.
                let count = count.unwrap_or(1) * self.count.unwrap_or(1);
                outcome.copied = self.on_lines(e, seat, pending, count, register);
            } else {
                self.clear();
            }
            return true;
        }
        if let Some(operator) = operator {
            self.operator = Some((operator, self.count.take()));
            return true;
        }
        self.normal_command(e, seat, at, letter, register, copied, outcome);
        true
    }

    /// Where a key goes to. The outer is `None` if it isn't such a key, and the inner if there is no
    /// such place.
    fn motion(
        &mut self,
        e: &mut Editor,
        seat: &str,
        at: usize,
        key: char,
    ) -> Option<Option<(usize, Reach)>> {
        let count = self.count.unwrap_or(1) * self.operator.and_then(|(_, c)| c).unwrap_or(1);
        let line = e.paragraph(at);
        let times = |mut f: Box<dyn FnMut(usize) -> usize + '_>| (0..count).fold(at, |a, _| f(a));
        if !matches!(key, 'j' | 'k' | '$') {
            self.column = None;
        }
        let text = e.text();
        let found = match key {
            'h' => (
                times(Box::new(|a| prev(e, a).max(line.start))),
                Reach::Before,
            ),
            'l' | ' ' => {
                let to = times(Box::new(|a| next(e, a).min(line.end)));
                (to, Reach::Before)
            }
            'j' | 'k' => {
                let by = if key == 'j' { 1 } else { -1 } * count as isize;
                let Some(start) = line_at(e, at, by) else {
                    return Some(None);
                };
                let here = text[line.start..at].chars().count();
                let column = *self.column.get_or_insert(here);
                let end = e.paragraph(start).end;
                (e.after(start, column).min(end), Reach::Lines)
            }
            '+' | '-' | '_' => {
                let by = match key {
                    '+' => count as isize,
                    '-' => -(count as isize),
                    _ => count as isize - 1,
                };
                let Some(start) = line_at(e, at, by) else {
                    return Some(None);
                };
                (first_letter(e, start), Reach::Lines)
            }
            '0' => (line.start, Reach::Before),
            '^' => (first_letter(e, at), Reach::Before),
            '$' => {
                self.column = Some(usize::MAX);
                let start = line_at(e, at, count as isize - 1).unwrap_or(line.start);
                let end = e.paragraph(start).end;
                match end > e.paragraph(start).start {
                    true => (prev(e, end), Reach::Including),
                    false => (end, Reach::Before),
                }
            }
            'G' => {
                let last = e.paragraph(text.len()).start;
                let start = match self.count {
                    Some(n) => line_at(e, 0, n as isize - 1).unwrap_or(last),
                    None => last,
                };
                (first_letter(e, start), Reach::Lines)
            }
            'w' | 'W' => {
                let is_change = matches!(self.operator, Some((Operator::Change, _)));
                let is_space = char_at(text, at).is_none_or(char::is_whitespace);
                if is_change && !is_space {
                    // The space after a word stays.
                    let end = |a: usize| {
                        // One is on the end of the word already.
                        let kind = char_at(text, a).map(|c| class(c, key == 'W'));
                        let after = char_at(text, next(e, a)).map(|c| class(c, key == 'W'));
                        match kind == after {
                            true => word_end(text, a, key == 'W'),
                            false => a,
                        }
                    };
                    let mut to = end(at);
                    for _ in 1..count {
                        to = word_end(text, to, key == 'W');
                    }
                    return Some(Some((to, Reach::Including)));
                }
                let mut to = times(Box::new(|a| next_word(text, a, key == 'W')));
                if self.operator.is_some() {
                    // The last word of a line doesn't take the next line along.
                    let trimmed = text[..to].trim_end_matches([' ', '\t']);
                    let start = e.paragraph(to).start;
                    if trimmed.len() <= start && start > line.start && at < line.end {
                        to = e.paragraph(start - 1).end;
                    }
                }
                (to, Reach::Before)
            }
            'b' | 'B' => (
                times(Box::new(|a| word_before(text, a, key == 'B'))),
                Reach::Before,
            ),
            'e' | 'E' => (
                times(Box::new(|a| word_end(text, a, key == 'E'))),
                Reach::Including,
            ),
            '}' | '{' => {
                let to = times(Box::new(|a| {
                    let by = if key == '}' { 1 } else { -1 };
                    let mut to = a;
                    let mut has_text = false;
                    loop {
                        has_text |= !e.paragraph(to).is_empty();
                        match line_at(e, to, by) {
                            Some(next) => to = next,
                            None if by > 0 => return text.len(),
                            None => return 0,
                        }
                        if has_text && e.paragraph(to).is_empty() {
                            return to;
                        }
                    }
                }));
                (to, Reach::Before)
            }
            '%' => return Some(matching(e, at).map(|to| (to, Reach::Including))),
            'f' | 'F' | 't' | 'T' => {
                self.wait = Some(Wait::Find {
                    forwards: key.is_lowercase(),
                    is_till: key.eq_ignore_ascii_case(&'t'),
                });
                return Some(None);
            }
            ';' | ',' => {
                let Some(mut find) = self.last_find else {
                    return Some(None);
                };
                find.forwards ^= key == ',';
                return Some(find_letter(e, at, find, count, true));
            }
            'g' => {
                self.wait = Some(Wait::G);
                return Some(None);
            }
            // Nobody would see what is searched for in one line.
            '/' | '?' if e.is_multiline => {
                self.searching = Some((String::new(), key == '/'));
                return Some(None);
            }
            'n' | 'N' => {
                let to = self.search(e, seat, key == 'n', count);
                return Some(to.map(|t| (t, Reach::Before)));
            }
            '*' | '#' => {
                let Some((word, _)) = object(e, at, 'w', false) else {
                    return Some(None);
                };
                self.last_search = Some((e.text()[word].to_owned(), key == '*'));
                let to = self.search(e, seat, true, count);
                return Some(to.map(|t| (t, Reach::Before)));
            }
            _ => return None,
        };
        Some(Some(found))
    }

    /// Go there, or do something with all up to it. Returns what was yanked.
    fn end_motion(
        &mut self,
        e: &mut Editor,
        seat: &str,
        to: Option<(usize, Reach)>,
        register: &mut Option<Register>,
    ) -> Option<String> {
        let operator = self.operator;
        self.clear();
        let (to, reach) = to?;
        let Some((operator, _)) = operator else {
            self.go(e, seat, to);
            return None;
        };
        let at = e.seat(seat).head;
        let (start, end) = (at.min(to), at.max(to));
        let range = match reach {
            Reach::Including => start..next(e, end),
            _ => start..end,
        };
        self.operate(e, seat, operator, range, reach == Reach::Lines, register)
    }

    fn on_lines(
        &mut self,
        e: &mut Editor,
        seat: &str,
        operator: Operator,
        count: usize,
        register: &mut Option<Register>,
    ) -> Option<String> {
        self.clear();
        let at = e.seat(seat).head;
        let last = (0..count).rev().find_map(|n| line_at(e, at, n as isize));
        self.operate(
            e,
            seat,
            operator,
            at..last.unwrap_or(at).max(at),
            true,
            register,
        )
    }

    /// Returns what was yanked.
    fn operate(
        &mut self,
        e: &mut Editor,
        seat: &str,
        operator: Operator,
        mut range: Range<usize>,
        is_lines: bool,
        register: &mut Option<Register>,
    ) -> Option<String> {
        let at = e.seat(seat).head;
        if is_lines {
            range = e.paragraph(range.start).start..e.paragraph(range.end).end;
        }
        let mut text = e.text()[range.clone()].to_owned();
        let takes = matches!(
            operator,
            Operator::Delete | Operator::Change | Operator::Yank
        );
        if takes {
            if is_lines {
                text.push('\n');
            }
            *register = Some(Register {
                text: text.clone(),
                is_lines,
            });
        }
        match operator {
            Operator::Yank => {
                let to = if is_lines {
                    at.min(range.end)
                } else {
                    range.start
                };
                e.put_caret(seat, to, false);
                self.rest(e, seat);
                return Some(text);
            }
            Operator::Change => {
                e.edit(seat, range.clone(), "");
                self.insert_mode(e, seat, range.start);
            }
            Operator::Delete => {
                if is_lines {
                    // With one of the line breaks around it
                    match range.end < e.text().len() {
                        true => range.end += 1,
                        false => range.start = range.start.saturating_sub(1),
                    }
                }
                e.edit(seat, range.clone(), "");
                let to = match is_lines {
                    true => first_letter(e, range.start.min(e.text().len())),
                    false => range.start,
                };
                e.put_caret(seat, to, false);
                self.rest(e, seat);
            }
            Operator::Upper | Operator::Lower | Operator::Swap => {
                let new = match operator {
                    Operator::Upper => text.to_uppercase(),
                    Operator::Lower => text.to_lowercase(),
                    _ => swap_case(&text),
                };
                e.edit(seat, range.clone(), &new);
                e.put_caret(seat, range.start, false);
                self.rest(e, seat);
            }
            Operator::Indent | Operator::Outdent => {
                let range = e.paragraph(range.start).start..e.paragraph(range.end).end;
                let lines = e.text()[range.clone()].split('\n').map(|line| {
                    if operator == Operator::Indent {
                        let indent = if line.is_empty() { "" } else { INDENT };
                        return format!("{indent}{line}");
                    }
                    let spaces = line.len() - line.trim_start_matches(' ').len();
                    let rest = line.strip_prefix('\t');
                    rest.unwrap_or(&line[spaces.min(INDENT.len())..]).to_owned()
                });
                let new = lines.collect::<Vec<_>>().join("\n");
                e.edit(seat, range.clone(), &new);
                let to = first_letter(e, range.start);
                e.put_caret(seat, to, false);
                self.rest(e, seat);
            }
        }
        None
    }

    /// The key after one that needs another
    fn second_key(
        &mut self,
        e: &mut Editor,
        seat: &str,
        wait: Wait,
        key: char,
        register: &mut Option<Register>,
        outcome: &mut Outcome,
    ) -> bool {
        let at = self.cursor(e, seat);
        let count = self.count.unwrap_or(1) * self.operator.and_then(|(_, c)| c).unwrap_or(1);
        match wait {
            Wait::Find { forwards, is_till } => {
                let find = Find {
                    letter: key,
                    forwards,
                    is_till,
                };
                self.last_find = Some(find);
                let to = find_letter(e, at, find, count, false);
                outcome.copied = self.end_motion(e, seat, to, register);
            }
            Wait::Object { is_around } => {
                let found = object(e, at, key, is_around);
                let operator = self.operator;
                self.clear();
                let Some((range, is_lines)) = found else {
                    return true;
                };
                if let Some((operator, _)) = operator {
                    outcome.copied = self.operate(e, seat, operator, range, is_lines, register);
                } else if !range.is_empty() {
                    self.anchor = range.start;
                    self.cursor = prev(e, range.end).max(range.start);
                    if is_lines {
                        self.mode = Mode::VisualLine;
                    }
                    self.show(e, seat);
                }
            }
            Wait::Replace => {
                self.clear();
                let line = e.paragraph(at);
                let end = (0..count).fold(at, |a, _| next(e, a).min(line.end));
                if e.text()[at..end].chars().count() >= count {
                    e.edit(seat, at..end, &key.to_string().repeat(count));
                    let to = prev(e, e.seats[seat].head);
                    e.put_caret(seat, to, false);
                }
            }
            Wait::View => self.clear(),
            Wait::G => {
                let to = match key {
                    'g' => {
                        let line = self.count.map(|n| n as isize - 1);
                        let start = line.and_then(|n| line_at(e, 0, n)).unwrap_or(0);
                        Some((first_letter(e, start), Reach::Lines))
                    }
                    'e' | 'E' => {
                        let end = |a, _| word_end_before(e.text(), a, key == 'E');
                        Some(((0..count).fold(at, end), Reach::Including))
                    }
                    '_' => {
                        let line = &e.text()[e.paragraph(at)];
                        let end = e.paragraph(at).start + line.trim_end().len();
                        Some((prev(e, end), Reach::Including))
                    }
                    'j' | 'k' => {
                        let Some(to) = self.motion(e, seat, at, key) else {
                            return true;
                        };
                        to
                    }
                    'u' | 'U' | '~' => {
                        let operator = match key {
                            'u' => Operator::Lower,
                            'U' => Operator::Upper,
                            _ => Operator::Swap,
                        };
                        if self.is_visual() {
                            self.on_selection(e, seat, operator, register);
                        } else {
                            self.operator = Some((operator, self.count.take()));
                        }
                        return true;
                    }
                    _ => {
                        self.clear();
                        return true;
                    }
                };
                outcome.copied = self.end_motion(e, seat, to, register);
            }
        }
        true
    }

    fn on_selection(
        &mut self,
        e: &mut Editor,
        seat: &str,
        operator: Operator,
        register: &mut Option<Register>,
    ) -> Option<String> {
        let is_lines = self.mode == Mode::VisualLine;
        let (start, last) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
        let range = match is_lines {
            true => start..last,
            false => start..next(e, last),
        };
        self.mode = Mode::Normal;
        self.clear();
        e.put_caret(seat, start, false);
        self.operate(e, seat, operator, range, is_lines, register)
    }

    fn visual_command(
        &mut self,
        e: &mut Editor,
        seat: &str,
        key: char,
        register: &mut Option<Register>,
        copied: &Copied,
        outcome: &mut Outcome,
    ) {
        let operator = match key {
            'd' | 'x' => Operator::Delete,
            'c' | 's' => Operator::Change,
            'y' => Operator::Yank,
            '>' => Operator::Indent,
            '<' => Operator::Outdent,
            'u' => Operator::Lower,
            'U' => Operator::Upper,
            '~' => Operator::Swap,
            'X' | 'D' | 'C' | 'S' | 'Y' => {
                self.mode = Mode::VisualLine;
                match key {
                    'Y' => Operator::Yank,
                    'C' | 'S' => Operator::Change,
                    _ => Operator::Delete,
                }
            }
            'p' | 'P' => {
                // What was selected can be put somewhere else then.
                let start = self.anchor.min(self.cursor);
                let last = self.anchor.max(self.cursor);
                let is_end = e.paragraph(last).end == e.text().len();
                let mut taken = None;
                self.on_selection(e, seat, Operator::Delete, &mut taken);
                let was_lines = taken.as_ref().is_some_and(|t| t.is_lines);
                let mut put = register.clone();
                if let Some(put) = put.as_mut().filter(|p| was_lines && !p.is_lines) {
                    put.text.push('\n');
                    put.is_lines = true;
                }
                let at = match was_lines {
                    true => e.seat(seat).head,
                    false => start,
                };
                let is_before = !(was_lines && is_end);
                self.put(e, seat, at, is_before, put, copied, outcome);
                *register = taken;
                return;
            }
            'o' => {
                std::mem::swap(&mut self.anchor, &mut self.cursor);
                self.clear();
                return self.show(e, seat);
            }
            'v' | 'V' => {
                let mode = if key == 'v' {
                    Mode::Visual
                } else {
                    Mode::VisualLine
                };
                self.clear();
                if self.mode == mode {
                    let to = self.cursor;
                    self.mode = Mode::Normal;
                    return self.go(e, seat, to);
                }
                self.mode = mode;
                return self.show(e, seat);
            }
            'J' => {
                let lines = e.text()[self.anchor.min(self.cursor)..self.anchor.max(self.cursor)]
                    .matches('\n')
                    .count();
                let start = self.anchor.min(self.cursor);
                self.mode = Mode::Normal;
                self.clear();
                e.put_caret(seat, start, false);
                return join(e, seat, lines.max(1));
            }
            _ => return self.clear(),
        };
        outcome.copied = self.on_selection(e, seat, operator, register);
    }

    /// `p` and `P`
    #[expect(clippy::too_many_arguments, reason = "it depends on all of that")]
    fn put(
        &mut self,
        e: &mut Editor,
        seat: &str,
        at: usize,
        is_before: bool,
        register: Option<Register>,
        copied: &Copied,
        outcome: &mut Outcome,
    ) {
        let count = self.count.unwrap_or(1);
        self.clear();
        let line = e.paragraph(at);
        let beside = match is_before || line.is_empty() {
            true => at,
            false => next(e, at),
        };
        let register = match copied {
            Copied::Nothing => register,
            Copied::Text(text) => Some(Register {
                text: text.clone(),
                is_lines: text.ends_with('\n'),
            }),
            Copied::Elsewhere => {
                e.put_caret(seat, beside, false);
                outcome.paste = true;
                return;
            }
        };
        let Some(register) = register.filter(|r| !r.text.is_empty()) else {
            return;
        };
        if e.is_read_only {
            return;
        }
        let text = register.text.repeat(count);
        if register.is_lines && !e.is_multiline {
            e.edit(seat, beside..beside, text.trim_end_matches('\n'));
            let to = prev(e, e.seats[seat].head);
            e.put_caret(seat, to, false);
        } else if register.is_lines {
            let (place, text) = match is_before {
                true => (line.start, text),
                // The line break comes first after the last line.
                false => (line.end, format!("\n{}", text.trim_end_matches('\n'))),
            };
            e.edit(seat, place..place, &text);
            let start = if is_before { place } else { place + 1 };
            let to = first_letter(e, start);
            e.put_caret(seat, to, false);
        } else {
            e.edit(seat, beside..beside, &text);
            let to = prev(e, e.seats[seat].head);
            e.put_caret(seat, to, false);
        }
        self.rest(e, seat);
    }

    #[expect(clippy::too_many_arguments, reason = "all are needed for some command")]
    fn normal_command(
        &mut self,
        e: &mut Editor,
        seat: &str,
        at: usize,
        key: char,
        register: &mut Option<Register>,
        copied: &Copied,
        outcome: &mut Outcome,
    ) {
        let count = self.count.unwrap_or(1);
        let line = e.paragraph(at);
        // Those that are short for others
        let along = |e: &Editor, by: usize| (0..by).fold(at, |a, _| next(e, a).min(line.end));
        match key {
            'i' => self.insert_mode(e, seat, at),
            'I' => {
                let to = first_letter(e, at);
                self.insert_mode(e, seat, to);
            }
            'a' => {
                let to = along(e, 1);
                self.insert_mode(e, seat, to);
            }
            'A' => self.insert_mode(e, seat, line.end),
            'o' | 'O' if e.is_multiline => {
                let indent = &e.text()[line.start..first_letter(e, at)];
                let indent = indent.to_owned();
                if key == 'o' {
                    e.edit(seat, line.end..line.end, &format!("\n{indent}"));
                    let to = e.seat(seat).head;
                    self.insert_mode(e, seat, to);
                } else {
                    e.edit(seat, line.start..line.start, &format!("{indent}\n"));
                    self.insert_mode(e, seat, line.start + indent.len());
                }
            }
            'R' => {
                self.insert_mode(e, seat, at);
                self.mode = Mode::Replace;
            }
            'x' | 's' => {
                let range = at..along(e, count);
                let operator = match key {
                    'x' => Operator::Delete,
                    _ => Operator::Change,
                };
                self.clear();
                if !range.is_empty() || key == 's' {
                    self.operate(e, seat, operator, range, false, register);
                }
                return;
            }
            'X' => {
                let from = (0..count).fold(at, |a, _| prev(e, a).max(line.start));
                self.clear();
                if from < at {
                    self.operate(e, seat, Operator::Delete, from..at, false, register);
                }
                return;
            }
            'D' | 'C' => {
                let operator = match key {
                    'D' => Operator::Delete,
                    _ => Operator::Change,
                };
                self.clear();
                self.operate(e, seat, operator, at..line.end, false, register);
                return;
            }
            'S' => {
                self.on_lines(e, seat, Operator::Change, count, register);
                return;
            }
            'Y' => {
                outcome.copied = self.on_lines(e, seat, Operator::Yank, count, register);
                return;
            }
            'J' => join(e, seat, count.max(2) - 1),
            'r' => {
                self.wait = Some(Wait::Replace);
                return;
            }
            'z' => {
                self.wait = Some(Wait::View);
                return;
            }
            '~' => {
                let range = at..along(e, count);
                let new = swap_case(&e.text()[range.clone()]);
                if !range.is_empty() {
                    e.edit(seat, range, &new);
                    self.rest(e, seat);
                }
            }
            'p' | 'P' => {
                let put = register.clone();
                return self.put(e, seat, at, key == 'P', put, copied, outcome);
            }
            'v' | 'V' => {
                self.mode = if key == 'v' {
                    Mode::Visual
                } else {
                    Mode::VisualLine
                };
                (self.anchor, self.cursor) = (at, at);
                self.show(e, seat);
            }
            'u' => {
                self.is_undoing = true;
                self.go_back(e, seat, true);
                self.rest(e, seat);
            }
            '.' if !self.is_replaying => {
                self.is_undoing = true;
                for _ in 0..count.min(1000) {
                    outcome.replay.extend(self.last_change.iter().cloned());
                }
            }
            _ => {}
        }
        self.clear();
    }

    /// Text in replace mode takes the place of as much of what is there. Returns how much.
    pub fn replaces(&self, e: &Editor, seat: &str, text: &str) -> usize {
        let Some(selection) = e.seats.get(seat).filter(|_| self.mode == Mode::Replace) else {
            return 0;
        };
        let rest = &e.text()[selection.head..e.paragraph(selection.head).end];
        text.chars().count().min(rest.chars().count())
    }
}

/// Put this and the next lines into one.
fn join(e: &mut Editor, seat: &str, count: usize) {
    for _ in 0..count {
        let at = e.seat(seat).head;
        let end = e.paragraph(at).end;
        if end == e.text().len() {
            return;
        }
        let rest = &e.text()[end + 1..e.paragraph(end + 1).end];
        let skipped = rest.len() - rest.trim_start().len();
        let needs_space = !e.text()[..end].ends_with([' ', '\t', '\n'])
            && end > 0
            && !rest[skipped..].is_empty()
            && !rest[skipped..].starts_with(')');
        let space = if needs_space { " " } else { "" };
        e.edit(seat, end..end + 1 + skipped, space);
        e.put_caret(seat, end, false);
    }
}

fn find_letter(
    e: &Editor,
    at: usize,
    find: Find,
    count: usize,
    is_again: bool,
) -> Option<(usize, Reach)> {
    let line = e.paragraph(at);
    let text = e.text();
    let mut to = at;
    for i in 0..count {
        if find.forwards {
            let mut from = next(e, to).min(line.end);
            // It would stay where it is, before the same letter.
            if find.is_till && is_again && i == 0 && char_at(text, from) == Some(find.letter) {
                from = next(e, from).min(line.end);
            }
            to = from + text[from..line.end].find(find.letter)?;
        } else {
            let mut until = to;
            if find.is_till && is_again && i == 0 && char_before(text, to) == Some(find.letter) {
                until = prev(e, to).max(line.start);
            }
            to = line.start + text[line.start..until].rfind(find.letter)?;
        }
    }
    Some(match (find.forwards, find.is_till) {
        (true, true) => (prev(e, to), Reach::Including),
        (true, false) => (to, Reach::Including),
        (false, true) => (next(e, to), Reach::Before),
        (false, false) => (to, Reach::Before),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Test {
        vim: Vim,
        editor: Editor,
        register: Option<Register>,
        copied: Copied,
        yanked: Option<String>,
    }

    impl Test {
        /// `|` is where the caret is.
        fn new(text: &str) -> Self {
            let at = text.find('|').unwrap();
            let mut editor = Editor::new(&text.replace('|', ""), true);
            editor.put_caret("a", at, false);
            Self {
                vim: Vim::default(),
                editor,
                register: None,
                copied: Copied::Nothing,
                yanked: None,
            }
        }

        fn input(&mut self, input: &Input) {
            match input {
                Input::Key(props) => {
                    let e = &mut self.editor;
                    let outcome = self
                        .vim
                        .key(e, "a", props, &mut self.register, &self.copied);
                    self.yanked = outcome.copied.or(self.yanked.take());
                    if !outcome.replay.is_empty() {
                        self.vim.set_replaying(true);
                        outcome.replay.iter().for_each(|i| self.input(i));
                        self.vim.set_replaying(false);
                    }
                    if !outcome.is_handled && self.vim.is_inserting() {
                        match prop(props, "key").unwrap() {
                            "Backspace" => self.editor.delete("a", Step::Character, false),
                            key => self.input(&Input::Text(key.to_owned())),
                        }
                    }
                }
                Input::Text(text) => {
                    self.vim.typed(text);
                    let after = self.vim.replaces(&self.editor, "a", text);
                    self.editor.insert("a", text, 0, after);
                }
            }
        }

        /// Names of keys are in `<>`, with `C-` for Control.
        #[track_caller]
        fn keys(&mut self, keys: &str, expected: &str) {
            let mut rest = keys;
            while let Some(c) = rest.chars().next() {
                let name = rest.strip_prefix('<').and_then(|r| r.split_once('>'));
                let name = name.filter(|(n, _)| n.len() > 1);
                let (key, after) = match name {
                    Some((name, after)) => (name.to_owned(), after),
                    None => (c.to_string(), &rest[c.len_utf8()..]),
                };
                rest = after;
                let (key, ctrl) = match key.strip_prefix("C-") {
                    Some(key) => (key.to_owned(), true),
                    None => (key, false),
                };
                let mut props = vec![Prop::val("key", key.clone())];
                if ctrl {
                    props.push(Prop::flag("mod-ctrl"));
                } else if key.chars().count() == 1 {
                    props.push(Prop::val("text", key));
                }
                self.input(&Input::Key(props));
            }
            let head = self.vim.cursor(&mut self.editor, "a");
            let mut shown = self.editor.text().to_owned();
            shown.insert(head, '|');
            assert_eq!(shown, expected, "after {keys}");
        }
    }

    #[track_caller]
    fn check(before: &str, keys: &str, after: &str) {
        Test::new(before).keys(keys, after);
    }

    #[test]
    fn a_text_that_others_change() {
        let mut t = Test::new("|ab\u{e9}");
        t.keys("vl", "a|b\u{e9}");
        // Such as Cut in the menu
        t.editor.insert("a", "", 0, 0);
        assert_eq!(t.vim.block(&t.editor, "a"), Some(0));
        t.vim.sync(&mut t.editor, "a");
        assert!(!t.vim.is_visual());
        let mut t = Test::new("|abc");
        t.editor.is_read_only = true;
        t.keys("yyp", "|abc");
    }

    #[test]
    fn motions() {
        check("|one two.three", "w", "one |two.three");
        check("|one two.three", "3w", "one two.|three");
        check("|one two.three", "2W", "one two.thre|e");
        check("one two|", "b", "one |two");
        check("|one  two", "e", "on|e  two");
        check("|one  two", "ee", "one  tw|o");
        check("one  t|wo", "ge", "on|e  two");
        check("a\n\n|b", "b", "a\n|\nb");
        check("  o|ne", "0", "|  one");
        check("  on|e", "^", "  |one");
        check("|one\ntwo", "$", "on|e\ntwo");
        check("on|e\ntwo", "l", "on|e\ntwo");
        check("one|x\na\nfour", "jj", "onex\na\nfou|r");
        check("|one\na\nfour", "$jj", "one\na\nfou|r");
        check("a\nb\n  c|", "gg", "|a\nb\n  c");
        check("|a\nb\n  c", "G", "a\nb\n  |c");
        check("|a\nb\nc", "2G", "a\n|b\nc");
        check("|a(b[c]d)e", "%", "a(b[c]d|)e");
        check("a(b[c]d|)e", "%", "a|(b[c]d)e");
        check("|a,b,c", "f,;", "a,b|,c");
        check("|a,b,c", "t,;", "a,|b,c");
        check("a,b,|c", "F,,", "a,b|,c");
        check("|a\nb\n\nc\n\nd", "}}", "a\nb\n\nc\n|\nd");
        check("a\nb\n\nc|", "{", "a\nb\n|\nc");
        check("|foo bar foo", "/foo<Enter>", "foo bar |foo");
        check("|foo bar Foo", "*", "foo bar |Foo");
        check("|foo bar foo foo", "/foo<Enter>nN", "foo bar |foo foo");
        check("a b|", "<C-u>", "|a b");
    }

    #[test]
    fn operators() {
        check("|one two three", "dw", "|two three");
        check("|one two three", "2dw", "|three");
        check("|one two three", "d2w", "|three");
        check("one |two\nthree", "dw", "one| \nthree");
        check("|one two", "cwx<Escape>", "|x two");
        check("a|a b", "cwx<Escape>", "a|x b");
        check("|a b c", "cwx<Escape>", "|x b c");
        check("one |two", "D", "one| ");
        check("a\n|b\nc", "dd", "a\n|c");
        check("a\nb\n|c", "dd", "a\n|b");
        check("|a\nb\nc", "2dd", "|c");
        check("|a\nb\nc", "dj", "|c");
        check("|a\nb", "dG", "|");
        check("a\n  b|c\nd", "ccx<Escape>", "a\n|x\nd");
        check("|a,b", "df,", "|b");
        check("|a,b", "dt,", "|,b");
        check("(a (b|c) d)", "di(", "(a (|) d)");
        check("(a (b|c) d)", "da(", "(a | d)");
        check("say \"o|ne two\" x", "ci\"y<Escape>", "say \"|y\" x");
        check("one t|wo three", "diw", "one | three");
        check("one t|wo three", "daw", "one |three");
        check("one t|wo", "daw", "on|e");
        check("a\nb|\n\nc", "dap", "|c");
        check("a|bc", "gUiw", "|ABC");
        check("a|Bc", "g~~", "a|Bc");
        check("|a\nb", ">>", "    |a\nb");
        check("    |a\nb", "<<", "|a\nb");
        check("|a", "d", "|a");
        check("|ab", "dzx", "|b");
    }

    #[test]
    fn inserting() {
        check("a|b", "ix<Escape>", "a|xb");
        check("a|b", "ax<Escape>", "ab|x");
        check("  a|b", "Ix<Escape>", "  |xab");
        check("|ab", "Ax<Escape>", "ab|x");
        check("  a|b", "ox<Escape>", "  ab\n  |x");
        check("  a|b", "Ox<Escape>", "  |x\n  ab");
        check("|", "3ia<Escape>", "aa|a");
        check("|abc", "Rxy<Escape>", "x|yc");
        check("|abc", "2rx", "x|xc");
        check("|abc", "xp", "b|ac");
        check("a|bc", "Xs-<Escape>", "|-c");
        check("|aB", "~~", "A|b");
        check("|a\n  b\nc", "J", "a| b\nc");
        check("|a\nb\nc", "3J", "a b| c");
    }

    #[test]
    fn registers() {
        check("|a\nb", "yyjp", "a\nb\n|a");
        check("|a\nb", "ddp", "b\n|a");
        check("a\n|b", "ddP", "|b\na");
        check("|one two", "ywwP", "one one| two");
        check("|ab", "yl3p", "aaa|ab");
        let mut t = Test::new("|one two");
        t.keys("yw", "|one two");
        assert_eq!(t.yanked.as_deref(), Some("one "));
        t.copied = Copied::Text("X".into());
        t.keys("p", "o|Xne two");
        t.copied = Copied::Elsewhere;
        t.vim.typed.clear();
        t.keys("p", "oX|ne two");
    }

    #[test]
    fn selecting() {
        check("|one two", "vey", "|one two");
        check("|one two", "ved", "| two");
        check("one |two x", "viwd", "one | x");
        check("|a\nb\nc", "Vjd", "|c");
        check("|a\nb\nc", "vjd", "|\nc");
        check("a|bcd", "vlohd", "|d");
        check("|ab", "vU", "|Ab");
        check("|ab", "v<Escape>x", "|b");
        check("|one two", "vecx<Escape>", "|x two");
        check("|a b", "yiwwviwp", "a |a");
        check("a\n|b\nc", "yyjVp", "a\nb\n|b");
        check("|a\nb\nc", "yyjVp", "a\n|a\nc");
        check("|x\nb\nc", "yljVp", "x\n|x\nc");
        let mut t = Test::new("|one two");
        // As with the pointer
        t.editor.put_caret("a", 4, false);
        t.editor.put_caret("a", 7, true);
        t.keys("d", "one| ");
    }

    #[test]
    fn again_and_back() {
        check("|a b c", "dw.", "|c");
        check("|a b c", "cwx<Escape>w.", "x |x c");
        check("|a\nb", "A!<Escape>j.", "a!\nb|!");
        check("|abcd", "x2.", "|d");
        check("|a b c", "dwdwu", "|b c");
        check("|a b c", "dwdwuu<C-r>", "|b c");
        check("|", "ione two three<Escape>u", "|");
        check("|x", "ione <Backspace>s<Escape>u", "|x");
        check("|a b c d", "dwu.", "|b c d");
        check("|abc def", "vlx.", "|def");
    }

    /// Whatever is typed, nothing panics, and carets stay between characters.
    #[test]
    fn random_keys() {
        let mut seed = 7u32;
        let mut random = move |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        let keys: Vec<char> = "hjklwbeWBE0^$gG{}%fFtT;,nN*/?dcyxXsSDCYJrpPoOiIaAuvVR.<>~ é(\"23p"
            .chars()
            .collect();
        for _ in 0..300 {
            let mut t = Test::new("ein| (tëst) \"a b\"\n\n  👩‍👩‍👧 e\u{301}x {y}\nlast");
            for _ in 0..200 {
                let key = match random(12) {
                    0 => "Escape".to_owned(),
                    1 => "Enter".to_owned(),
                    _ => keys[random(keys.len())].to_string(),
                };
                let mut props = vec![Prop::val("key", key.clone())];
                if key.chars().count() == 1 {
                    props.push(Prop::val("text", key));
                }
                t.input(&Input::Key(props));
                if t.editor.text().len() > 5000 {
                    break;
                }
                let s = &t.editor.seats["a"];
                assert!(t.editor.text().is_char_boundary(s.head));
                assert!(t.editor.text().is_char_boundary(s.anchor));
            }
        }
    }
}
