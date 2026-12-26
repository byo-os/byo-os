//! Markdown, as it is in files, and what a rich text field has instead: `value`, `spans` and
//! `paragraphs`.
//!
//! Each line is a paragraph of the field, and the other way around. What the field can't show, such
//! as tables, pictures and footnotes, stays in the text as it is written, so it is still there when
//! the note is saved. Whatever is written is read again at once, to see whether it means the same,
//! and only gets as many backslashes as that takes.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const CODE: u8 = 16;

/// Names of the styles, as the text field has them
const STYLES: [(u8, &str); 5] = [
    (BOLD, "bold"),
    (ITALIC, "italic"),
    (UNDERLINE, "underline"),
    (STRIKE, "strike"),
    (CODE, "code"),
];

/// What a backslash can be in front of. Others stay, such as those of formulas.
const ESCAPABLE: &str = "\\`*_~[]<>#-+.!";

/// Signs that mean something within a line. Each kind gets backslashes on its own.
const KINDS: [&str; 7] = ["*_", "~", "`", "[]", "\\", "<", "!"];

/// Longer addresses aren't links, and longer tags are text.
const MOST: usize = 8192;

/// How many brackets an address can have in each other
const DEEPEST: usize = 32;

/// In longer lines, there are backslashes everywhere if there have to be any.
const LONG: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Block {
    #[default]
    Plain,
    Heading(u8),
    Bullet,
    Number,
    Quote,
    Code,
}

impl Block {
    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Heading(1) => "heading-1",
            Self::Heading(2) => "heading-2",
            Self::Heading(_) => "heading-3",
            Self::Bullet => "bullet",
            Self::Number => "number",
            Self::Quote => "quote",
            Self::Code => "code",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "heading-1" => Self::Heading(1),
            "heading-2" => Self::Heading(2),
            "heading-3" => Self::Heading(3),
            "bullet" => Self::Bullet,
            "number" => Self::Number,
            "quote" => Self::Quote,
            "code" => Self::Code,
            _ => Self::Plain,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Look {
    pub styles: u8,
    pub link: Option<Rc<str>>,
}

impl Look {
    fn names(&self) -> String {
        let is_on = |(style, _): &&(u8, &str)| self.styles & style != 0;
        let styles = STYLES.iter().filter(is_on);
        let mut names: Vec<String> = styles.map(|(_, name)| (*name).to_owned()).collect();
        names.extend(self.link.as_ref().map(|l| format!("link={l}")));
        names.join(" ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub sign: char,
    pub look: Look,
}

impl Letter {
    fn plain(sign: char) -> Self {
        Self {
            sign,
            look: Look::default(),
        }
    }

    fn is_space(&self) -> bool {
        self.sign.is_whitespace()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub block: Block,
    pub letters: Vec<Letter>,
}

impl Line {
    fn plain(block: Block, text: &str) -> Self {
        Self {
            block,
            letters: text.chars().map(Letter::plain).collect(),
        }
    }

    pub fn text(&self) -> String {
        self.letters.iter().map(|l| l.sign).collect()
    }

    /// Nobody sees how spaces look, and they can't be at the edge of something bold in Markdown.
    fn is_same(&self, other: &Self) -> bool {
        let is_same =
            |(a, b): (&Letter, &Letter)| a.sign == b.sign && (a.is_space() || a.look == b.look);
        self.block == other.block
            && self.letters.len() == other.letters.len()
            && self.letters.iter().zip(&other.letters).all(is_same)
    }
}

/// What a text field has
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rich {
    /// At least one
    pub lines: Vec<Line>,
}

impl Default for Rich {
    fn default() -> Self {
        Self {
            lines: vec![Line::default()],
        }
    }
}

/// How whoever wrote a file does what one can do in several ways
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Habits {
    pub bullet: char,
    pub italic: char,
    /// The last line ends, too.
    pub ends: bool,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            bullet: '-',
            italic: '*',
            ends: true,
        }
    }
}

/// What was used first
#[derive(Default)]
struct Seen {
    bullet: Option<char>,
    italic: Option<char>,
}

/// Those that a text field would replace
fn is_unseen(sign: char) -> bool {
    sign.is_control() && !matches!(sign, '\n' | '\t')
}

impl Rich {
    /// Text without any styles
    pub fn plain(text: &str) -> Self {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.replace(is_unseen, " ");
        let text = text.strip_suffix('\n').unwrap_or(&text);
        let lines = text.split('\n').map(|l| Line::plain(Block::Plain, l));
        Self {
            lines: lines.collect(),
        }
    }

    pub fn from_field(value: &str, spans: &str, paragraphs: &str) -> Self {
        let mut letters: Vec<Letter> = value.chars().map(Letter::plain).collect();
        for span in spans.split(',') {
            let Some((range, names)) = span.trim().split_once(char::is_whitespace) else {
                continue;
            };
            let Some(range) = parse_range(range) else {
                continue;
            };
            let mut look = Look::default();
            for name in names.split_whitespace() {
                let style = STYLES.iter().find(|(_, n)| *n == name);
                look.styles |= style.map_or(0, |(style, _)| *style);
                if let Some(link) = name.strip_prefix("link=") {
                    look.link = Some(link.into());
                }
            }
            let end = range.end.min(letters.len());
            for letter in &mut letters[range.start.min(end)..end] {
                letter.look.styles |= look.styles;
                if look.link.is_some() {
                    letter.look.link.clone_from(&look.link);
                }
            }
        }
        let lines = letters.split(|l| l.sign == '\n');
        let mut lines: Vec<Line> = lines
            .map(|letters| Line {
                block: Block::Plain,
                letters: letters.to_vec(),
            })
            .collect();
        for entry in paragraphs.split(',') {
            let Some((range, name)) = entry.trim().split_once(char::is_whitespace) else {
                continue;
            };
            let one = || range.parse().ok().map(|i: usize| i..i.saturating_add(1));
            let Some(range) = parse_range(range).or_else(one) else {
                continue;
            };
            let block = Block::from_name(name.trim());
            let count = range.end.saturating_sub(range.start);
            for line in lines.iter_mut().skip(range.start).take(count) {
                line.block = block;
                if block == Block::Code {
                    line.letters
                        .iter_mut()
                        .for_each(|l| l.look = Look::default());
                }
            }
        }
        Self { lines }
    }

    pub fn value(&self) -> String {
        let lines: Vec<String> = self.lines.iter().map(Line::text).collect();
        lines.join("\n")
    }

    pub fn spans(&self) -> String {
        let mut all = Vec::new();
        let mut at = 0;
        for line in &self.lines {
            for run in line.letters.chunk_by(|a, b| a.look == b.look) {
                let names = run[0].look.names();
                if !names.is_empty() {
                    all.push(format!("{at}-{} {names}", at + run.len()));
                }
                at += run.len();
            }
            at += 1;
        }
        all.join(", ")
    }

    pub fn paragraphs(&self) -> String {
        let lines = self.lines.iter().enumerate();
        let lines = lines.filter(|(_, l)| l.block != Block::Plain);
        let all: Vec<_> = lines
            .map(|(i, l)| format!("{i} {}", l.block.name()))
            .collect();
        all.join(", ")
    }

    pub fn is_empty(&self) -> bool {
        self.lines
            .iter()
            .all(|l| l.letters.iter().all(Letter::is_space))
    }

    /// For programs that know nothing about styles
    pub fn to_plain(&self) -> String {
        let mut out = String::new();
        let mut number = 0;
        for line in &self.lines {
            number = match line.block {
                Block::Number => number + 1,
                _ => 0,
            };
            let text = line.text();
            let (indent, rest) = split_indent(&text);
            match line.block {
                Block::Bullet => out += &format!("{indent}• {rest}"),
                Block::Number => out += &format!("{indent}{number}. {rest}"),
                _ => out += &text,
            }
            out.push('\n');
        }
        out
    }
}

fn parse_range(range: &str) -> Option<Range<usize>> {
    let (start, end) = range.split_once('-')?;
    Some(start.parse().ok()?..end.parse().ok()?)
}

fn split_indent(line: &str) -> (&str, &str) {
    let rest = line.trim_start_matches([' ', '\t']);
    line.split_at(line.len() - rest.len())
}

// -- Blocks of code -----------------------------------------------------------

/// What starts a block of code: the sign, how many of it, and whether there is nothing else
fn opening(line: &str) -> Option<(char, usize, bool)> {
    let rest = line.trim_start_matches(' ');
    let indent = line.len() - rest.len();
    let sign = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = rest.trim_start_matches(sign);
    let count = rest.len() - info.len();
    let is_right = indent < 4 && count >= 3 && !(sign == '`' && info.contains('`'));
    let is_bare = sign == '`' && indent == 0 && info.trim().is_empty();
    is_right.then_some((sign, count, is_bare))
}

fn closing(line: &str) -> Option<(char, usize)> {
    let (sign, count, _) = opening(line)?;
    let rest = line.trim_start_matches(' ').trim_start_matches(sign);
    rest.trim().is_empty().then_some((sign, count))
}

/// Finds blocks of code in lines.
struct Fences<'a> {
    lines: &'a [&'a str],
    /// The longest end of a block that comes there or later, for each of the signs. So nothing
    /// has to be looked for in vain.
    later: Vec<[usize; 2]>,
}

impl<'a> Fences<'a> {
    fn new(lines: &'a [&'a str]) -> Self {
        let mut later = vec![[0; 2]; lines.len() + 1];
        for (i, line) in lines.iter().enumerate().rev() {
            later[i] = later[i + 1];
            if let Some((sign, count)) = closing(line) {
                let longest = &mut later[i][usize::from(sign == '~')];
                *longest = count.max(*longest);
            }
        }
        Self { lines, later }
    }

    /// The end of a block that starts there, and whether nothing else is said about it
    fn block(&self, at: usize) -> Option<(usize, bool)> {
        let (sign, count, is_bare) = opening(self.lines[at])?;
        if self.later[at + 1][usize::from(sign == '~')] < count {
            return None;
        }
        let is_end = |line: &str| closing(line).is_some_and(|(s, c)| s == sign && c >= count);
        let mut rest = self.lines[at + 1..].iter();
        Some((at + 1 + rest.position(|l| is_end(l))?, is_bare))
    }
}

/// How what is right before a block of code was read
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Other,
    /// Code whose ``` can be seen in the text
    Shown,
    Hidden,
}

/// Whether the ``` have to stay in the text. Otherwise the language that it is in would be lost,
/// or that there are two blocks next to each other.
fn is_shown(is_bare: bool, is_empty: bool, before: Before) -> bool {
    !is_bare || is_empty || before == Before::Hidden
}

// -- Reading ------------------------------------------------------------------

pub fn read(text: &str) -> (Rich, Habits) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.replace(is_unseen, " ");
    let (text, ends) = match text.strip_suffix('\n') {
        Some(text) => (text, true),
        None => (&*text, text.is_empty()),
    };
    let all: Vec<&str> = text.split('\n').collect();
    let fences = Fences::new(&all);
    let mut seen = Seen::default();
    let mut lines: Vec<Line> = Vec::new();
    let mut before = Before::Other;
    let mut number = 0;
    let mut at = 0;
    while at < all.len() {
        if let Some((end, is_bare)) = fences.block(at) {
            let shown = is_shown(is_bare, end == at + 1, before);
            let inside = if shown { at..end + 1 } else { at + 1..end };
            lines.extend(all[inside].iter().map(|l| Line::plain(Block::Code, l)));
            before = if shown { Before::Shown } else { Before::Hidden };
            number = 0;
            at = end + 1;
            continue;
        }
        let line = read_line(all[at], number, &mut seen);
        number = match line.block {
            Block::Number => number + 1,
            _ => 0,
        };
        before = Before::Other;
        lines.push(line);
        at += 1;
    }
    let habits = Habits {
        bullet: seen.bullet.unwrap_or('-'),
        italic: seen.italic.unwrap_or('*'),
        ends,
    };
    (Rich { lines }, habits)
}

/// A line across the page, such as `---` or `* * *`
fn is_rule(line: &str) -> bool {
    let signs: String = line.split_whitespace().collect();
    let first = signs.chars().next();
    signs.len() >= 3
        && first.is_some_and(|f| matches!(f, '-' | '*' | '_') && signs.chars().all(|c| c == f))
}

/// `number` is that of the line before in its list, or 0.
fn read_line(line: &str, number: usize, seen: &mut Seen) -> Line {
    if is_rule(line) {
        return Line::plain(Block::Plain, line);
    }
    for level in 1..=3 {
        let rest = line.strip_prefix(&"###"[..level]);
        if let Some(rest) = rest.and_then(|r| r.strip_prefix(' ')) {
            return Line {
                block: Block::Heading(level as u8),
                letters: inline(rest, seen),
            };
        }
    }
    if let Some(rest) = line.strip_prefix('>') {
        return Line {
            block: Block::Quote,
            letters: inline(rest.strip_prefix(' ').unwrap_or(rest), seen),
        };
    }
    let (indent, rest) = split_indent(line);
    let marker = rest.chars().next().filter(|c| "-*+".contains(*c));
    if let Some(marker) = marker
        && let Some(rest) = rest[1..].strip_prefix(' ')
    {
        seen.bullet.get_or_insert(marker);
        // The field has no lists in lists, so there are spaces before the text instead.
        let mut letters: Vec<Letter> = indent.chars().map(Letter::plain).collect();
        letters.extend(inline(split_indent(rest).1, seen));
        return Line {
            block: Block::Bullet,
            letters,
        };
    }
    // The field counts by itself. Where that would be wrong, the number is text.
    if let Some((digits, rest)) = line.split_once(". ")
        && !digits.is_empty()
        && digits.len() < 10
        && digits.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = digits.parse::<usize>()
        && (n == number + 1 || (n == 1 && number > 0))
    {
        return Line {
            block: Block::Number,
            letters: inline(split_indent(rest).1, seen),
        };
    }
    Line {
        block: Block::Plain,
        letters: inline(line, seen),
    }
}

/// An address as the text field wants it, or `None` if it wouldn't take it.
fn clean_link(link: &str) -> Option<Rc<str>> {
    let scheme = link.split_once(':').map(|(s, _)| s.to_lowercase());
    let is_code = matches!(scheme.as_deref(), Some("javascript" | "data" | "vbscript"));
    // The two mean the same, and only the first is a comma of ours.
    let link = link.replace("%2C", "%2c").replace(',', "%2C");
    (!link.is_empty() && !is_code).then(|| link.into())
}

/// The address of a link, and where the bracket after it is
fn destination(signs: &[char], from: usize) -> Option<(Rc<str>, usize)> {
    let mut depth = 0;
    let mut link = String::new();
    for (i, sign) in signs.iter().enumerate().skip(from).take(MOST) {
        match sign {
            '(' if depth == DEEPEST => return None,
            '(' => depth += 1,
            ')' if depth == 0 => return Some((clean_link(&link)?, i)),
            ')' => depth -= 1,
            '<' | '>' => return None,
            c if c.is_whitespace() || c.is_control() => return None,
            _ => {}
        }
        link.push(*sign);
    }
    None
}

/// Several `*`, `_` or `~` in a row
#[derive(Clone, Copy)]
struct Run {
    sign: char,
    at: usize,
    count: usize,
    opens: bool,
    closes: bool,
}

/// One that something may begin with. `left` are those of it that weren't used yet.
struct Opener {
    run: Run,
    left: usize,
}

fn is_sign(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

impl Run {
    fn new(signs: &[char], at: usize, count: usize) -> Self {
        let sign = signs[at];
        let before = at.checked_sub(1).map_or(' ', |i| signs[i]);
        let after = signs.get(at + count).copied().unwrap_or(' ');
        let (starts, ends) = (!after.is_whitespace(), !before.is_whitespace());
        let mut opens = starts && (!is_sign(after) || !ends || is_sign(before));
        let mut closes = ends && (!is_sign(before) || !starts || is_sign(after));
        if sign == '_' {
            // Not in names such as `a_b_c`
            (opens, closes) = (
                opens && (!closes || is_sign(before)),
                closes && (!opens || is_sign(after)),
            );
        } else if !opens && !closes {
            // Others don't know what is meant by `a**(b)**c`, but the field can have that.
            (opens, closes) = (starts, ends);
        }
        if sign == '~' && count != 2 {
            (opens, closes) = (false, false);
        }
        Self {
            sign,
            at,
            count,
            opens,
            closes,
        }
    }

    /// Whether this one can end what the other begins, as CommonMark has it
    fn fits(&self, opener: &Run) -> bool {
        let is_unclear = opener.closes || self.opens;
        let is_third = (opener.count + self.count).is_multiple_of(3)
            && !(opener.count.is_multiple_of(3) && self.count.is_multiple_of(3));
        opener.sign == self.sign && (self.sign == '~' || !is_unclear || !is_third)
    }

    /// Those with the same number fit the same ones.
    fn class(&self) -> usize {
        let sign = match self.sign {
            '*' => 0,
            '_' => 1,
            _ => 2,
        };
        (sign * 3 + self.count % 3) * 2 + usize::from(self.opens)
    }
}

/// What was found out about the signs of a line
struct Found {
    /// They are markup, and not text.
    is_gone: Vec<bool>,
    /// Where styles begin and end
    styles: Vec<(Range<usize>, u8)>,
    links: Vec<(Range<usize>, Rc<str>)>,
    /// What is in links and so on: nothing can begin in one and end outside.
    groups: Vec<Range<usize>>,
    runs: Vec<Run>,
}

impl Found {
    fn hide(&mut self, range: Range<usize>) {
        self.is_gone[range].fill(true);
    }
}

fn count_from(signs: &[char], at: usize) -> usize {
    signs[at..].iter().take_while(|c| **c == signs[at]).count()
}

/// Nobody could see that something is said about spaces, so it would be lost.
fn has_text(signs: &[char]) -> bool {
    signs.iter().any(|c| !c.is_whitespace())
}

fn starts_with(signs: &[char], at: usize, text: &str) -> bool {
    let mut here = signs[at..].iter();
    text.chars().all(|c| here.next() == Some(&c))
}

/// Where there are exactly that many ` in a row
fn find_ticks(signs: &[char], from: usize, count: usize) -> Option<usize> {
    let mut at = from;
    while at < signs.len() {
        if signs[at] != '`' {
            at += 1;
            continue;
        }
        let here = count_from(signs, at);
        if here == count {
            return Some(at);
        }
        at += here;
    }
    None
}

/// Everything but what is bold, italic or struck
fn find(signs: &[char]) -> Found {
    let mut found = Found {
        is_gone: vec![false; signs.len()],
        styles: Vec::new(),
        links: Vec::new(),
        groups: Vec::new(),
        runs: Vec::new(),
    };
    // Where `[` and `<u>` are that are still open. The flag is for the latter.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut is_underlined = false;
    // Where the last link began
    let mut last_link = None;
    // How many ` in a row don't come any more
    let mut missing = HashSet::new();
    let mut at = 0;
    while at < signs.len() {
        match signs[at] {
            '\\' if signs.get(at + 1).is_some_and(|c| ESCAPABLE.contains(*c)) => {
                found.is_gone[at] = true;
                at += 2;
            }
            '`' => {
                let count = count_from(signs, at);
                let start = at + count;
                let end = match missing.contains(&count) {
                    true => None,
                    false => find_ticks(signs, start, count),
                };
                let Some(end) = end else {
                    missing.insert(count);
                    at = start;
                    continue;
                };
                if signs[start..end].iter().all(|c| c.is_whitespace()) {
                    at = end + count;
                    continue;
                }
                found.hide(at..start);
                found.hide(end..end + count);
                let mut inside = start..end;
                let is_padded = signs[start] == ' ' && signs[end - 1] == ' ';
                if is_padded {
                    found.is_gone[start] = true;
                    found.is_gone[end - 1] = true;
                    inside = start + 1..end - 1;
                }
                found.styles.push((inside, CODE));
                at = end + count;
            }
            '<' if starts_with(signs, at, "<u>") => {
                if !is_underlined {
                    open.push((at, true));
                    is_underlined = true;
                }
                at += 3;
            }
            '<' if starts_with(signs, at, "</u>") => {
                if is_underlined {
                    is_underlined = false;
                    while let Some((start, is_it)) = open.pop() {
                        if is_it && has_text(&signs[start + 3..at]) {
                            found.hide(start..start + 3);
                            found.hide(at..at + 4);
                            found.styles.push((start + 3..at, UNDERLINE));
                            found.groups.push(start + 3..at);
                        }
                        if is_it {
                            break;
                        }
                    }
                }
                at += 4;
            }
            '<' => {
                // Other tags and addresses are text, with all that is in them.
                let is_tag = signs
                    .get(at + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!'));
                let mut rest = signs[at..].iter().take(1000);
                let end = rest.position(|c| *c == '>').filter(|_| is_tag);
                at += end.map_or(1, |end| end + 1);
            }
            '[' => {
                open.push((at, false));
                at += 1;
            }
            ']' => {
                let start = open.pop_if(|(_, is_underline)| !*is_underline);
                let start = start.map(|(start, _)| start);
                let link = start.filter(|_| signs.get(at + 1) == Some(&'('));
                let link = link.and_then(|s| Some((s, destination(signs, at + 2)?)));
                let Some((start, (link, end))) = link else {
                    at += 1;
                    continue;
                };
                let is_escaped = start > 1 && signs[start - 2] == '\\' && found.is_gone[start - 2];
                let is_image = start > 0 && signs[start - 1] == '!' && !is_escaped;
                let has_link = last_link.is_some_and(|l| l > start);
                if !is_image && !has_link && has_text(&signs[start + 1..at]) {
                    found.is_gone[start] = true;
                    found.hide(at..end + 1);
                    found.links.push((start + 1..at, link));
                    found.groups.push(start + 1..at);
                    last_link = Some(start);
                }
                at = end + 1;
            }
            '*' | '_' | '~' => {
                let count = count_from(signs, at);
                found.runs.push(Run::new(signs, at, count));
                at += count;
            }
            _ => at += 1,
        }
    }
    found
}

/// Find out what is bold, italic or struck, as CommonMark says it.
fn match_runs(found: &mut Found) {
    let mut groups = std::mem::take(&mut found.groups);
    groups.sort_by_key(|g| g.start);
    let mut groups = groups.into_iter().peekable();
    // What one is in: where it ends, and how many openers there were before it
    let mut inside: Vec<(usize, usize)> = Vec::new();
    let mut openers: Vec<Opener> = Vec::new();
    // For each class of runs, how many of the openers are known not to fit
    let mut useless = [0; 18];
    let shrink = |openers: &mut Vec<Opener>, useless: &mut [usize; 18], count: usize| {
        openers.truncate(count);
        useless.iter_mut().for_each(|u| *u = count.min(*u));
    };
    for run in std::mem::take(&mut found.runs) {
        loop {
            let group = groups.next_if(|g| g.start <= run.at);
            let now = group.as_ref().map_or(run.at, |g| g.start);
            while let Some((_, count)) = inside.pop_if(|(end, _)| *end <= now) {
                shrink(&mut openers, &mut useless, count);
            }
            let Some(group) = group else { break };
            inside.push((group.end, openers.len()));
        }
        let first = inside.last().map_or(0, |(_, count)| *count);
        let (mut at, mut left) = (run.at, run.count);
        while run.closes && left > 0 {
            let from = first.max(useless[run.class()]);
            let mut candidates = (from..openers.len()).rev();
            let Some(i) = candidates.find(|i| run.fits(&openers[*i].run)) else {
                useless[run.class()] = openers.len();
                break;
            };
            shrink(&mut openers, &mut useless, i + 1);
            let opener = &mut openers[i];
            let count = if opener.left >= 2 && left >= 2 { 2 } else { 1 };
            let start = opener.run.at + opener.left;
            opener.left -= count;
            let style = match (run.sign, count) {
                ('~', _) => STRIKE,
                (_, 2) => BOLD,
                _ => ITALIC,
            };
            if opener.left == 0 {
                shrink(&mut openers, &mut useless, i);
            }
            found.hide(start - count..start);
            found.hide(at..at + count);
            found.styles.push((start..at, style));
            at += count;
            left -= count;
        }
        if run.opens && left > 0 {
            // What was used is at its start, and what is left at its end.
            let run = Run { at, ..run };
            openers.push(Opener { run, left });
        }
    }
}

/// What is in a line, without what comes before it in lists and so on
fn inline(text: &str, seen: &mut Seen) -> Vec<Letter> {
    let signs: Vec<char> = text.chars().collect();
    let mut found = find(&signs);
    match_runs(&mut found);
    // How many more of each style there are from there on
    let mut changes = vec![[0i32; STYLES.len()]; signs.len() + 1];
    for (range, style) in &found.styles {
        let i = style.trailing_zeros() as usize;
        changes[range.start][i] += 1;
        changes[range.end][i] -= 1;
        if *style == ITALIC {
            seen.italic.get_or_insert(signs[range.end]);
        }
    }
    let mut links = found.links.into_iter().peekable();
    let mut depths = [0; STYLES.len()];
    let mut letters = Vec::new();
    for (i, sign) in signs.iter().enumerate() {
        let mut styles = 0;
        for (style, (depth, change)) in depths.iter_mut().zip(changes[i]).enumerate() {
            *depth += change;
            styles |= u8::from(*depth > 0) << style;
        }
        while links.next_if(|(range, _)| range.end <= i).is_some() {}
        let link = links.peek().filter(|(range, _)| range.start <= i);
        if !found.is_gone[i] {
            let link = link.map(|(_, link)| link.clone());
            letters.push(Letter {
                sign: *sign,
                look: Look { styles, link },
            });
        }
    }
    letters
}

// -- Writing ------------------------------------------------------------------

pub fn write(rich: &Rich, habits: Habits) -> String {
    let texts: Vec<String> = rich.lines.iter().map(Line::text).collect();
    // Whether a line that looks like the start of a block of code would become one
    let mut is_closed = vec![false; texts.len() + 1];
    for (i, line) in rich.lines.iter().enumerate().rev() {
        let ends = line.block == Block::Code || closing(&texts[i]).is_some();
        is_closed[i] = is_closed[i + 1] || ends;
    }
    let mut out: Vec<String> = Vec::new();
    let mut number = 0;
    let mut at = 0;
    while at < texts.len() {
        let line = &rich.lines[at];
        if line.block == Block::Code {
            let count = rich.lines[at..]
                .iter()
                .take_while(|l| l.block == Block::Code)
                .count();
            let code: Vec<&str> = texts[at..at + count].iter().map(String::as_str).collect();
            write_code(&code, &mut out);
            number = 0;
            at += count;
            continue;
        }
        out.push(write_line(line, number, habits, is_closed[at + 1]));
        number = match line.block {
            Block::Number => number + 1,
            _ => 0,
        };
        at += 1;
    }
    let mut out = out.join("\n");
    if habits.ends && !out.is_empty() {
        out.push('\n');
    }
    out
}

/// Lines of code, some of which can already have their ``` around them
fn write_code(code: &[&str], out: &mut Vec<String>) {
    let fences = Fences::new(code);
    let mut before = Before::Other;
    let mut at = 0;
    while at < code.len() {
        let end = fences.block(at);
        let end = end.filter(|(end, is_bare)| is_shown(*is_bare, *end == at + 1, before));
        if let Some((end, _)) = end {
            out.extend(code[at..=end].iter().map(|l| (*l).to_owned()));
            before = Before::Shown;
            at = end + 1;
            continue;
        }
        let rest = (at + 1..code.len()).find(|i| fences.block(*i).is_some());
        let inside = &code[at..rest.unwrap_or(code.len())];
        // They have to be longer than any in it.
        let longest = inside.iter().map(|l| {
            let l = l.trim_start_matches(' ');
            l.len() - l.trim_start_matches('`').len()
        });
        let fence = "`".repeat(longest.max().map_or(3, |l| (l + 1).max(3)));
        out.push(fence.clone());
        out.extend(inside.iter().map(|l| (*l).to_owned()));
        out.push(fence);
        before = Before::Hidden;
        at += inside.len();
    }
}

/// The same line, with the links as they are once they were written and read again
fn with_links(line: &Line) -> Line {
    let mut line = line.clone();
    let mut last: Option<(Rc<str>, Option<Rc<str>>)> = None;
    for look in line.letters.iter_mut().map(|l| &mut l.look) {
        let Some(link) = look.link.take() else {
            continue;
        };
        let known = last.take().filter(|(from, _)| *from == link);
        let (from, to) = known.unwrap_or_else(|| {
            let to = clean_link(&write_link(&link));
            (link, to)
        });
        look.link.clone_from(&to);
        last = Some((from, to));
    }
    line
}

/// `is_closed` says that this mustn't look like the start of a block of code.
fn write_line(line: &Line, number: usize, habits: Habits, is_closed: bool) -> String {
    let line = &with_links(line);
    let is_indent = |l: &&Letter| matches!(l.sign, ' ' | '\t');
    let indent = line.letters.iter().take_while(is_indent).count();
    let (start, letters) = match line.block {
        Block::Heading(level) => (format!("{} ", "#".repeat(level.into())), &line.letters[..]),
        Block::Bullet => {
            let indent: String = line.letters[..indent].iter().map(|l| l.sign).collect();
            let letters = &line.letters[line.letters.len().min(indent.len())..];
            (format!("{indent}{} ", habits.bullet), letters)
        }
        // A space before the text would be lost anyway.
        Block::Number => (format!("{}. ", number + 1), &line.letters[indent..]),
        Block::Quote if line.letters.is_empty() => (">".to_owned(), &line.letters[..]),
        Block::Quote => ("> ".to_owned(), &line.letters[..]),
        _ => (String::new(), &line.letters[..]),
    };
    let mut expected = line.clone();
    if line.block == Block::Number {
        expected.letters.drain(..indent);
    }
    let try_all = |letters: &[Letter], expected: &Line| {
        let other = if habits.italic == '*' { '_' } else { '*' };
        let present = (0..KINDS.len()).filter(|i| {
            let is_it = |l: &Letter| KINDS[*i].contains(l.sign);
            letters.iter().any(is_it)
        });
        let present = present.fold(0u8, |all, i| all | (1 << i));
        // Those with the fewest first
        let mut sets: Vec<u8> = match letters.len() > LONG {
            true => vec![0, present],
            false => (0..=present).filter(|s| s & !present == 0).collect(),
        };
        sets.sort_by_key(|s| s.count_ones());
        sets.dedup();
        for italic in [habits.italic, other] {
            for escapes in &sets {
                for has_lead in [false, true] {
                    let text = start.clone() + &render(letters, *escapes, has_lead, italic);
                    let is_fence = is_closed && opening(&text).is_some();
                    let again = read_line(&text, number, &mut Seen::default());
                    if !is_fence && again.is_same(expected) {
                        return Some(text);
                    }
                }
            }
        }
        None
    };
    if let Some(text) = try_all(letters, &expected) {
        return text;
    }
    // Some styles can't be next to each other. The text matters more.
    let plain =
        |all: &[Letter]| -> Vec<Letter> { all.iter().map(|l| Letter::plain(l.sign)).collect() };
    expected.letters = plain(&expected.letters);
    let letters = plain(letters);
    try_all(&letters, &expected)
        .unwrap_or_else(|| start.clone() + &render(&letters, u8::MAX, true, habits.italic))
}

#[derive(Clone, PartialEq, Eq)]
enum Tag {
    Link(Rc<str>),
    Style(u8),
}

impl Tag {
    /// Those of something, but not whether it is code, which can't have any others in it
    fn all(look: &Look) -> Vec<Self> {
        let link = look.link.clone().map(Self::Link);
        let styles = [UNDERLINE, STRIKE, BOLD, ITALIC];
        let styles = styles.into_iter().filter(|s| look.styles & s != 0);
        link.into_iter().chain(styles.map(Self::Style)).collect()
    }

    fn is_in(&self, look: &Look) -> bool {
        match self {
            Self::Link(link) => look.link.as_ref() == Some(link),
            Self::Style(style) => look.styles & style != 0,
        }
    }

    fn write(&self, is_end: bool, italic: char, out: &mut String) {
        match (self, is_end) {
            (Self::Link(_), false) => out.push('['),
            (Self::Link(link), true) => *out += &format!("]({})", write_link(link)),
            (Self::Style(UNDERLINE), false) => *out += "<u>",
            (Self::Style(UNDERLINE), true) => *out += "</u>",
            (Self::Style(STRIKE), _) => *out += "~~",
            (Self::Style(BOLD), _) => *out += "**",
            (Self::Style(_), _) => out.push(italic),
        }
    }
}

fn write_link(link: &str) -> String {
    let link = link.replace("%2C", ",");
    let link = link.replace('<', "%3C").replace('>', "%3E");
    let mut depth = 0i32;
    let is_right = link.chars().all(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        (0..=DEEPEST as i32).contains(&depth)
    });
    match is_right && depth == 0 {
        true => link,
        false => link.replace('(', "%28").replace(')', "%29"),
    }
}

/// The sign that a backslash has to be at for a line not to become a list and so on
fn lead_of(letters: &[Letter]) -> Option<usize> {
    let first = letters.iter().position(|l| !l.is_space())?;
    let digits = letters[first..].iter();
    let digits = digits.take_while(|l| l.sign.is_ascii_digit()).count();
    let lead = letters.get(first + digits)?;
    ESCAPABLE.contains(lead.sign).then_some(first + digits)
}

/// A line without its start. `escapes` are the kinds of signs that get a backslash.
fn render(letters: &[Letter], escapes: u8, has_lead: bool, italic: char) -> String {
    let lead = lead_of(letters).filter(|_| has_lead);
    let mut out = String::new();
    let mut open: Vec<Tag> = Vec::new();
    // What is bold can't begin or end with a space, so those are written once one knows what follows.
    let mut spaces = String::new();
    let mut at = 0;
    while at < letters.len() {
        let letter = &letters[at];
        if letter.is_space() {
            spaces.push(letter.sign);
            at += 1;
            continue;
        }
        let is_code = letter.look.styles & CODE != 0;
        let mut end = at + 1;
        let mut next = end;
        while let Some(l) = letters.get(next) {
            match l.is_space() {
                true if is_code => next += 1,
                false if l.look == letter.look => {
                    next += 1;
                    end = next;
                }
                _ => break,
            }
        }
        let keep = open.iter().take_while(|t| t.is_in(&letter.look)).count();
        for tag in open.drain(keep..).rev() {
            tag.write(true, italic, &mut out);
        }
        out += &std::mem::take(&mut spaces);
        let mut new = Tag::all(&letter.look);
        new.retain(|t| !open.contains(t));
        if new.len() > 1 {
            // What goes on for longer is around the others.
            let length = |tag: &Tag| {
                let mut rest = letters[at..].iter();
                rest.position(|l| !l.is_space() && !tag.is_in(&l.look))
                    .unwrap_or(letters.len())
            };
            new.sort_by_cached_key(|t| std::cmp::Reverse(length(t)));
        }
        for tag in new {
            tag.write(false, italic, &mut out);
            open.push(tag);
        }
        if is_code {
            let code: String = letters[at..end].iter().map(|l| l.sign).collect();
            out += &write_ticks(&code);
        } else {
            for (i, letter) in letters[at..end].iter().enumerate() {
                let kind = KINDS.iter().position(|k| k.contains(letter.sign));
                let is_escaped = kind.is_some_and(|k| escapes & (1 << k) != 0);
                if is_escaped || lead == Some(at + i) {
                    out.push('\\');
                }
                out.push(letter.sign);
            }
        }
        at = end;
    }
    for tag in open.iter().rev() {
        tag.write(true, italic, &mut out);
    }
    out + &spaces
}

/// Code within a line, between more ` than there are in it
fn write_ticks(code: &str) -> String {
    let runs = code.split(|c| c != '`').map(str::len);
    let ticks = "`".repeat(runs.max().unwrap_or(0) + 1);
    let is_near = code.starts_with('`') || code.ends_with('`');
    let space = if is_near { " " } else { "" };
    format!("{ticks}{space}{code}{space}{ticks}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What was read as a field has it
    fn field(text: &str) -> (String, String, String) {
        let (rich, _) = read(text);
        (rich.value(), rich.spans(), rich.paragraphs())
    }

    fn written(value: &str, spans: &str, paragraphs: &str) -> String {
        let rich = Rich::from_field(value, spans, paragraphs);
        let text = write(&rich, Habits::default());
        let (again, _) = read(&text);
        assert_eq!(again.value(), rich.value(), "{text}");
        assert_eq!(again.paragraphs(), rich.paragraphs(), "{text}");
        text
    }

    #[track_caller]
    fn stays(text: &str) {
        let (rich, habits) = read(text);
        assert_eq!(write(&rich, habits), text);
    }

    #[track_caller]
    fn is_text(text: &str) {
        assert_eq!(field(text), (text.to_owned(), String::new(), String::new()));
        stays(text);
    }

    #[test]
    fn styles() {
        let (value, spans, paragraphs) =
            field("# Title\nSome **bold**, *thin* and ***both***\n~~no~~ `x*y*` <u>line</u>\n");
        assert_eq!(value, "Title\nSome bold, thin and both\nno x*y* line");
        assert_eq!(paragraphs, "0 heading-1");
        assert_eq!(
            spans,
            "11-15 bold, 17-21 italic, 26-30 bold italic, 31-33 strike, 34-38 code, 39-43 underline"
        );
        let (value, spans, _) = field("a [b **c**](https://x.org/a,b_(c)) d");
        assert_eq!(value, "a b c d");
        let link = "link=https://x.org/a%2Cb_(c)";
        assert_eq!(spans, format!("2-4 {link}, 4-5 bold {link}"));
    }

    #[test]
    fn paragraphs() {
        let (value, spans, paragraphs) =
            field("## A\n- b\n  - c\n- [ ] d\n1. e\n2. *f*\n> g\n>\n```\n*h*\n\n```\ni");
        assert_eq!(value, "A\nb\n  c\n[ ] d\ne\nf\ng\n\n*h*\n\ni");
        assert_eq!(spans, "16-17 italic");
        assert_eq!(
            paragraphs,
            "0 heading-2, 1 bullet, 2 bullet, 3 bullet, 4 number, 5 number, 6 quote, 7 quote, \
             8 code, 9 code"
        );
    }

    #[test]
    fn files_of_others_stay_as_they_are() {
        stays(
            "Title\n=====\n\n| a | b |\n|---|:-:|\n| **x** | y\\|z |\n\n![A *cat*](cat_1.png \"Cat\")\n\
             Text[^1] with [a][ref] and <https://x.org/*a*>  \nand <span class=\"a_b\">more</span>.\n\n\
             [^1]: A footnote\n[ref]: https://x.org\n\n***\n\n#### Four\n\n\
             ```rust\nlet a = \"**b**\";\n```\n~~~\ncode\n~~~\n\n    indented *code\n\n$$ \\frac{a}{b} \\(x\\) $$\n\
             - [x] done\n- [ ] not\n\n5. five\n6. six\n\n#tag 2 * 3 * 4 a_b_c ``a`b``\n",
        );
        stays("* one\n* _two_\n    * three\n");
        stays("no end");
        stays("");
        stays("```\na\n```\n```\nb\n```\n");
        stays("```\n```\n");
        stays("```\nnever ends\n");
    }

    #[test]
    fn what_is_not_known_is_text() {
        for text in [
            "![a](b)",
            "[a](javascript:x)",
            "[a](b \"title\")",
            "[](a)",
            "[ ](a)",
            "<u></u>",
            "` `",
            "** a **",
            "a_b_c",
            "~sub~ ~~~three",
            "#### four",
            "#tag",
            "-- a",
            "3. three",
            "---",
            "* * *",
            "a \\(b\\)",
            "<b>c</b>",
            "[a]: https://x.org",
            "2 < 3 > 1 & 4",
        ] {
            is_text(text);
        }
    }

    #[test]
    fn signs_that_someone_has_typed() {
        assert_eq!(written("2*3*4", "", ""), "2\\*3*4\n");
        assert_eq!(written("2 * 3", "", ""), "2 * 3\n");
        assert_eq!(written("- a", "", ""), "\\- a\n");
        assert_eq!(written("1. a", "", ""), "1\\. a\n");
        assert_eq!(written("# a", "", ""), "\\# a\n");
        assert_eq!(written("> a", "", ""), "\\> a\n");
        assert_eq!(written("- -", "", "0 bullet"), "- \\- -\n");
        assert_eq!(written("[a](b)", "", ""), "\\[a](b)\n");
        assert_eq!(written("a!b", "2-3 link=x", ""), "a\\![b](x)\n");
        assert_eq!(written("```\na\n```", "", ""), "\\```\na\n```\n");
        assert_eq!(written("\\*", "", ""), "\\\\*\n");
        assert_eq!(written("<u>a</u>", "", ""), "\\<u>a</u>\n");
    }

    #[test]
    fn styles_next_to_each_other() {
        // Spaces can't be at the edge.
        assert_eq!(written("a b c", "0-2 bold", ""), "**a** b c\n");
        assert_eq!(written("abc", "1-2 bold", ""), "a**b**c\n");
        let text = written("one two three", "0-7 bold, 4-13 italic", "");
        assert_eq!(text, "**one *two*** *three*\n");
        assert_eq!(field(&text).0, "one two three");
        let text = written("one two", "0-7 link=https://x.org/a%2Cb, 4-7 bold", "");
        assert_eq!(text, "[one **two**](https://x.org/a,b)\n");
        let text = written("a`b", "0-3 code", "");
        assert_eq!(text, "``a`b``\n");
        let text = written("a", "0-1 link=x)y", "");
        assert_eq!(text, "[a](x%29y)\n");
    }

    #[test]
    fn blocks_of_code() {
        assert_eq!(
            written("a\n\nb", "", "0 code, 1 code"),
            "```\na\n\n```\nb\n"
        );
        assert_eq!(written("", "", "0 code"), "```\n\n```\n");
        assert_eq!(
            written("```\na\n```", "", "0-3 code"),
            "````\n```\na\n```\n````\n"
        );
        let all = "a\n```rust\nb\n```\nc";
        let text = written(all, "", "0-5 code");
        assert_eq!(text, "```\na\n```\n```rust\nb\n```\n```\nc\n```\n");
    }

    #[test]
    fn only_the_text() {
        let (rich, _) = read("# A\n- **b**\n1. c\n2. d\n");
        assert_eq!(rich.to_plain(), "A\n• b\n1. c\n2. d\n");
        let text = "1. a *b*\r\n# c";
        let (rich, _) = read(&write(&Rich::plain(text), Habits::default()));
        assert_eq!(rich.value(), "1. a *b*\n# c");
        assert_eq!(rich.paragraphs(), "");
    }

    /// The same numbers each time
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) as usize % below
        }
    }

    const PARTS: [&str; 28] = [
        "a", "b", " ", "*", "**", "_", "`", "```", "~~", "~", "[", "]", "(", ")", "](x)", "\\",
        "<u>", "</u>", "!", "# ", "- ", "> ", "1. ", "\n", "\n", "\t", "é", "日",
    ];

    #[test]
    fn no_text_is_ever_lost() {
        let mut dice = Dice(7);
        let links = ["", "", "", "link=x", "link=https://x.org/a%2C(b"];
        for _ in 0..4000 {
            let count = dice.roll(24);
            let value: String = (0..count).map(|_| PARTS[dice.roll(PARTS.len())]).collect();
            let spans: Vec<_> = (0..dice.roll(5))
                .map(|_| {
                    let from = dice.roll(20);
                    let to = from + dice.roll(12);
                    let style = STYLES[dice.roll(5)].1;
                    format!("{from}-{to} {style} {}", links[dice.roll(5)])
                })
                .collect();
            let mut paragraphs = Vec::new();
            let mut lines: Vec<String> = value.split('\n').map(str::to_owned).collect();
            for (i, line) in lines.iter_mut().enumerate() {
                let all = [
                    "plain",
                    "plain",
                    "heading-1",
                    "heading-3",
                    "bullet",
                    "number",
                    "quote",
                    "code",
                ];
                let block = all[dice.roll(all.len())];
                paragraphs.push(format!("{i} {block}"));
                if block == "number" {
                    *line = line.trim_start_matches([' ', '\t']).to_owned();
                }
            }
            let rich = Rich::from_field(&value, &spans.join(", "), &paragraphs.join(", "));
            let text = write(&rich, Habits::default());
            let (again, habits) = read(&text);
            assert_eq!(again.value(), lines.join("\n"), "{rich:?} as {text:?}");
            assert_eq!(again.paragraphs(), rich.paragraphs(), "{text:?}");
            // What was read once can be written and read for ever.
            let (once_more, _) = read(&write(&again, habits));
            assert_eq!(once_more.value(), again.value(), "{text:?}");
        }
    }

    #[test]
    fn hostile_input() {
        let start = std::time::Instant::now();
        for part in [
            "*a ",
            "**a",
            "[",
            "[a](",
            "`",
            "a``b```c`",
            "<u>",
            "<a",
            "_a*",
            "~~a",
            "](",
            "\\",
            "```a\n",
            "~~~\n````x\n",
            "> ",
            "*a_b**",
            "[a](b",
            "- ",
        ] {
            let text = part.repeat(100_000 / part.len());
            let (rich, habits) = read(&text);
            let (again, _) = read(&write(&rich, habits));
            assert_eq!(again.value(), rich.value(), "{part:?}");
        }
        // Tests aren't optimized, but this would take hours if it were quadratic.
        assert!(start.elapsed().as_secs() < 60);
        read("\0\u{1b}[31m\u{feff}\u{202e}");
    }
}
