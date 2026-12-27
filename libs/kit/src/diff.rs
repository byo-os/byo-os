//! What is different between two texts, line by line or word by word.

use std::ops::Range;

/// Lines around a change that are shown, too
const AROUND: usize = 3;

/// More work than this isn't worth it: everything counts as different then.
const MOST: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Same,
    Old,
    New,
}

/// Lines of one kind next to each other
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub kind: Kind,
    pub lines: Vec<String>,
}

/// Changes close to each other, with what is around them
#[derive(Debug, Clone, PartialEq)]
pub struct Hunk {
    /// The numbers of the first line, from 1, in the old and the new text
    pub at: (usize, usize),
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
}

/// Whether each line of the two is in both, in the same order
fn compare(old: &[&str], new: &[&str]) -> Vec<Kind> {
    let same_start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[same_start..], &new[same_start..]);
    let ends = old.iter().rev().zip(new.iter().rev());
    let same_end = ends.take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[..old.len() - same_end], &new[..new.len() - same_end]);
    let mut all = vec![Kind::Same; same_start];
    match old.len().saturating_mul(new.len()) > MOST {
        true => {
            all.extend(old.iter().map(|_| Kind::Old));
            all.extend(new.iter().map(|_| Kind::New));
        }
        false => middle(old, new, &mut all),
    }
    all.extend(std::iter::repeat_n(Kind::Same, same_end));
    all
}

/// The longest common subsequence
fn middle(old: &[&str], new: &[&str], all: &mut Vec<Kind>) {
    let width = new.len() + 1;
    // How many lines the rests from there on have in common
    let mut common = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i * width + j] = match old[i] == new[j] {
                true => common[(i + 1) * width + j + 1] + 1,
                false => common[(i + 1) * width + j].max(common[i * width + j + 1]),
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let is_same = i < old.len() && j < new.len() && old[i] == new[j];
        let is_old = j == new.len()
            || (i < old.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]);
        let kind = match (is_same, is_old) {
            (true, _) => Kind::Same,
            (_, true) => Kind::Old,
            _ => Kind::New,
        };
        i += usize::from(kind != Kind::New);
        j += usize::from(kind != Kind::Old);
        all.push(kind);
    }
}

pub fn diff(old: &str, new: &str) -> Diff {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let kinds = compare(&old, &new);
    let count = |kind| kinds.iter().filter(|k| **k == kind).count();
    let mut out = Diff {
        hunks: Vec::new(),
        added: count(Kind::New),
        removed: count(Kind::Old),
    };
    // Which of them are close enough to a change
    let mut is_shown = vec![false; kinds.len()];
    for (i, _) in kinds.iter().enumerate().filter(|(_, k)| **k != Kind::Same) {
        let end = (i + AROUND + 1).min(kinds.len());
        is_shown[i.saturating_sub(AROUND)..end].fill(true);
    }
    let (mut i, mut j) = (0, 0);
    let mut was_shown = false;
    for (kind, is_shown) in kinds.into_iter().zip(is_shown) {
        if is_shown {
            if !was_shown {
                out.hunks.push(Hunk {
                    at: (i + 1, j + 1),
                    runs: Vec::new(),
                });
            }
            let line = if kind == Kind::New { new[j] } else { old[i] };
            let runs = &mut out.hunks.last_mut().expect("there is one now").runs;
            match runs.last_mut().filter(|r| r.kind == kind) {
                Some(run) => run.lines.push(line.to_owned()),
                None => runs.push(Run {
                    kind,
                    lines: vec![line.to_owned()],
                }),
            }
        }
        was_shown = is_shown;
        i += usize::from(kind != Kind::New);
        j += usize::from(kind != Kind::Old);
    }
    out
}

/// Words, and each sign and space between them
fn words(text: &str) -> Vec<&str> {
    // Those of Chinese and Japanese have no spaces between them.
    let is_letter = |c: char| (c.is_alphanumeric() && c < '\u{2e80}') || matches!(c, '\'' | '’');
    let mut all = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if !is_letter(c) {
            all.extend((start < at).then(|| &text[start..at]));
            start = at + c.len_utf8();
            all.push(&text[at..start]);
        }
    }
    all.extend((start < text.len()).then(|| &text[start..]));
    all
}

/// The two texts in parts that are in both, or only in one of them. What is left out comes before what is there
/// instead of it.
pub fn by_word(old: &str, new: &str) -> Vec<(Kind, String)> {
    let (old, new) = (words(old), words(new));
    let (mut i, mut j) = (0, 0);
    let mut all: Vec<(Kind, String)> = Vec::new();
    // What is new since the last word that is in both
    let mut added = String::new();
    let add = |all: &mut Vec<(Kind, String)>, kind, text: &str| match all.last_mut() {
        Some((last, before)) if *last == kind => before.push_str(text),
        _ => all.push((kind, text.to_owned())),
    };
    for kind in compare(&old, &new) {
        match kind {
            Kind::Old => add(&mut all, kind, old[i]),
            Kind::New => added += new[j],
            Kind::Same => {
                if !added.is_empty() {
                    add(&mut all, Kind::New, &std::mem::take(&mut added));
                }
                add(&mut all, kind, old[i]);
            }
        }
        i += usize::from(kind != Kind::New);
        j += usize::from(kind != Kind::Old);
    }
    if !added.is_empty() {
        add(&mut all, Kind::New, &added);
    }
    all
}

/// What has to be replaced to make the new text out of the old one: where, in characters of the old one, and what
/// comes there. From start to end.
pub fn edits(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let mut all: Vec<(Range<usize>, String)> = Vec::new();
    let mut at = 0;
    for (kind, text) in by_word(old, new) {
        let count = text.chars().count();
        match kind {
            Kind::Same => at += count,
            Kind::Old => {
                all.push((at..at + count, String::new()));
                at += count;
            }
            Kind::New => match all.last_mut() {
                Some((range, there)) if range.end == at && there.is_empty() => *there = text,
                _ => all.push((at..at, text)),
            },
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_by_word() {
        assert_eq!(
            words("I’m  a b, 中文"),
            ["I’m", " ", " ", "a", " ", "b", ",", " ", "中", "文"]
        );
        let part = |kind, text: &str| (kind, text.to_owned());
        let all = by_word("This are a test", "This is a small test");
        let expected = [
            part(Kind::Same, "This "),
            part(Kind::Old, "are"),
            part(Kind::New, "is"),
            part(Kind::Same, " a"),
            part(Kind::New, " small"),
            part(Kind::Same, " test"),
        ];
        assert_eq!(all, expected);
        assert!(by_word("", "").is_empty());
        assert_eq!(by_word("", "a b"), [part(Kind::New, "a b")]);
    }

    #[test]
    fn replacing() {
        let all = [
            ("This are a test", "This is a small test"),
            ("äöü ß 中文", "äöu ß 中国文"),
            ("", "new"),
            ("gone", ""),
            ("a b c", "c b a"),
            ("same", "same"),
        ];
        for (old, new) in all {
            let mut text: Vec<char> = old.chars().collect();
            for (range, with) in edits(old, new).into_iter().rev() {
                text.splice(range, with.chars());
            }
            assert_eq!(text.into_iter().collect::<String>(), new);
        }
        assert!(edits("same", "same").is_empty());
        assert_eq!(edits("a b", "a c"), [(2..3, "c".to_owned())]);
    }

    /// As `diff -u` writes it
    fn show(old: &str, new: &str) -> String {
        let mut out = String::new();
        for hunk in diff(old, new).hunks {
            out += &format!("@{},{}\n", hunk.at.0, hunk.at.1);
            for run in hunk.runs {
                let sign = match run.kind {
                    Kind::Same => ' ',
                    Kind::Old => '-',
                    Kind::New => '+',
                };
                for line in run.lines {
                    out += &format!("{sign}{line}\n");
                }
            }
        }
        out
    }

    #[test]
    fn changes() {
        assert_eq!(show("a\nb\n", "a\nb\n"), "");
        assert_eq!(show("", "a\nb\n"), "@1,1\n+a\n+b\n");
        assert_eq!(show("a\nb\n", ""), "@1,1\n-a\n-b\n");
        assert_eq!(show("a\nb\nc\n", "a\nx\nc\n"), "@1,1\n a\n-b\n+x\n c\n");
        assert_eq!(show("a\nb\nc\n", "b\nc\nd\n"), "@1,1\n-a\n b\n c\n+d\n");
    }

    #[test]
    fn far_apart() {
        let old: Vec<String> = (1..=30).map(|i| i.to_string()).collect();
        let mut new = old.clone();
        new[4] = "x".into();
        new.remove(24);
        let found = diff(&old.join("\n"), &new.join("\n"));
        assert_eq!((found.added, found.removed), (1, 2));
        let places: Vec<_> = found.hunks.iter().map(|h| h.at).collect();
        assert_eq!(places, [(2, 2), (22, 22)]);
        assert_eq!(found.hunks[0].runs.len(), 4);
        assert_eq!(found.hunks[1].runs[0].lines, ["22", "23", "24"]);
    }

    #[test]
    fn too_large() {
        let old: String = (0..3000).map(|i| format!("a{i}\n")).collect();
        let new: String = (0..3000).map(|i| format!("b{i}\n")).collect();
        let found = diff(&format!("same\n{old}end"), &format!("same\n{new}end"));
        assert_eq!((found.added, found.removed), (3000, 3000));
    }
}
