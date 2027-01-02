//! Text as it should be read aloud. What people write on the web is often made to be looked at: letters from mathematics that
//! only look bold, rows of the same emoji, hashtags in one word, or pictures made of signs. Read as it is, that takes minutes
//! or is no language at all.

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Punctuation {
    /// Only as pauses
    None,
    #[default]
    Some,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Emoji {
    /// Each kind once, with how many there are
    #[default]
    Once,
    All,
    None,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub punctuation: Punctuation,
    pub emoji: Emoji,
    /// More characters than this are left out, and `more` is said. 0 if there is no limit.
    pub most: usize,
    /// Repair letters that only look like others, hashtags, addresses and so on
    pub clean: bool,
    /// The words that are said instead of things, in the language of the person
    pub words: Words,
}

#[derive(Debug, Clone)]
pub struct Words {
    pub link: String,
    pub hashtag: String,
    pub drawing: String,
    pub more: String,
    pub code: String,
}

impl Default for Words {
    fn default() -> Self {
        let own = str::to_owned;
        Self {
            link: own("link"),
            hashtag: own("hashtag"),
            drawing: own("drawing made of characters"),
            more: own("and more"),
            code: own("long code"),
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            punctuation: Punctuation::default(),
            emoji: Emoji::default(),
            most: 2000,
            clean: true,
            words: Words::default(),
        }
    }
}

/// Marks above or below a letter. More than two are only there to look broken, but some languages need two.
const MOST_MARKS: usize = 2;
/// The same character this often in a row is said once.
const MOST_SAME: usize = 3;

fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// What nobody sees, and what changes the direction. Emoji need the joiner and the last one.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{3164}' | '\u{115f}' | '\u{1160}' | '\u{ffa0}' | '\u{2800}')
}

/// Letters that look like others, but that Unicode doesn't say so about
fn plain_letter(c: char) -> Option<char> {
    let from = |first: u32, letter: char| char::from_u32(letter as u32 + (c as u32 - first));
    match c {
        // Squares and circles, filled and not. Flags are from other ones.
        '\u{1f130}'..='\u{1f149}' => from(0x1f130, 'A'),
        '\u{1f150}'..='\u{1f169}' => from(0x1f150, 'A'),
        '\u{1f170}'..='\u{1f189}' if !matches!(c, '🅰' | '🅱' | '🅾' | '🅿') => {
            from(0x1f170, 'A')
        }
        'ᴀ' => Some('a'),
        'ʙ' => Some('b'),
        'ᴄ' => Some('c'),
        'ᴅ' => Some('d'),
        'ᴇ' => Some('e'),
        'ꜰ' => Some('f'),
        'ɢ' => Some('g'),
        'ʜ' => Some('h'),
        'ɪ' => Some('i'),
        'ᴊ' => Some('j'),
        'ᴋ' => Some('k'),
        'ʟ' => Some('l'),
        'ᴍ' => Some('m'),
        'ɴ' => Some('n'),
        'ᴏ' => Some('o'),
        'ᴘ' => Some('p'),
        'ʀ' => Some('r'),
        'ꜱ' => Some('s'),
        'ᴛ' => Some('t'),
        'ᴜ' => Some('u'),
        'ᴠ' => Some('v'),
        'ᴡ' => Some('w'),
        'ʏ' => Some('y'),
        'ᴢ' => Some('z'),
        // Upside down
        'ɐ' => Some('a'),
        'ɔ' => Some('c'),
        'ǝ' => Some('e'),
        'ɟ' => Some('f'),
        'ƃ' => Some('g'),
        'ɥ' => Some('h'),
        'ᴉ' => Some('i'),
        'ɾ' => Some('j'),
        'ʞ' => Some('k'),
        'ɯ' => Some('m'),
        'ɹ' => Some('r'),
        'ʇ' => Some('t'),
        'ʌ' => Some('v'),
        'ʍ' => Some('w'),
        'ʎ' => Some('y'),
        _ => None,
    }
}

/// Whether Unicode only has it as another form of an ordinary letter or digit
fn is_styled(c: char) -> bool {
    matches!(c, '\u{1d400}'..='\u{1d7ff}' | '\u{2100}'..='\u{214f}' | '\u{2460}'..='\u{24ff}' | '\u{ff01}'..='\u{ff5e}'
        | '\u{2b0}'..='\u{2b8}' | '\u{1d2c}'..='\u{1d6a}' | '\u{2070}'..='\u{209c}' | '\u{fb00}'..='\u{fb06}')
}

/// Cyrillic and Greek letters that are the same as Latin ones, which are used between those so that filters don't notice
fn twin(c: char) -> Option<char> {
    Some(match c {
        'а' | 'α' => 'a',
        'е' => 'e',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'с' => 'c',
        'у' => 'y',
        'х' | 'χ' => 'x',
        'і' | 'ι' => 'i',
        'ѕ' => 's',
        'ј' => 'j',
        'ԁ' => 'd',
        'һ' => 'h',
        'ν' => 'v',
        'А' | 'Α' => 'A',
        'В' | 'Β' => 'B',
        'Е' | 'Ε' => 'E',
        'К' | 'Κ' => 'K',
        'М' | 'Μ' => 'M',
        'Н' | 'Η' => 'H',
        'О' | 'Ο' => 'O',
        'Р' | 'Ρ' => 'P',
        'С' => 'C',
        'Т' | 'Τ' => 'T',
        'Х' | 'Χ' => 'X',
        'І' | 'Ι' => 'I',
        'Ѕ' => 'S',
        'Ј' => 'J',
        'Ζ' => 'Z',
        'Ν' => 'N',
        'Υ' => 'Y',
        _ => return None,
    })
}

/// Ordinary letters instead of those that only look like them, and nothing that one can't see
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut marks = 0;
    for c in text.chars() {
        if is_invisible(c) {
            continue;
        }
        if is_mark(c) {
            marks += 1;
            if marks <= MOST_MARKS {
                out.push(c);
            }
            continue;
        }
        marks = 0;
        match plain_letter(c) {
            Some(letter) => out.push(letter),
            None if is_styled(c) => out.extend(std::iter::once(c).nfkc()),
            None => out.push(c),
        }
    }
    let out: String = out.nfc().collect();
    // A word with a few letters of another alphabet that look the same
    let fix = |word: &str| -> Option<String> {
        let latin = word.chars().filter(char::is_ascii_alphabetic).count();
        let others = word.chars().filter(|c| !c.is_ascii() && c.is_alphabetic());
        let others: Vec<char> = others.collect();
        let twins = others.iter().filter(|c| twin(**c).is_some()).count();
        let is_mixed = latin > 0 && twins > 0 && twins == others.len();
        is_mixed.then(|| word.chars().map(|c| twin(c).unwrap_or(c)).collect())
    };
    if out.is_ascii() {
        return out;
    }
    out.split_word_bounds()
        .map(|w| fix(w).unwrap_or_else(|| w.to_owned()))
        .collect()
}

pub fn is_emoji(part: &str) -> bool {
    let Some(first) = part.chars().next() else {
        return false;
    };
    matches!(first, '\u{1f000}'..='\u{1faff}' | '\u{2600}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '⌚' | '⌛' | '⏏' | '\u{23e9}'..='\u{23fa}' | '〰' | '〽')
        || part.contains('\u{fe0f}')
        || part.contains('\u{20e3}')
}

/// `#blackLivesMatter2020` as words
fn split_words(tag: &str) -> String {
    let chars: Vec<char> = tag.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| chars[i]);
        let begins = before.is_some_and(|b| {
            let next_is_small = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            (c.is_uppercase() && (b.is_lowercase() || b.is_uppercase() && next_is_small))
                || (c.is_numeric() != b.is_numeric() && b != '_' && *c != '_')
        });
        if begins || *c == '_' {
            out.push(' ');
        }
        if *c != '_' {
            out.push(*c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a link goes to, without what nobody wants to hear
fn host(word: &str) -> Option<&str> {
    let rest = ["https://", "http://", "www."]
        .iter()
        .find_map(|p| word.strip_prefix(p))?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let host = rest.split(['/', '?', '#', ':']).next()?;
    let host = host.rsplit('@').next()?;
    host.contains('.').then_some(host)
}

/// `sO fUnNy` is meant as a tone, but is read letter by letter.
fn is_alternating(word: &str) -> bool {
    let letters: Vec<bool> = word
        .chars()
        .filter(|c| c.is_alphabetic())
        .map(char::is_uppercase)
        .collect();
    let changes = letters.windows(2).filter(|w| w[0] != w[1]).count();
    letters.len() >= 5 && changes * 4 >= (letters.len() - 1) * 3
}

/// A password, a key or so: long, with digits in between
fn is_code(word: &str) -> bool {
    let all = word.chars().count();
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let is_plain = word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_=+/.".contains(c));
    all >= 24 && is_plain && digits * 10 >= all && digits < all
}

/// Lines that are a picture: hardly any letters, but many signs
fn is_drawing(line: &str) -> bool {
    let signs = |c: &char| {
        !c.is_alphanumeric() && !c.is_whitespace() && !is_emoji(c.encode_utf8(&mut [0; 4]))
    };
    let all = line.chars().filter(|c| !c.is_whitespace()).count();
    let signs = line.chars().filter(signs).count();
    let blocks = line
        .chars()
        .filter(|c| matches!(c, '\u{2500}'..='\u{259f}' | '\u{2801}'..='\u{28ff}'))
        .count();
    (all >= 8 && signs * 10 >= all * 7) || blocks >= 4
}

/// A line that only separates, such as `-----`
fn is_rule(line: &str) -> bool {
    let mut chars = line.chars().filter(|c| !c.is_whitespace());
    let first = chars.next();
    let is_sign = |f: char| {
        !f.is_alphanumeric() && !matches!(f, '\u{2580}'..='\u{259f}' | '\u{2801}'..='\u{28ff}')
    };
    first.is_some_and(|f| is_sign(f) && chars.clone().count() >= 2 && chars.all(|c| c == f))
}

fn sign_name(c: char, level: Punctuation) -> Option<&'static str> {
    let some = match c {
        '@' => "at",
        '#' => "number",
        '%' => "percent",
        '&' => "and",
        '+' => "plus",
        '=' => "equals",
        '*' => "star",
        '/' => "slash",
        '\\' => "backslash",
        '<' => "less than",
        '>' => "greater than",
        '_' => "underscore",
        '|' => "bar",
        '~' => "tilde",
        '^' => "caret",
        '÷' => "divided by",
        '×' => "times",
        '−' => "minus",
        '±' => "plus or minus",
        '√' => "square root",
        'π' => "pi",
        '≈' => "about",
        '≠' => "not equal to",
        '≤' => "at most",
        '≥' => "at least",
        '∞' => "infinity",
        '°' => "degrees",
        '⌘' => "Command",
        '⌥' => "Option",
        '⌃' => "Control",
        '⇧' => "Shift",
        '⌫' => "Delete",
        '↩' => "Return",
        '→' => "right arrow",
        '←' => "left arrow",
        '↑' => "up arrow",
        '↓' => "down arrow",
        '•' => "bullet",
        _ => "",
    };
    let all = match c {
        '.' => "dot",
        ',' => "comma",
        ';' => "semicolon",
        ':' => "colon",
        '!' => "exclamation mark",
        '?' => "question mark",
        '(' => "left paren",
        ')' => "right paren",
        '[' => "left bracket",
        ']' => "right bracket",
        '{' => "left brace",
        '}' => "right brace",
        '"' | '“' | '”' => "quote",
        '\'' | '’' => "apostrophe",
        '-' => "dash",
        '–' | '—' => "long dash",
        '`' => "backtick",
        '…' => "ellipsis",
        _ => "",
    };
    match level {
        Punctuation::None => None,
        Punctuation::Some => (!some.is_empty()).then_some(some),
        Punctuation::All => [some, all].into_iter().find(|n| !n.is_empty()),
    }
}

/// The name of a sign, for going from character to character. Names are in English, as `translate` may know others.
pub fn character(c: char) -> Option<&'static str> {
    match c {
        ' ' => Some("space"),
        '\n' => Some("new line"),
        '\t' => Some("tab"),
        '\u{a0}' => Some("space"),
        c => sign_name(c, Punctuation::All),
    }
}

/// The word for a letter, if it is hard to hear which one it is
pub fn phonetic(c: char) -> Option<&'static str> {
    const WORDS: [&str; 26] = [
        "Alfa", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "India",
        "Juliett", "Kilo", "Lima", "Mike", "November", "Oscar", "Papa", "Quebec", "Romeo",
        "Sierra", "Tango", "Uniform", "Victor", "Whiskey", "X-ray", "Yankee", "Zulu",
    ];
    let c = c.to_ascii_lowercase();
    c.is_ascii_lowercase()
        .then(|| WORDS[usize::from(c as u8 - b'a')])
}

/// What to read for a text. `name` says what an emoji is called, and `sign` translates the name of a sign.
pub fn readable(
    text: &str,
    options: &Options,
    name: &dyn Fn(&str) -> Option<String>,
    sign: &dyn Fn(&'static str) -> String,
) -> String {
    // There is nothing else to say, such as for the point of a calculator.
    let mut all = text.trim().chars();
    if let (Some(c), None) = (all.next(), all.next())
        && let Some(name) = character(c)
    {
        return sign(name);
    }
    let text = match options.clean {
        true => normalize(text),
        false => text.to_owned(),
    };
    let mut lines = Vec::new();
    let mut drawn = false;
    for line in text.lines() {
        if options.clean && line.chars().any(|c| !c.is_whitespace()) && is_rule(line) {
            continue;
        }
        if options.clean && is_drawing(line) {
            // Once for all its lines
            if !std::mem::replace(&mut drawn, true) {
                lines.push(format!("{}.", options.words.drawing));
            }
            continue;
        }
        drawn = false;
        let line = self::line(line, options, name, sign);
        if !line.is_empty() {
            lines.push(line);
        }
    }
    cut(lines.join("\n"), options)
}

fn cut(text: String, options: &Options) -> String {
    if options.most == 0 {
        return text;
    }
    let Some((end, _)) = text.char_indices().nth(options.most) else {
        return text;
    };
    let kept = &text[..end];
    let at = kept
        .rfind(char::is_whitespace)
        .filter(|at| *at > end / 2)
        .unwrap_or(end);
    format!("{}… {}", kept[..at].trim_end(), options.words.more)
}

fn line(
    text: &str,
    options: &Options,
    name: &dyn Fn(&str) -> Option<String>,
    sign: &dyn Fn(&'static str) -> String,
) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if options.clean {
            let trimmed = word.trim_end_matches(['.', ',', ')', '!', '?', ';', ':']);
            let end = &word[trimmed.len()..];
            let end: String = end.chars().take(1).filter(|c| *c != ')').collect();
            if let Some(host) = host(trimmed.trim_start_matches('(')) {
                out.push(format!("{} {host}{end}", options.words.link));
                continue;
            }
            if let Some(tag) = trimmed.strip_prefix(['#', '＃'])
                && tag.chars().any(char::is_alphabetic)
                && tag.chars().all(|c| c.is_alphanumeric() || c == '_')
            {
                out.push(format!(
                    "{} {}{end}",
                    options.words.hashtag,
                    split_words(tag)
                ));
                continue;
            }
            if is_code(trimmed) {
                out.push(format!("{}{end}", options.words.code));
                continue;
            }
            if is_alternating(trimmed) {
                pieces(&word.to_lowercase(), options, name, sign, &mut out);
                continue;
            }
        }
        pieces(word, options, name, sign, &mut out);
    }
    let out = match options.emoji {
        Emoji::Once => count_same(out),
        _ => out
            .into_iter()
            .map(|w| w.trim_start_matches(EMOJI).to_owned())
            .collect(),
    };
    out.join(" ")
}

/// Before the names of emoji until they are counted
const EMOJI: char = '\u{1}';

fn count_same(all: Vec<String>) -> Vec<String> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for word in all {
        match out.last_mut() {
            Some((last, count)) if word.starts_with(EMOJI) && *last == word => *count += 1,
            _ => out.push((word, 1)),
        }
    }
    let show = |(word, count): (String, usize)| {
        let word = word.trim_start_matches(EMOJI).to_owned();
        if count > 1 {
            format!("{count} {word}")
        } else {
            word
        }
    };
    out.into_iter().map(show).collect()
}

/// One word, with emoji in it on their own, and without characters that only go on and on
fn pieces(
    word: &str,
    options: &Options,
    name: &dyn Fn(&str) -> Option<String>,
    sign: &dyn Fn(&'static str) -> String,
    out: &mut Vec<String>,
) {
    let all: Vec<&str> = word.graphemes(true).collect();
    let mut now = String::new();
    let mut i = 0;
    while i < all.len() {
        let part = all[i];
        if is_emoji(part) {
            if !now.is_empty() {
                out.push(std::mem::take(&mut now));
            }
            if options.emoji != Emoji::None {
                let said = name(part).unwrap_or_else(|| part.to_owned());
                out.push(format!("{EMOJI}{said}"));
            }
            i += 1;
            continue;
        }
        let same = all[i..].iter().take_while(|p| **p == part).count();
        let c = part.chars().next().unwrap_or(' ');
        // “sooooo” and “!!!!!!”, but not 10000000
        let times = match options.clean && same > MOST_SAME && !c.is_numeric() {
            true if c.is_alphabetic() => 2,
            true => 1,
            false => same,
        };
        let is_inside = i > 0 && i + same < all.len();
        let named = sign_name(c, options.punctuation).filter(|_| part.len() == c.len_utf8());
        // A hyphen or an apostrophe in a word is heard without its name.
        let is_silent = is_inside
            && matches!(c, '-' | '\'' | '’' | '.' | ',')
            && options.punctuation != Punctuation::All;
        match named.filter(|_| !is_silent) {
            Some(named) => {
                if !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
                (0..times).for_each(|_| out.push(sign(named)));
            }
            None => now.push_str(&part.repeat(times)),
        }
        i += same;
    }
    if !now.is_empty() {
        out.push(now);
    }
}

/// Parts of a text for different voices: `language` says what one is in, if it is sure
pub fn by_language(
    text: &str,
    language: &dyn Fn(&str) -> Option<String>,
    usual: &str,
) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    for sentence in text.split_inclusive(['\n', '.', '!', '?', '。', '！', '？']) {
        if sentence.trim().is_empty() {
            continue;
        }
        // A few words are often names.
        let is_long = sentence.split_whitespace().count() >= 4
            || sentence
                .chars()
                .any(|c| c as u32 >= 0x370 && c.is_alphabetic());
        let found = if is_long { language(sentence) } else { None };
        let before = all.last().map(|(l, _)| l.clone());
        let found = found.or(before).unwrap_or_else(|| usual.to_owned());
        match all.last_mut() {
            Some((last, text)) if *last == found => text.push_str(sentence),
            _ => all.push((found, sentence.to_owned())),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        let name = |e: &str| {
            Some(match e {
                "😂" => "face with tears of joy".to_owned(),
                "👩‍👩‍👧" => "family".to_owned(),
                _ => return None,
            })
        };
        readable(text, &Options::default(), &name, &str::to_owned)
    }

    #[test]
    fn letters_that_look_like_others() {
        assert_eq!(read("𝓗𝓮𝓵𝓵𝓸 𝐰𝐨𝐫𝐥𝐝"), "Hello world");
        assert_eq!(read("ｆｕｌｌ ⓦⓘⓓⓔ 🅱️"), "full wide 🅱️");
        assert_eq!(read("ꜱᴍᴀʟʟ 🅲🅰🅿🆂"), "small C 🅰 🅿 S");
        // Cyrillic letters in a Latin word, but not in a Russian one
        assert_eq!(read("раypаl"), "paypal");
        assert_eq!(read("спасибо"), "спасибо");
        // Accents that languages have stay.
        assert_eq!(read("Việt Nam é ñ"), "Việt Nam é ñ");
        assert_eq!(
            read("H̷̛̭̜̪̦̏̀̆e̸̢̛̯y̶")
                .chars()
                .filter(|c| c.is_alphabetic() && c.is_ascii())
                .collect::<String>(),
            "Hey"
        );
        assert_eq!(read("a\u{200b}b\u{202e}c"), "abc");
    }

    #[test]
    fn rows_of_the_same() {
        assert_eq!(read("lol 😂😂😂😂😂😂"), "lol 6 face with tears of joy");
        assert_eq!(read("👩‍👩‍👧 home"), "family home");
        assert_eq!(read("sooooooo good!!!!!!"), "soo good!");
        assert_eq!(read("10000000"), "10000000");
    }

    #[test]
    fn tags_links_and_codes() {
        assert_eq!(
            read("#BlackLivesMatter, #ios18beta"),
            "hashtag Black Lives Matter, hashtag ios 18 beta"
        );
        assert_eq!(
            read("See https://www.example.com/a/b?utm=1#x."),
            "See link example.com."
        );
        assert_eq!(
            read("key ghp_16C7e42F292c6912E7710c838347Ae178B4a"),
            "key long code"
        );
        assert_eq!(read("sO fUnNy hAhAhA"), "sO funny hahaha");
        assert_eq!(read("NASA and iPhone"), "NASA and iPhone");
    }

    #[test]
    fn drawings() {
        assert_eq!(
            read("Look:\n(\\_/)  ___ //\\\\ ||\n ( •.•) ~~~ |||\nnice"),
            "Look:\ndrawing made of characters.\nnice"
        );
        assert_eq!(read("a\n-----\nb"), "a\nb");
        assert_eq!(read("⠀⠀⣿⣿⣿⣿⠀\n⣿⣿⣿⣿"), "drawing made of characters.");
    }

    #[test]
    fn long_text_ends() {
        let options = Options {
            most: 20,
            ..Options::default()
        };
        let said = readable(&"word ".repeat(50), &options, &|_| None, &str::to_owned);
        assert_eq!(said, "word word word word… and more");
    }

    #[test]
    fn punctuation() {
        assert_eq!(
            read("50% of a@b, well-known"),
            "50 percent of a at b, well-known"
        );
        let all = Options {
            punctuation: Punctuation::All,
            ..Options::default()
        };
        assert_eq!(
            readable("(a)", &all, &|_| None, &str::to_owned),
            "left paren a right paren"
        );
        assert_eq!(read("."), "dot");
        assert_eq!(read("7 ÷ 2"), "7 divided by 2");
        assert_eq!(character('\n'), Some("new line"));
        assert_eq!(phonetic('B'), Some("Bravo"));
    }

    #[test]
    fn several_languages() {
        let language = |t: &str| Some(if t.contains("der") { "de" } else { "en" }.to_owned());
        let all = by_language(
            "This is a test here. Das ist der Hund dort. OK. ",
            &language,
            "en",
        );
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].0, "de");
        assert!(all[1].1.ends_with("OK."));
    }

    /// Whatever someone sends, it has to end.
    #[test]
    fn strange_text() {
        for text in [
            "",
            "\u{301}",
            "\u{fe0f}",
            "#",
            "https://",
            "@@@@",
            &"\u{301}".repeat(5000),
            &"🕷".repeat(5000),
        ] {
            assert!(read(text).chars().count() <= 2100, "{text:.20}");
        }
    }
}
