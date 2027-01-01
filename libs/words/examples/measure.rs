//! How good and fast the guesses are, with real words: `cargo run -p byo-words --release --example measure -- en.txt [en.aff en.dic]`

use std::time::Instant;

use byo_words::{Touch, Words, expand, fold};

type Point = (f64, f64);

fn center(letter: char) -> Option<Point> {
    let rows = [("qwertyuiop", 0.5), ("asdfghjkl", 1.0), ("zxcvbnm", 2.0)];
    let mut rows = rows.iter().enumerate();
    rows.find_map(|(y, (row, left))| {
        let x = row.find(letter)?;
        Some(((x as f64 + left) * 39.0, (y as f64 + 0.5) * 54.0))
    })
}

/// Numbers that are the same each time, around 0, as fingers miss things
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / f64::from(1u32 << 31)
    }

    fn around(&mut self) -> f64 {
        (0..12).map(|_| self.next()).sum::<f64>() - 6.0
    }
}

fn touch(at: Point) -> Touch {
    let cost = |c: char| {
        let (x, y) = center(c)?;
        let far = ((at.0 - x) / 39.0 / 0.42).powi(2) + ((at.1 - y) / 54.0 / 0.42).powi(2);
        Some((c, far as f32 / 2.0))
    };
    let all: Vec<(char, f32)> = ('a'..='z').filter_map(cost).collect();
    let best = all.iter().map(|(_, c)| *c).fold(f32::MAX, f32::min);
    let all = all.into_iter().map(|(c, cost)| (c, cost - best));
    Touch {
        letters: all.filter(|(_, cost)| *cost < 7.0).collect(),
    }
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let read = |at: usize| {
        files
            .get(at)
            .map(|f| std::fs::read_to_string(f).unwrap_or_default())
    };
    let counts = read(0).unwrap_or_default();
    let start = Instant::now();
    let dictionary = match (read(1), read(2)) {
        (Some(aff), Some(dic)) => expand(&aff, &dic),
        _ => Vec::new(),
    };
    println!("{} forms in {:?}", dictionary.len(), start.elapsed());
    let start = Instant::now();
    let words = Words::new(&counts, &dictionary);
    println!("{} words in {:?}", words.len(), start.elapsed());
    let wanted: Vec<&str> = counts.lines().filter_map(|l| l.split(' ').next()).collect();
    let fits = |w: &&&str| w.len() > 2 && w.chars().all(|c| c.is_ascii_lowercase());
    let wanted: Vec<&str> = wanted.iter().filter(fits).take(1500).copied().collect();
    let mut chance = Chance(7);
    for off in [0.25, 0.35, 0.45] {
        let (mut keys, mut first, mut three) = (0, 0, 0);
        let start = Instant::now();
        for word in &wanted {
            let points = word.chars().filter_map(center);
            let points = points.map(|(x, y)| {
                (
                    x + chance.around() * off * 39.0,
                    y + chance.around() * off * 39.0,
                )
            });
            let touches: Vec<Touch> = points.map(touch).collect();
            let typed: String = touches
                .iter()
                .filter_map(|t| t.letters.iter().min_by(|a, b| a.1.total_cmp(&b.1)))
                .map(|l| l.0)
                .collect();
            keys += usize::from(typed == **word);
            let found = words.guess(&touches, &typed, 2, 3);
            first += usize::from(found.first().is_some_and(|g| fold(&g.text) == fold(word)));
            three += usize::from(found.iter().any(|g| fold(&g.text) == fold(word)));
        }
        let of = |n: usize| 100.0 * n as f64 / wanted.len() as f64;
        println!(
            "fingers off by {off} keys: {:.1} % right as typed, {:.1} % corrected, {:.1} % in the first three, {:?} each",
            of(keys),
            of(first),
            of(three),
            start.elapsed() / wanted.len() as u32
        );
    }
    for off in [0.0, 0.2, 0.35] {
        let (mut first, mut three) = (0, 0);
        let start = Instant::now();
        for word in &wanted {
            let corners = word.chars().filter_map(center);
            let corners: Vec<Point> = corners
                .map(|(x, y)| {
                    (
                        x + chance.around() * off * 39.0,
                        y + chance.around() * off * 39.0,
                    )
                })
                .collect();
            let mut path = Vec::new();
            for pair in corners.windows(2) {
                for i in 0..10 {
                    let part = f64::from(i) / 10.0;
                    path.push((
                        pair[0].0 + (pair[1].0 - pair[0].0) * part,
                        pair[0].1 + (pair[1].1 - pair[0].1) * part,
                    ));
                }
            }
            path.extend(corners.last());
            let found = words.guess_path(&path, &center, 39.0, 3);
            first += usize::from(found.first().is_some_and(|g| fold(&g.text) == fold(word)));
            three += usize::from(found.iter().any(|g| fold(&g.text) == fold(word)));
        }
        let of = |n: usize| 100.0 * n as f64 / wanted.len() as f64;
        println!(
            "paths off by {off} keys: {:.1} % right, {:.1} % in the first three, {:?} each",
            of(first),
            of(three),
            start.elapsed() / wanted.len() as u32
        );
    }
}
