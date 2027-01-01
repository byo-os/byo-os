//! How good and fast the guesses are with a model, with real sentences, one per line:
//! `cargo run -p byo-inference --release --example predictions -- model.gguf small_en.msgpack.gz sentences.txt [300]`

use std::path::Path;
use std::time::{Duration, Instant};

use byo_inference::model::Model;
use byo_inference::predict::{Predictor, Question};
use byo_words::{LONGER, Words, packed};

/// Numbers that are the same each time
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f64 {
        self.0 = { self.0 }
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / f64::from(1u32 << 31)
    }
}

/// How much the model counts for words that go on
const WEIGHTS: [f32; 5] = [0.0, 0.5, 1.0, 1.5, 2.0];

/// Where a letter is on a keyboard with keys of 39 × 54 points
fn center(letter: char) -> Option<(f64, f64)> {
    let rows = [(0.0, "qwertyuiop"), (0.5, "asdfghjkl"), (1.5, "zxcvbnm")];
    rows.iter().enumerate().find_map(|(row, (x, letters))| {
        let at = letters.find(letter)? as f64;
        Some((39.0 * (x + at + 0.5), 54.0 * (row as f64 + 0.5)))
    })
}

/// A word that someone draws, who is off by `blur` keys at each letter
fn draw(word: &str, blur: f64, chance: &mut Chance) -> Option<Vec<(f64, f64)>> {
    let mut path: Vec<(f64, f64)> = Vec::new();
    for letter in word.to_lowercase().chars() {
        // Two of the same are about a normal distribution.
        let mut off = || (chance.next() + chance.next() - 1.0) * 2.45 * blur * 39.0;
        let (x, y) = center(letter)?;
        let to = (x + off(), y + off());
        let from = path.last().copied().unwrap_or(to);
        for step in 1..=10 {
            let part = f64::from(step) / 10.0;
            path.push((
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            ));
        }
    }
    Some(path)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model, list, sentences, more @ ..] = &args[..] else {
        panic!("it needs a model, a list of words, and sentences");
    };
    let count = more.first().map_or(300, |n| n.parse().expect("a number"));
    let list = std::fs::read(list).expect("the list can be read");
    let words = Words::new(&packed::unpack(&list).expect("it is a list"), &[]);
    let start = Instant::now();
    let model = Model::load(Path::new(model)).expect("the model can be read");
    println!("loaded in {:?}", start.elapsed());
    let mut predictor = Predictor::new(model);
    let text = std::fs::read_to_string(sentences).expect("the sentences can be read");
    let mut chance = Chance(7);
    let (mut all, mut lengths) = (0, [0; 4]);
    let mut first = [[0; WEIGHTS.len()]; 4];
    let mut three = first;
    let (mut times, mut phrase_times) = (Vec::new(), Vec::new());
    // For each number of words: how often there was a phrase, and how often that was right
    let mut phrases = [[0; 2]; 7];
    let (mut saved, mut presses) = (0, 0);
    let (mut drawn, mut read) = (0, [0; WEIGHTS.len()]);
    for line in text.lines().take(count) {
        let parts: Vec<&str> = line.split(' ').collect();
        let at = 1 + (chance.next() * (parts.len() - 1) as f64) as usize;
        let word = parts[at].trim_matches(|c: char| !c.is_alphanumeric());
        let letters = word.chars().count();
        if letters < 2 || !word.chars().all(char::is_alphabetic) {
            continue;
        }
        all += 1;
        let before = format!("{} ", parts[..at].join(" "));
        if let Some(path) = draw(word, 0.4, &mut chance) {
            drawn += 1;
            let found = words.guess_path(&path, &center, 39.0, 8);
            let question = Question {
                before: before.clone(),
                words: found.iter().map(|g| g.text.clone()).collect(),
                ..Question::default()
            };
            let answer = predictor.answer(&question, &|| false);
            let scores = answer
                .expect("it can be computed")
                .expect("nobody stops")
                .scores;
            for (i, weight) in WEIGHTS.iter().enumerate() {
                let all = found.iter().zip(&scores);
                let all = all.map(|(g, s)| (g.text.to_lowercase(), g.score + weight * s));
                let best = all.max_by(|a, b| a.1.total_cmp(&b.1));
                read[i] += usize::from(best.is_some_and(|b| b.0 == word.to_lowercase()));
            }
        }
        for typed in 0..letters.min(4) {
            lengths[typed] += 1;
            let typed_text: String = word.chars().take(typed).collect();
            let guesses = words.guess_text(&typed_text, 1, 12);
            let mut question = Question {
                before: before.clone(),
                typed: typed_text.clone(),
                words: guesses.iter().map(|g| g.text.clone()).collect(),
                next: 12,
                wants_phrase: false,
            };
            let start = Instant::now();
            let answer = predictor.answer(&question, &|| false);
            let answer = answer.expect("it can be computed").expect("nobody stops");
            if typed > 0 {
                times.push(start.elapsed());
            }
            let own = guesses.iter().map(|g| (g.text.clone(), g.score));
            let mut found: Vec<(String, f32, f32)> = own
                .zip(&answer.scores)
                .map(|((w, own), score)| (w, own, *score))
                .collect();
            for (next, score) in answer.next {
                let more = next.chars().count() - typed;
                if let Some(common) = words.common(&next)
                    && !found.iter().any(|f| f.0 == next)
                {
                    found.push((next, common - LONGER * more as f32, score));
                }
            }
            for (i, weight) in WEIGHTS.iter().enumerate() {
                let rank = |f: &(String, f32, f32)| f.1 + weight * f.2;
                found.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
                let place = found.iter().position(|f| f.0 == word);
                first[typed][i] += usize::from(place == Some(0));
                three[typed][i] += usize::from(place.is_some_and(|p| p < 3));
            }
            question.wants_phrase = true;
            let start = Instant::now();
            let answer = predictor.answer(&question, &|| false);
            let answer = answer.expect("it can be computed").expect("nobody stops");
            phrase_times.push(start.elapsed());
            if let Some(phrase) = answer.phrase {
                let mine: Vec<&str> = phrase.split(' ').collect();
                let is_end = |c: char| !c.is_alphanumeric();
                let real: Vec<&str> = { parts[at..].iter() }
                    .map(|p| p.trim_end_matches(is_end))
                    .collect();
                let same = mine.iter().zip(&real).take_while(|(a, b)| a == b).count();
                phrases[mine.len().min(6)][0] += 1;
                phrases[mine.len().min(6)][1] += usize::from(same == mine.len());
                presses += phrase.chars().count();
                if same == mine.len() {
                    saved += phrase.chars().count() - typed;
                }
                if all % 12 == 0 {
                    println!("  {before:?} + {typed_text:?} -> {phrase:?}");
                }
            }
        }
    }
    println!("{all} words, weights {WEIGHTS:?}, right / among the first three in %");
    for typed in 0..4 {
        let of = |n: usize| 100.0 * n as f64 / f64::from(lengths[typed]);
        let row: Vec<String> = (0..WEIGHTS.len())
            .map(|i| format!("{:.0}/{:.0}", of(first[typed][i]), of(three[typed][i])))
            .collect();
        println!("{typed} letters: {}", row.join("  "));
    }
    let read = read.map(|n| (100 * n) / drawn.max(1));
    println!("{drawn} words that were drawn, right in %: {read:?}");
    for (count, [shown, right]) in phrases.iter().enumerate().filter(|(_, p)| p[0] > 0) {
        println!("{count} words: offered {shown} times, right {right} times");
    }
    println!("{saved} of {presses} characters of phrases were right");
    let middle = |times: &mut Vec<Duration>, part: usize| {
        times.sort();
        times[times.len() * part / 100]
    };
    println!(
        "words: half in {:?}, 95 % in {:?}; with phrases: half in {:?}, 95 % in {:?}",
        middle(&mut times, 50),
        middle(&mut times, 95),
        middle(&mut phrase_times, 50),
        middle(&mut phrase_times, 95)
    );
}
