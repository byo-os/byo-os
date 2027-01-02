//! Voice control: which command someone has said, and what of the screen they mean. What was heard is never quite what is
//! written somewhere, so names only have to be close enough, and if several are, people choose by number.

/// How sure one has to be of a name
const ENOUGH: f64 = 0.72;
/// Others that are so close to the best one could be meant, too.
const CLOSE: f64 = 0.06;

/// Small letters, and only words
pub fn words(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut now = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || is_mark(c) {
            now.push(c);
        } else if !matches!(c, '\'' | '’') && !now.is_empty() {
            all.push(std::mem::take(&mut now));
        }
    }
    if !now.is_empty() {
        all.push(now);
    }
    all
}

/// Vowels of Hindi, Thai and so on
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{900}'..='\u{dff}' | '\u{e31}'..='\u{e4e}')
}

/// A command as it is said, such as `click {}`, where `{}` is anything. Several that mean the same have `|` between them.
#[derive(Debug, Clone)]
pub struct Phrase<T> {
    pub command: T,
    forms: Vec<(Vec<String>, Option<Vec<String>>)>,
}

impl<T> Phrase<T> {
    pub fn new(command: T, forms: &str) -> Self {
        let form = |form: &str| match form.split_once("{}") {
            Some((before, after)) => (words(before), Some(words(after))),
            None => (words(form), None),
        };
        Self {
            command,
            forms: forms.split('|').map(form).collect(),
        }
    }

    /// What `{}` stands for, if that is what was said
    fn matches(&self, said: &[String]) -> Option<(usize, String)> {
        let of = |(before, after): &(Vec<String>, Option<Vec<String>>)| {
            let Some(after) = after else {
                return (said == before.as_slice()).then(|| (before.len(), String::new()));
            };
            let rest = said
                .strip_prefix(before.as_slice())?
                .strip_suffix(after.as_slice())?;
            (!rest.is_empty()).then(|| (before.len() + after.len(), rest.join(" ")))
        };
        self.forms
            .iter()
            .filter_map(of)
            .max_by_key(|(known, _)| *known)
    }
}

/// The command that was said, and what it is about. The one with the most words of its own counts.
pub fn find<'a, T>(all: &'a [Phrase<T>], said: &str) -> Option<(&'a T, String)> {
    let said = words(said);
    let found = all.iter().filter_map(|p| p.matches(&said).map(|m| (p, m)));
    let best = found.max_by_key(|(_, (known, rest))| (*known, rest.is_empty()))?;
    Some((&best.0.command, best.1.1))
}

/// What was said as it was written, without the first words. For typing, where signs and large letters matter.
pub fn after(said: &str, count: usize) -> &str {
    let mut rest = said.trim_start();
    for _ in 0..count {
        rest = rest
            .find(char::is_whitespace)
            .map_or("", |i| rest[i..].trim_start());
    }
    rest
}

/// A number, as digits or as an English word. Other languages mostly get digits from what understands speech.
pub fn number(text: &str) -> Option<usize> {
    const SMALL: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let all = words(text);
    if let [only] = all.as_slice()
        && let Ok(number) = only.parse()
    {
        return Some(number);
    }
    let mut sum = 0;
    for (i, word) in all.iter().enumerate() {
        // These sound the same, but only count alone.
        let word = match word.as_str() {
            "to" | "too" if all.len() == 1 => "two",
            "for" if all.len() == 1 => "four",
            "won" if all.len() == 1 => "one",
            word => word,
        };
        if word == "hundred" && sum > 0 {
            sum *= 100;
        } else if word == "and" && i > 0 {
        } else if let Some(n) = SMALL.iter().position(|s| *s == word) {
            sum += n;
        } else {
            sum += (TENS.iter().position(|t| *t == word)? + 2) * 10;
        }
    }
    (!all.is_empty()).then_some(sum)
}

/// How many changes make one word from the other, as a share of the longer one, turned around
fn similar(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let most = a.len().max(b.len());
    if most == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    1.0 - row[b.len()] as f64 / most as f64
}

/// How well a name fits what was said, from 0 to 1. Some of its words are enough, if they are the first ones, or the others
/// are few.
pub fn score(name: &str, said: &str) -> f64 {
    let (name, said) = (words(name), words(said));
    if name.is_empty() || said.is_empty() {
        return 0.0;
    }
    if name == said {
        return 1.0;
    }
    // “Note book” and “Notebook” are the same.
    let whole = similar(&name.concat(), &said.concat());
    let mut sum = 0.0;
    let mut next = 0;
    let mut is_first = false;
    for word in &said {
        let fits = |i: usize| match &name[i] {
            n if n == word => 1.0,
            n if word.chars().count() >= 3 && n.starts_with(word.as_str()) => 0.9,
            n => similar(n, word),
        };
        // In the same order
        let best = (next..name.len())
            .map(|i| (fits(i), i))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let Some((fit, i)) = best.filter(|(fit, _)| *fit >= 0.6) else {
            continue;
        };
        is_first |= i == 0;
        sum += fit;
        next = i + 1;
    }
    let part = sum / said.len() as f64;
    let covered = said.len().min(name.len()) as f64 / name.len() as f64;
    let partial = part * (0.8 + 0.15 * covered + if is_first { 0.04 } else { 0.0 });
    whole.max(partial)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    One(usize),
    /// The best ones first, to choose from by number
    Several(Vec<usize>),
    None,
}

/// Which of these names is meant
pub fn choose<'a>(names: impl IntoIterator<Item = &'a str>, said: &str) -> Found {
    let scores = names
        .into_iter()
        .enumerate()
        .map(|(i, n)| (i, score(n, said)));
    let mut all: Vec<(usize, f64)> = scores.filter(|(_, s)| *s >= ENOUGH).collect();
    all.sort_by(|a, b| b.1.total_cmp(&a.1));
    let Some(best) = all.first().map(|a| a.1) else {
        return Found::None;
    };
    all.retain(|(_, s)| *s >= best - CLOSE && (best < 1.0 || *s == best));
    match all.as_slice() {
        [(one, _)] => Found::One(*one),
        _ => Found::Several(all.into_iter().map(|(i, _)| i).collect()),
    }
}

/// Left, top, width and height
pub type Place = [f64; 4];

/// A grid with numbers over a screen or a window: saying one makes a smaller one there.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub around: Place,
    pub columns: usize,
    pub rows: usize,
}

impl Grid {
    /// The first one has cells that are about square, and the next ones 3 × 3.
    pub fn first(around: Place) -> Self {
        let cell = (around[2] * around[3] / 40.0).sqrt().max(1.0);
        let count = |side: f64| ((side / cell).round() as usize).clamp(2, 12);
        Self {
            around,
            columns: count(around[2]),
            rows: count(around[3]),
        }
    }

    pub fn cells(&self) -> impl Iterator<Item = Place> + '_ {
        let [x, y, width, height] = self.around;
        let (w, h) = (width / self.columns as f64, height / self.rows as f64);
        (0..self.columns * self.rows).map(move |i| {
            [
                x + w * (i % self.columns) as f64,
                y + h * (i / self.columns) as f64,
                w,
                h,
            ]
        })
    }

    /// The cell with a number, from 1
    pub fn cell(&self, number: usize) -> Option<Place> {
        self.cells().nth(number.checked_sub(1)?)
    }

    /// Smaller than this, numbers would hide what they are for.
    pub fn within(&self, number: usize) -> Option<Self> {
        let around = self.cell(number)?;
        (around[2].min(around[3]) >= 24.0).then_some(Self {
            around,
            columns: 3,
            rows: 3,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Do {
        Click,
        Right,
        Grid,
        Scroll,
    }

    #[test]
    fn phrases() {
        let all = [
            Phrase::new(Do::Click, "click {}|press {}|tap {}"),
            Phrase::new(Do::Right, "right click {}|open menu of {}"),
            Phrase::new(Do::Grid, "show grid|grid"),
            Phrase::new(Do::Scroll, "scroll down"),
        ];
        let said = |text| find(&all, text);
        assert_eq!(said("Click Save."), Some((&Do::Click, "save".into())));
        assert_eq!(
            said("Right-click the Trash"),
            Some((&Do::Right, "the trash".into()))
        );
        assert_eq!(said("Show grid!"), Some((&Do::Grid, String::new())));
        assert_eq!(said("show the grid"), None);
        assert_eq!(said("click"), None);
        assert_eq!(after("Type Hello, World!", 1), "Hello, World!");
    }

    #[test]
    fn numbers() {
        for (text, n) in [
            ("12", 12),
            ("twenty-three", 23),
            ("One hundred and five.", 105),
            ("for", 4),
            ("nineteen", 19),
        ] {
            assert_eq!(number(text), Some(n), "{text}");
        }
        assert_eq!(number("go to"), None);
        assert_eq!(number(""), None);
    }

    #[test]
    fn names_that_are_close_enough() {
        let names = [
            "Save",
            "Save As…",
            "Cancel",
            "Notebook Settings",
            "Delete All Notes",
        ];
        let one = |said| choose(names, said);
        assert_eq!(one("save"), Found::One(0));
        assert_eq!(one("save as"), Found::One(1));
        assert_eq!(one("cancell"), Found::One(2));
        assert_eq!(one("note book settings"), Found::One(3));
        assert_eq!(one("settings"), Found::One(3));
        assert_eq!(one("delete"), Found::One(4));
        assert_eq!(one("banana"), Found::None);
        assert_eq!(
            choose(["Open", "Close", "Open"], "open"),
            Found::Several(vec![0, 2])
        );
    }

    #[test]
    fn grids() {
        let grid = Grid::first([0.0, 0.0, 1600.0, 1000.0]);
        assert!((30..=50).contains(&(grid.columns * grid.rows)));
        assert_eq!(grid.cell(1).unwrap()[..2], [0.0, 0.0]);
        assert_eq!(grid.cell(0), None);
        assert_eq!(grid.cell(1000), None);
        let inner = grid.within(2).unwrap();
        assert_eq!(inner.cells().count(), 9);
        assert!(inner.within(5).unwrap().within(5).is_none());
    }
}
