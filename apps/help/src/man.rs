//! What `man` writes, made into a page: headings, paragraphs, options and examples.
//!
//! `man` is told that lines can be very long, so each paragraph is one line, and we can wrap it ourselves. How far a line is
//! moved to the right says what it belongs to.

use std::ops::Range;

use byo_kit::markdown::{BOLD, ITALIC, Rich};

use crate::content::{Kind, Piece};

/// How long lines can be. Some versions don't care, and wrap them earlier.
pub const WIDTH: usize = 10_000;

/// Headings of parts of a section are this far in at most, and text further.
const DEEPEST_HEADING: usize = 4;

/// Longer names of options have their text below them anyway.
const LONGEST_TAG: usize = 48;

/// What a character is written with, and the number of the address that it leads to, or 0
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    c: char,
    style: u8,
    link: usize,
}

/// A line without what is before it
#[derive(Debug, Clone, PartialEq)]
struct Line {
    indent: usize,
    cells: Vec<Cell>,
}

impl Line {
    fn text(&self) -> String {
        self.cells.iter().map(|c| c.c).collect()
    }

    fn is_styled(&self) -> bool {
        self.cells.first().is_some_and(|c| c.style != 0)
    }

    fn has_style(&self) -> bool {
        self.cells.iter().any(|c| c.style != 0)
    }

    /// Where there are several spaces, which paragraphs only have after a sentence
    fn gaps(&self) -> Vec<Range<usize>> {
        let mut gaps = Vec::new();
        let mut from = None;
        for (i, cell) in self.cells.iter().enumerate() {
            match (cell.c == ' ', from) {
                (true, None) => from = Some(i),
                (false, Some(start)) => {
                    let ends_sentence = start > 0 && ".!?:)".contains(self.cells[start - 1].c);
                    if i - start > 2 || (i - start == 2 && !ends_sentence) {
                        gaps.push(start..i);
                    }
                    from = None;
                }
                _ => {}
            }
        }
        gaps
    }

    fn part(&self, range: Range<usize>) -> Self {
        Self {
            indent: self.indent + range.start,
            cells: self.cells[range].to_vec(),
        }
    }
}

// -- Characters ---------------------------------------------------------------

/// Read escape sequences, and letters that were typed over each other, as on a typewriter.
fn lines(text: &str) -> (Vec<Line>, Vec<String>) {
    let mut lines = Vec::new();
    let mut links = Vec::new();
    let mut cells: Vec<Cell> = Vec::new();
    let (mut style, mut link) = (0, 0);
    let mut over: Option<Cell> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                lines.push(line(std::mem::take(&mut cells)));
                over = None;
            }
            '\x08' => over = cells.pop(),
            '\t' => {
                let count = 8 - cells.len() % 8;
                cells.extend((0..count).map(|_| Cell {
                    c: ' ',
                    style: 0,
                    link: 0,
                }));
            }
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut inside = String::new();
                    let end = loop {
                        match chars.next() {
                            Some(c) if ('\x40'..='\x7e').contains(&c) => break Some(c),
                            Some(c) => inside.push(c),
                            None => break None,
                        }
                    };
                    if end == Some('m') {
                        style = styled(style, &inside);
                    }
                }
                Some(']') => {
                    let mut inside = String::new();
                    while let Some(c) = chars.next() {
                        match c {
                            '\x07' => break,
                            '\x1b' => {
                                chars.next();
                                break;
                            }
                            c => inside.push(c),
                        }
                    }
                    // `8;parameters;address`
                    if let Some(rest) = inside.strip_prefix("8;") {
                        let address = rest.split_once(';').map_or("", |(_, a)| a);
                        link = 0;
                        if !address.is_empty() {
                            links.push(address.to_owned());
                            link = links.len();
                        }
                    }
                }
                _ => {}
            },
            // A place where a word could end, but doesn't
            '\u{ad}' | '\u{200b}' => {}
            c if c.is_control() => {}
            c => {
                let c = match c {
                    '\u{a0}' => ' ',
                    // One has to be able to copy options.
                    '\u{2010}' | '\u{2212}' => '-',
                    c => c,
                };
                let old = over.take();
                let style = match old {
                    Some(old) if old.c == c => old.style | BOLD,
                    Some(old) if old.c == '_' => old.style | ITALIC,
                    _ => style,
                };
                cells.push(Cell { c, style, link });
            }
        }
    }
    if !cells.is_empty() {
        lines.push(line(cells));
    }
    (lines, links)
}

fn line(mut cells: Vec<Cell>) -> Line {
    while cells.last().is_some_and(|c| c.c == ' ') {
        cells.pop();
    }
    let indent = cells.iter().take_while(|c| c.c == ' ').count();
    cells.drain(..indent);
    Line { indent, cells }
}

fn styled(mut style: u8, codes: &str) -> u8 {
    for code in codes.split(';') {
        match code {
            "" | "0" => style = 0,
            "1" => style |= BOLD,
            "22" => style &= !BOLD,
            // Both stand for what is a name or a place for something else.
            "3" | "4" => style |= ITALIC,
            "23" | "24" => style &= !ITALIC,
            _ => {}
        }
    }
    style
}

// -- Text ---------------------------------------------------------------------

fn add(rich: &mut Rich, cells: &[Cell], links: &[String]) {
    let from = rich.text.chars().count();
    for (i, cell) in cells.iter().enumerate() {
        let at = from + i;
        rich.text.push(cell.c);
        if cell.style != 0 {
            match rich.spans.last_mut() {
                Some((range, style)) if *style == cell.style && range.end == at => {
                    range.end = at + 1;
                }
                _ => rich.spans.push((at..at + 1, cell.style)),
            }
        }
        if let Some(address) = cell.link.checked_sub(1).and_then(|l| links.get(l)) {
            match rich.links.last_mut() {
                Some((range, old)) if *old == *address && range.end == at => range.end = at + 1,
                _ => rich.links.push((at..at + 1, address.clone())),
            }
        }
    }
}

/// Several lines, each at its own place
fn block(lines: &[Line], base: usize, links: &[String]) -> Rich {
    let mut rich = Rich::default();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            rich.text.push('\n');
        }
        rich.text += &" ".repeat(line.indent.saturating_sub(base));
        add(&mut rich, &line.cells, links);
    }
    finish(rich)
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || "_.:+-@[".contains(c)
}

/// Whether something can be a section, such as `3pm`
pub fn is_section(text: &str) -> bool {
    let mut chars = text.chars();
    let first = chars.next();
    first.is_some_and(|c| c.is_ascii_digit() && c != '0' || matches!(c, 'n' | 'l'))
        && text.len() <= 8
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Other pages that are mentioned, as `ls(1)`, and addresses of websites
fn finish(mut rich: Rich) -> Rich {
    let chars: Vec<char> = rich.text.chars().collect();
    let mut found: Vec<(Range<usize>, String)> = Vec::new();
    for (open, _) in chars.iter().enumerate().filter(|(_, c)| **c == '(') {
        let inside: String = chars[open + 1..]
            .iter()
            .take(9)
            .take_while(|c| **c != ')')
            .collect();
        let end = open + 1 + inside.chars().count();
        if chars.get(end) != Some(&')') || !is_section(&inside) || inside == "n" || inside == "l" {
            continue;
        }
        let before = chars[..open].iter().rev();
        let count = before.take_while(|c| is_name_char(**c)).count();
        let name: String = chars[open - count..open].iter().collect();
        let name = name.trim_start_matches(['-', '.', ':', '+']);
        if name.chars().any(char::is_alphabetic) {
            let start = open - name.chars().count();
            found.push((start..end + 1, format!("man:{name}({inside})")));
        }
    }
    let text = &rich.text;
    for start in ["https://", "http://"] {
        for (byte, _) in text.match_indices(start) {
            let address: &str = text[byte..]
                .split(|c: char| c.is_whitespace() || "<>\"'`".contains(c))
                .next()
                .unwrap_or_default();
            let mut address = address.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if !address.contains('(') {
                address = address.trim_end_matches([')', '.']);
            }
            if address.len() > start.len() {
                let from = text[..byte].chars().count();
                let range = from..from + address.chars().count();
                found.push((range, address.to_owned()));
            }
        }
    }
    let is_free = |range: &Range<usize>| {
        let mut links = rich.links.iter();
        !links.any(|(r, _)| r.start < range.end && range.start < r.end)
    };
    found.retain(|(range, _)| is_free(range));
    rich.links.extend(found);
    rich.links.sort_by_key(|(range, _)| range.start);
    rich
}

// -- Lines --------------------------------------------------------------------

fn width(line: &Line) -> usize {
    line.indent + line.cells.len()
}

/// The first and last line say which page it is and how old, with much space between that.
fn without_edges(mut lines: Vec<Line>) -> Vec<Line> {
    let is_empty = |line: &Line| line.cells.is_empty();
    let is_edge = |line: &Line| {
        // `LS(1)` alone, if there is nothing else to say
        let text = line.text();
        let is_name = text.ends_with(')') && !text.contains(' ') && text.contains('(');
        let is_wide = line.gaps().iter().any(|g| g.len() > 2);
        line.indent > 200 || line.indent == 0 && (is_wide || is_name)
    };
    if let Some(first) = lines.iter().position(|l| !is_empty(l))
        && is_edge(&lines[first])
    {
        lines.drain(..=first);
    }
    if let Some(last) = lines.iter().rposition(|l| !is_empty(l))
        && is_edge(&lines[last])
    {
        lines.truncate(last);
    }
    lines
}

/// If the lines weren't as long as they could be, put those of a paragraph together again.
fn unwrapped(lines: Vec<Line>) -> Vec<Line> {
    let widest = lines.iter().map(width).max().unwrap_or(0);
    if widest < 50 {
        return lines;
    }
    let mut out: Vec<Line> = Vec::new();
    // Whether the last one goes on in the next
    let mut goes_on = false;
    for line in lines {
        let is_full = width(&line) + 14 > widest && line.gaps().len() < 2;
        // What comes after the name of an option goes on below itself.
        let start = |l: &Line| split(l).map_or(l.indent, |(_, rest, _)| rest.indent);
        match out.last_mut() {
            Some(last) if goes_on && !line.cells.is_empty() && line.indent == start(last) => {
                let space = Cell {
                    c: ' ',
                    style: 0,
                    link: 0,
                };
                last.cells.push(space);
                last.cells.extend(line.cells);
            }
            _ => out.push(line),
        }
        goes_on = is_full;
    }
    out
}

fn is_bullet(text: &str) -> bool {
    let is_number = |text: &str| {
        let digits = text.trim_end_matches(['.', ')']);
        digits.len() < text.len()
            && digits.len() < 4
            && !digits.is_empty()
            && digits.chars().all(|c| c.is_ascii_digit())
    };
    matches!(
        text,
        "•" | "·" | "*" | "-" | "o" | "◦" | "–" | "—" | "∙" | "+"
    ) || is_number(text)
}

/// An option, a bullet or so, and what comes after it in the same line. Also says whether it is a bullet.
fn split(line: &Line) -> Option<(Line, Line, bool)> {
    let part = |end: usize, from: usize| {
        let tag = line.part(0..end);
        let rest = line.part(from..line.cells.len());
        let is_mark = !tag.is_styled() && is_bullet(&tag.text());
        (tag, rest, is_mark)
    };
    let space = line.cells.iter().position(|c| c.c == ' ')?;
    let first = line.part(0..space);
    if !first.is_styled() && is_bullet(&first.text()) {
        let after = &line.cells[space..];
        let from = space + after.iter().take_while(|c| c.c == ' ').count();
        return Some(part(space, from));
    }
    if let [gap, rest @ ..] = &line.gaps()[..] {
        // With more of them, it is a table.
        let is_one = gap.end <= LONGEST_TAG && rest.iter().all(|g| g.len() == 2);
        return is_one.then(|| part(gap.start, gap.end));
    }
    if line.cells[0].c != '-' || !line.is_styled() {
        return None;
    }
    // One that leaves only one space until where the text starts, which depends on the program
    [7, 8].into_iter().find_map(|at: usize| {
        let after = line.cells.get(at)?;
        let is_between = line.cells[at - 1].c == ' ' && after.c != ' ' && after.style == 0;
        let mut tag = line.cells[..at - 1].iter();
        let is_name = tag.all(|c| c.style != 0 || !c.c.is_alphanumeric());
        (is_between && is_name).then(|| part(at - 1, at))
    })
}

fn has_boxes(line: &Line) -> bool {
    let is_box = |c: &Cell| ('\u{2500}'..='\u{257f}').contains(&c.c);
    // Older versions draw tables with what there is on a typewriter.
    let is_old = |c: char| {
        line.cells.first().is_some_and(|f| f.c == c) && line.cells.last().is_some_and(|l| l.c == c)
    };
    line.cells.iter().any(is_box) || line.cells.len() > 2 && (is_old('|') || is_old('+'))
}

fn is_rule(line: &Line) -> bool {
    let is_line = |c: &Cell| matches!(c.c, '─' | '-' | '_' | '━');
    line.cells.len() >= 20 && line.cells.iter().all(is_line)
}

/// With three columns or more, and much space between them
fn has_columns(line: &Line) -> bool {
    line.gaps().iter().filter(|g| g.len() > 2).count() > 1
}

fn is_sentence(line: &Line) -> bool {
    let text = line.text();
    text.ends_with('.') && text.starts_with(char::is_uppercase)
}

fn is_command(line: &Line) -> bool {
    let text = line.text();
    text.starts_with("$ ") || text.starts_with("# ") || text.starts_with("% ")
}

/// Longer lines are what someone wrote to be read, and not code.
const LONGEST_CODE: usize = 110;

struct Reader<'a> {
    links: &'a [String],
    pieces: Vec<Piece>,
    /// The section says how to call it.
    is_synopsis: bool,
    /// How far text is moved to the right that isn't
    base: usize,
}

impl Reader<'_> {
    fn put(&mut self, kind: Kind, indent: usize, is_tight: bool) {
        self.pieces.push(Piece {
            kind,
            indent: indent.saturating_sub(self.base),
            is_tight,
        });
    }

    fn text(&mut self, lines: &[Line], is_tight: bool) {
        let indent = lines[0].indent;
        let rich = block(lines, indent, self.links);
        self.put(Kind::Text(rich), indent, is_tight);
    }

    fn fixed(&mut self, lines: &[Line], is_tight: bool) {
        let indent = lines.iter().map(|l| l.indent).min().unwrap_or(0);
        let rich = block(lines, indent, self.links);
        self.put(Kind::Fixed(rich), indent, is_tight);
    }

    /// Whether a line further to the right than what came last is an example of that
    fn is_example(&self, line: &Line) -> bool {
        let Some(last) = self.pieces.last() else {
            return false;
        };
        let indent = line.indent.saturating_sub(self.base);
        // Examples can have empty lines in them.
        let is_code = matches!(last.kind, Kind::Fixed(_)) && last.indent > 0;
        if is_code && indent >= last.indent && !line.has_style() {
            return true;
        }
        let texts = last.texts();
        let is_announced = texts.last().is_some_and(|r| r.text.ends_with(':'));
        let is_all_styled = line.cells.iter().all(|c| c.style != 0 || c.c == ' ');
        indent > last.indent && (is_all_styled || is_announced && !line.has_style())
    }

    /// Lines without an empty one between them
    fn stanza(&mut self, lines: &[Line]) {
        if !self.is_synopsis && lines.iter().any(has_columns) {
            return self.fixed(lines, false);
        }
        let mut at = 0;
        while at < lines.len() {
            let line = &lines[at];
            let is_tight = at > 0;
            if is_rule(line) {
                self.put(Kind::Rule, line.indent, is_tight);
                at += 1;
                continue;
            }
            // Names of options in lines of their own, with what they mean below them
            let same = lines[at..].iter().take_while(|l| l.indent == line.indent);
            let names = same.count();
            let next = lines.get(at + names);
            let is_named = next.is_some_and(|next| {
                let is_prose = next.cells.len() >= LONGEST_CODE || is_sentence(next);
                let has_style = lines[at..at + names].iter().all(Line::has_style);
                next.indent > line.indent && (is_prose || has_style)
            });
            if is_named && !self.is_synopsis {
                for (i, name) in lines[at..at + names].iter().enumerate() {
                    self.line(name, is_tight || i > 0);
                }
                at += names;
                continue;
            }
            let is_single = |line: &Line| split(line).is_some() && !has_boxes(line);
            if is_single(line) && !self.is_synopsis {
                self.line(line, is_tight);
                at += 1;
                continue;
            }
            // Code can have comments at its end, which look like that.
            let is_code = |l: &Line| !l.has_style() && !line.has_style();
            let goes_on =
                |l: &&Line| l.indent >= line.indent && !is_rule(l) && (!is_single(l) || is_code(l));
            let run = lines[at..].iter();
            let run = run.take_while(|l| self.is_synopsis || goes_on(l));
            let run = &lines[at..at + run.count().max(1)];
            self.run(run, is_tight);
            at += run.len();
        }
    }

    /// One that is text, with an option or a bullet before it or not
    fn line(&mut self, line: &Line, is_tight: bool) {
        let Some((tag, rest, is_mark)) = split(line) else {
            return self.text(std::slice::from_ref(line), is_tight);
        };
        if is_mark {
            let rich = block(std::slice::from_ref(&rest), rest.indent, self.links);
            return self.put(Kind::Item(tag.text(), rich), line.indent, is_tight);
        }
        self.text(&[tag], is_tight);
        self.text(&[rest], true);
    }

    fn run(&mut self, run: &[Line], is_tight: bool) {
        let first = &run[0];
        let is_long = |line: &Line| line.cells.len() > LONGEST_CODE;
        let is_fixed = if self.is_synopsis {
            run.len() > 1 || first.has_style()
        } else if run.iter().any(has_boxes) {
            true
        } else if let [line] = run {
            !is_long(line) && (line.gaps().len() > 1 || is_command(line) || self.is_example(line))
        } else {
            let is_plain = !run.iter().any(Line::has_style);
            let is_even = run.iter().all(|l| l.indent == first.indent);
            let has_gaps = run.iter().any(|l| !l.gaps().is_empty());
            (is_plain || !is_even || has_gaps) && !run.iter().all(is_long)
        };
        if is_fixed {
            self.fixed(run, is_tight);
        } else if run.iter().all(|l| l.indent == first.indent) {
            self.text(run, is_tight);
        } else {
            for (i, line) in run.iter().enumerate() {
                self.text(std::slice::from_ref(line), is_tight || i > 0);
            }
        }
    }
}

/// Examples with empty lines in them are one.
fn merge(pieces: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for piece in pieces {
        if let (Some(last), Kind::Fixed(more)) = (out.last_mut(), &piece.kind)
            && piece.indent >= last.indent
            && let Kind::Fixed(rich) = &mut last.kind
        {
            let space = " ".repeat(piece.indent - last.indent);
            rich.text += "\n\n";
            // Where the line was that is next
            let mut before = 0;
            for (i, line) in more.text.split('\n').enumerate() {
                if i > 0 {
                    rich.text.push('\n');
                }
                let from = rich.text.chars().count() + space.len();
                rich.text += &space;
                rich.text += line;
                let here = before..before + line.chars().count();
                let shift = |r: &Range<usize>| {
                    let start = r.start.max(here.start);
                    let end = r.end.min(here.end);
                    (start < end).then(|| from + start - before..from + end - before)
                };
                let spans = more.spans.iter();
                rich.spans
                    .extend(spans.filter_map(|(r, s)| Some((shift(r)?, *s))));
                let links = more.links.iter();
                rich.links
                    .extend(links.filter_map(|(r, a)| Some((shift(r)?, a.clone()))));
                before = here.end + 1;
            }
            continue;
        }
        out.push(piece);
    }
    out
}

/// What it is called in some languages
fn is_synopsis(heading: &str) -> bool {
    let heading = heading.to_lowercase();
    [
        "synopsis",
        "übersicht",
        "синтаксис",
        "сводка",
        "sinopsis",
        "書式",
        "概述",
        "обзор",
    ]
    .contains(&&*heading)
}

pub fn read(text: &str) -> Vec<Piece> {
    let (lines, links) = lines(text);
    // The first or last one goes from one side to the other.
    let is_short = lines.iter().all(|l| width(l) <= 200);
    let mut lines = without_edges(lines);
    if is_short {
        lines = unwrapped(lines);
    }
    let indents = lines.iter().filter(|l| !l.cells.is_empty());
    let indents = indents.map(|l| l.indent).filter(|i| *i > DEEPEST_HEADING);
    let mut reader = Reader {
        links: &links,
        pieces: Vec::new(),
        is_synopsis: false,
        base: indents.min().unwrap_or(0),
    };
    let mut at = 0;
    while at < lines.len() {
        let line = &lines[at];
        if line.cells.is_empty() {
            at += 1;
            continue;
        }
        if line.indent <= DEEPEST_HEADING {
            let level = if line.indent == 0 { 2 } else { 3 };
            // They are bold anyway.
            let rich = Rich {
                text: line.text(),
                ..Rich::default()
            };
            if level == 2 {
                reader.is_synopsis = is_synopsis(&rich.text);
            }
            reader.pieces.push(Piece::new(Kind::Heading(level, rich)));
            at += 1;
            continue;
        }
        let rest = lines[at..].iter();
        let is_in = |l: &&Line| !l.cells.is_empty() && l.indent > DEEPEST_HEADING;
        let count = rest.take_while(is_in).count();
        reader.stanza(&lines[at..at + count]);
        at += count;
    }
    merge(reader.pieces)
}
