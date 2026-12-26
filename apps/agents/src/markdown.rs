//! Markdown as agents write it, to be shown. It can stop anywhere, as more of it is still to come.
//!
//! Nothing in it is loaded or run: pictures are only links, and HTML is text.

use std::ops::Range;

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const LINK: u8 = 16;

/// How far the end of something in a line is looked for, in characters, and how much can be in each other
const FARTHEST: usize = 4000;
const DEEPEST: usize = 6;

const MOST_COLUMNS: usize = 12;

/// All positions are numbers of characters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub spans: Vec<(Range<usize>, u8)>,
    pub links: Vec<(Range<usize>, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(Rich),
    /// From 1
    Heading(usize, Rich),
    Quote(Rich),
    /// How far it is indented, what is before it, and its text
    Item(usize, String, Rich),
    Code {
        language: String,
        text: String,
    },
    /// The first row is the header.
    Table(Vec<Vec<Rich>>),
    Rule,
}

// -- Lines --------------------------------------------------------------------

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// What starts a block of code: the sign, how many of it, and the rest of the line
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim();
    let sign = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = line.trim_start_matches(sign);
    let count = line.len() - rest.len();
    let is_right = count >= 3 && !(sign == '`' && rest.contains('`'));
    is_right.then_some((sign, count, rest.trim()))
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start_matches('#');
    let level = line.len() - rest.len();
    let text = rest.strip_prefix(' ').or(rest.is_empty().then_some(""))?;
    (1..=6)
        .contains(&level)
        .then(|| (level, text.trim().trim_end_matches('#').trim_end()))
}

fn is_rule(line: &str) -> bool {
    let signs: String = line.split_whitespace().collect();
    let first = signs.chars().next();
    signs.len() >= 3
        && first.is_some_and(|f| matches!(f, '-' | '*' | '_') && signs.chars().all(|c| c == f))
}

/// What an item of a list has before it, and its text
fn item(line: &str) -> Option<(String, &str)> {
    let line = line.trim_start();
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m)) {
        let task = [("[ ] ", "☐"), ("[x] ", "☑"), ("[X] ", "☑")];
        let task = task
            .iter()
            .find_map(|(m, sign)| Some((*sign, rest.strip_prefix(m)?)));
        let (sign, rest) = task.unwrap_or(("•", rest));
        return Some((sign.to_owned(), rest));
    }
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &line[..line.len() - rest.len()];
    let text = rest.strip_prefix(". ").or(rest.strip_prefix(") "))?;
    (1..10)
        .contains(&digits.len())
        .then(|| (format!("{digits}."), text))
}

/// The cells of a row in a table
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let cell = cells.last_mut().expect("there always is one");
        match c {
            '\\' if chars.peek() == Some(&'|') => cell.extend(chars.next()),
            '|' => cells.push(String::new()),
            c => cell.push(c),
        }
    }
    if cells.len() > 1 && cells.last().is_some_and(|c| c.trim().is_empty()) {
        cells.pop();
    }
    cells.truncate(MOST_COLUMNS);
    cells
}

/// The line below the header of a table
fn is_divider(line: &str) -> bool {
    let is_right = |cell: &String| {
        let cell = cell.trim();
        cell.contains('-') && cell.chars().all(|c| matches!(c, '-' | ':'))
    };
    line.contains('|') && cells(line).iter().all(is_right)
}

pub fn read(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        // Whether there is a line there that goes on with what was before
        let goes_on = |i: usize| {
            let line = lines.get(i)?;
            let is_new = line.trim().is_empty()
                || fence(line).is_some()
                || heading(line).is_some()
                || item(line).is_some()
                || line.trim_start().starts_with('>')
                || is_rule(line)
                || (line.contains('|') && lines.get(i + 1).is_some_and(|l| is_divider(l)));
            (!is_new).then_some(*line)
        };
        if line.trim().is_empty() {
            continue;
        }
        if let Some((sign, count, info)) = fence(line) {
            let is_end = |line: &&str| {
                fence(line).is_some_and(|(s, c, rest)| s == sign && c >= count && rest.is_empty())
            };
            let end = lines[at..].iter().position(is_end);
            let end = end.map_or(lines.len(), |end| at + end);
            let indent = indent_of(line);
            let code = lines[at..end].iter();
            let code: Vec<_> = code.map(|l| &l[indent_of(l).min(indent)..]).collect();
            blocks.push(Block::Code {
                language: info
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                text: code.join("\n"),
            });
            at = end + 1;
        } else if let Some((level, text)) = heading(line) {
            blocks.push(Block::Heading(level, inline(text)));
        } else if is_rule(line) {
            blocks.push(Block::Rule);
        } else if line.trim_start().starts_with('>') {
            let inside = |i: usize| {
                let rest = lines.get(i)?.trim_start().strip_prefix('>')?;
                Some(rest.strip_prefix(' ').unwrap_or(rest))
            };
            let text: Vec<_> = (at - 1..).map_while(inside).collect();
            at += text.len() - 1;
            blocks.push(Block::Quote(inline(&text.join("\n"))));
        } else if let Some((sign, text)) = item(line) {
            let mut text = text.trim().to_owned();
            while let Some(line) = goes_on(at) {
                text = format!("{text}\n{}", line.trim());
                at += 1;
            }
            let depth = (indent_of(line) / 2).min(DEEPEST);
            blocks.push(Block::Item(depth, sign, inline(&text)));
        } else if line.contains('|') && lines.get(at).is_some_and(|l| is_divider(l)) {
            let columns = cells(line).len();
            let row = |line: &str| -> Vec<Rich> {
                let mut cells = cells(line);
                cells.resize(columns, String::new());
                cells.iter().map(|c| inline(c.trim())).collect()
            };
            let mut rows = vec![row(line)];
            at += 1;
            while let Some(line) = lines.get(at).filter(|l| l.contains('|')) {
                rows.push(row(line));
                at += 1;
            }
            blocks.push(Block::Table(rows));
        } else {
            let mut text = line.trim().to_owned();
            while let Some(line) = goes_on(at) {
                text = format!("{text}\n{}", line.trim());
                at += 1;
            }
            blocks.push(Block::Text(inline(&text)));
        }
    }
    blocks
}

// -- Within a line ------------------------------------------------------------

impl Rich {
    fn push(&mut self, c: char, at: &mut usize, style: u8) {
        self.text.push(c);
        *at += 1;
        if style == 0 {
            return;
        }
        match self.spans.last_mut() {
            Some((range, old)) if *old == style && range.end == *at - 1 => range.end = *at,
            _ => self.spans.push((*at - 1..*at, style)),
        }
    }
}

struct Writer {
    out: Rich,
    /// How many characters there are
    at: usize,
}

fn starts_with(signs: &[char], at: usize, text: &str) -> bool {
    let mut here = signs.iter().skip(at);
    text.chars().all(|c| here.next() == Some(&c))
}

fn count_from(signs: &[char], at: usize) -> usize {
    signs[at..].iter().take_while(|c| **c == signs[at]).count()
}

/// Where code that begins there ends: what is in it, and what comes after it
fn code(signs: &[char], at: usize) -> Option<(Range<usize>, usize)> {
    let count = count_from(signs, at);
    let from = at + count;
    let mut i = from;
    while i < signs.len().min(from + FARTHEST) {
        if signs[i] != '`' {
            i += 1;
            continue;
        }
        let here = count_from(signs, i);
        if here == count {
            return Some((from..i, i + here));
        }
        i += here;
    }
    None
}

/// The end of what is in brackets, which can have others in it
fn bracket(signs: &[char], from: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    let mut i = from;
    while i < signs.len().min(from + FARTHEST) {
        match signs[i] {
            '\\' => i += 1,
            c if c == open => depth += 1,
            c if c == close && depth == 0 => return Some(i),
            c if c == close => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// `[text](address)`: the text, the address and what comes after it
fn link(signs: &[char], at: usize) -> Option<(Range<usize>, String, usize)> {
    let middle = bracket(signs, at + 1, '[', ']')?;
    if signs.get(middle + 1) != Some(&'(') {
        return None;
    }
    let end = bracket(signs, middle + 2, '(', ')')?;
    let inside: String = signs[middle + 2..end].iter().collect();
    let inside = inside.trim();
    let address = match inside.strip_prefix('<') {
        Some(rest) => rest.split('>').next().unwrap_or_default(),
        // There can be a title after it.
        None => inside.split_whitespace().next().unwrap_or_default(),
    };
    (!address.is_empty()).then(|| (at + 1..middle, address.to_owned(), end + 1))
}

/// Where an address ends that is just written there
fn address(signs: &[char], at: usize) -> Option<usize> {
    if !starts_with(signs, at, "https://") && !starts_with(signs, at, "http://") {
        return None;
    }
    let is_in = |c: &&char| !c.is_whitespace() && !"<>\"`".contains(**c);
    let mut end = at + signs[at..].iter().take_while(is_in).count();
    // What usually belongs to the sentence
    while end > at {
        let last = signs[end - 1];
        let is_open = last == ')' && signs[at..end].contains(&'(');
        if is_open || !".,;:!?'*_~)]".contains(last) {
            break;
        }
        end -= 1;
    }
    (end - at > "https://".len()).then_some(end)
}

/// Where a style ends that begins there with `mark`
fn closing(signs: &[char], at: usize, mark: &str) -> Option<usize> {
    let count = mark.len();
    let from = at + count;
    let sign = signs[at];
    let is_word = |i: Option<usize>| {
        i.and_then(|i| signs.get(i))
            .is_some_and(|c| c.is_alphanumeric())
    };
    if signs.get(from).is_none_or(|c| c.is_whitespace())
        || (sign == '_' && is_word(at.checked_sub(1)))
    {
        return None;
    }
    let mut i = from;
    while i < signs.len().min(from + FARTHEST) {
        match signs[i] {
            '\\' => i += 1,
            '`' => {
                i = code(signs, i).map_or(i + count_from(signs, i), |(_, end)| end);
                continue;
            }
            c if c == sign => {
                let here = count_from(signs, i);
                // `**a *b***` ends with those of `*` first.
                let is_right = here == count || (here > 2 && count < 3);
                let end = i + here - count;
                let is_end = i > from && !signs[i - 1].is_whitespace();
                if is_right && is_end && !(sign == '_' && is_word(Some(end + count))) {
                    return Some(end);
                }
                i += here;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

impl Writer {
    fn write(&mut self, signs: &[char], style: u8, depth: usize) {
        const MARKS: [(&str, u8); 5] = [
            ("**", BOLD),
            ("__", BOLD),
            ("~~", STRIKE),
            ("*", ITALIC),
            ("_", ITALIC),
        ];
        let mut at = 0;
        while at < signs.len() {
            let sign = signs[at];
            match sign {
                '\\' if signs.get(at + 1).is_some_and(char::is_ascii_punctuation) => {
                    self.push(signs[at + 1], style);
                    at += 2;
                    continue;
                }
                '`' => {
                    if let Some((inside, end)) = code(signs, at) {
                        let inside = &signs[inside];
                        let is_padded = inside.len() > 2
                            && inside.starts_with(&[' '])
                            && inside.ends_with(&[' ']);
                        let cut = usize::from(is_padded);
                        for c in &inside[cut..inside.len() - cut] {
                            self.push(*c, style | CODE);
                        }
                        at = end;
                    } else {
                        let count = count_from(signs, at);
                        (0..count).for_each(|_| self.push('`', style));
                        at += count;
                    }
                    continue;
                }
                '!' | '[' if depth < DEEPEST && style & LINK == 0 => {
                    let start = at + usize::from(sign == '!');
                    let found = (signs.get(start) == Some(&'['))
                        .then(|| link(signs, start))
                        .flatten();
                    if let Some((text, address, end)) = found {
                        self.link(address, |w| match text.is_empty() {
                            true => w.push('⧉', style | LINK),
                            false => w.write(&signs[text], style | LINK, depth + 1),
                        });
                        at = end;
                        continue;
                    }
                }
                'h' if style & LINK == 0 && (at == 0 || !signs[at - 1].is_alphanumeric()) => {
                    if let Some(end) = address(signs, at) {
                        let address: String = signs[at..end].iter().collect();
                        self.link(address, |w| {
                            signs[at..end].iter().for_each(|c| w.push(*c, style | LINK));
                        });
                        at = end;
                        continue;
                    }
                }
                '*' | '_' | '~' if depth < DEEPEST => {
                    let count = count_from(signs, at);
                    let mark = MARKS.iter().filter(|(m, _)| starts_with(signs, at, m));
                    // Three are for both.
                    let mark = mark.filter(|(m, _)| m.len() == count || count == 3);
                    let mut found = mark.filter_map(|(m, s)| Some((m, s, closing(signs, at, m)?)));
                    if let Some((mark, new, end)) = found.next() {
                        let inside = at + mark.len()..end;
                        self.write(&signs[inside], style | new, depth + 1);
                        at = end + mark.len();
                        continue;
                    }
                    (0..count).for_each(|_| self.push(sign, style));
                    at += count;
                    continue;
                }
                _ => {}
            }
            self.push(sign, style);
            at += 1;
        }
    }

    fn push(&mut self, c: char, style: u8) {
        self.out.push(c, &mut self.at, style);
    }

    fn link(&mut self, address: String, write: impl FnOnce(&mut Self)) {
        let from = self.at;
        write(self);
        self.out.links.push((from..self.at, address));
    }
}

pub fn inline(text: &str) -> Rich {
    let signs: Vec<char> = text.chars().collect();
    let mut writer = Writer {
        out: Rich::default(),
        at: 0,
    };
    writer.write(&signs, 0, 0);
    writer.out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the styles as letters around it
    fn show(text: &str) -> String {
        let rich = inline(text);
        let chars: Vec<char> = rich.text.chars().collect();
        let mut out = String::new();
        let mut at = 0;
        for (range, style) in &rich.spans {
            out.extend(&chars[at..range.start]);
            let names = [
                (BOLD, 'b'),
                (ITALIC, 'i'),
                (CODE, 'c'),
                (STRIKE, 's'),
                (LINK, 'l'),
            ];
            let names = names.iter().filter(|(s, _)| s & style != 0);
            let names: String = names.map(|(_, n)| *n).collect();
            out += &format!("{{{names}:");
            out.extend(&chars[range.clone()]);
            out.push('}');
            at = range.end;
        }
        out.extend(&chars[at..]);
        out
    }

    #[test]
    fn styles() {
        for (text, wanted) in [
            ("a **b** c", "a {b:b} c"),
            ("*a* _b_ __c__ ~~d~~", "{i:a} {i:b} {b:c} {s:d}"),
            ("**a *b* c**", "{b:a }{bi:b}{b: c}"),
            ("***a***", "{bi:a}"),
            ("`a*b*` ``c`d``", "{c:a*b*} {c:c`d}"),
            ("snake_case_name 2 * 3 * 4", "snake_case_name 2 * 3 * 4"),
            ("**not yet", "**not yet"),
            ("`not yet", "`not yet"),
            (r"\*a\*", "*a*"),
            ("<b>x</b>", "<b>x</b>"),
        ] {
            assert_eq!(show(text), wanted, "{text}");
        }
    }

    #[test]
    fn links() {
        let link = |text: &str| {
            let rich = inline(text);
            let (range, address) = rich.links.first().cloned().unwrap_or_default();
            let text: String = rich
                .text
                .chars()
                .skip(range.start)
                .take(range.len())
                .collect();
            (text, address)
        };
        let is = |text: &str, address: &str| (text.to_owned(), address.to_owned());
        assert_eq!(
            link("é [a **b**](https://x.org/(1) \"t\")"),
            is("a b", "https://x.org/(1)")
        );
        assert_eq!(
            link("(see https://x.org/a_b.)"),
            is("https://x.org/a_b", "https://x.org/a_b")
        );
        assert_eq!(link("![cat](c.png)"), is("cat", "c.png"));
        assert_eq!(link("[a] (b) [c]"), is("", ""));
        assert_eq!(link("https://"), is("", ""));
        assert_eq!(show("[https://a.org](https://b.org)"), "{l:https://a.org}");
    }

    #[test]
    fn blocks() {
        let text = "# Title #\nOne\ntwo\n\n- a\n  - [x] b\n    more\n3. c\n> q\n> r\n---\n\
                    ```rust x\nfn a() {\n\n}\n```\nend";
        let rich = inline;
        let wanted = [
            Block::Heading(1, rich("Title")),
            Block::Text(rich("One\ntwo")),
            Block::Item(0, "•".into(), rich("a")),
            Block::Item(1, "☑".into(), rich("b\nmore")),
            Block::Item(0, "3.".into(), rich("c")),
            Block::Quote(rich("q\nr")),
            Block::Rule,
            Block::Code {
                language: "rust".into(),
                text: "fn a() {\n\n}".into(),
            },
            Block::Text(rich("end")),
        ];
        assert_eq!(read(text), wanted);
    }

    #[test]
    fn tables() {
        let blocks = read("| a | b |\n|---|:-:|\n| `x|y` | 2 | 3 |\n| 1 |\n\nafter | all");
        let [Block::Table(rows), Block::Text(_)] = &blocks[..] else {
            panic!("{blocks:?}");
        };
        let rows: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(rows, [["a", "b"], ["`x", "y`"], ["1", ""]]);
    }

    #[test]
    fn whatever_there_is_so_far() {
        let text = "Hi **there**\n\n```py\nprint(1)\n~~~\n```\n| a | b |\n|--|\n1. *x\n> \n>";
        let ends = text.char_indices().map(|(i, _)| i).chain([text.len()]);
        for end in ends {
            read(&text[..end]);
        }
        let Some(Block::Code { text, .. }) = read("```\nlet a").pop() else {
            panic!("no code");
        };
        assert_eq!(text, "let a");
        let long = "*a _b ".repeat(3000);
        assert_eq!(read(&long).len(), 1);
        let deep = "[".repeat(5000);
        assert_eq!(read(&deep).len(), 1);
    }
}
