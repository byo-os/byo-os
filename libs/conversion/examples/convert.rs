//! Converts lines of the standard input: `convert <folder with the dictionaries> japanese|simplified|traditional`.
//! After a tab, a line can have what should come out. Then it only shows those that are different, and counts them.
//! `BYO_FUZZY=1` turns on all similar sounds of Chinese.

use byo_conversion::{Chinese, Fuzzy, Japanese, Variant};
use std::io::BufRead;
use std::path::Path;
use std::time::{Duration, Instant};

enum Converter {
    Japanese(Japanese),
    Chinese(Box<Chinese>),
}

fn main() -> std::io::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [folder, language] = arguments.as_slice() else {
        return Err(std::io::Error::other("it needs a folder and a language"));
    };
    let folder = Path::new(folder);
    let started = Instant::now();
    let chinese = |variant| {
        let on = std::env::var_os("BYO_FUZZY").is_some();
        let fuzzy = Fuzzy {
            retroflex: on,
            nasal: on,
            n_l: on,
            f_h: on,
        };
        Chinese::open(folder, variant)
            .map(|chinese| Converter::Chinese(Box::new(chinese.with_fuzzy(fuzzy))))
    };
    let converter = match language.as_str() {
        "japanese" => Converter::Japanese(Japanese::open(folder)?),
        "simplified" => chinese(Variant::Simplified)?,
        _ => chinese(Variant::Traditional)?,
    };
    let opened = started.elapsed();
    let (mut total, mut right) = (0u32, 0);
    let (mut longest, mut all) = (Duration::ZERO, Duration::ZERO);
    let (mut length, mut same) = (0, 0);
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let (typed, expected) = match line.split_once('\t') {
            Some((typed, expected)) => (typed, Some(expected)),
            None => (line.as_str(), None),
        };
        let started = Instant::now();
        let (text, shown) = match &converter {
            Converter::Japanese(japanese) => {
                let parts: Vec<String> = japanese
                    .convert(typed)
                    .into_iter()
                    .map(|part| part.text)
                    .collect();
                (parts.concat(), parts.join("|"))
            }
            Converter::Chinese(chinese) => {
                let text = chinese
                    .candidates(typed, 1)
                    .pop()
                    .map_or(String::new(), |first| first.text);
                (text.clone(), text)
            }
        };
        let took = started.elapsed();
        longest = longest.max(took);
        all += took;
        total += 1;
        if let Some(expected) = expected {
            length += expected.chars().count();
            same += text
                .chars()
                .zip(expected.chars())
                .filter(|(a, b)| a == b)
                .count();
            if text == expected {
                right += 1;
            } else {
                println!("{shown}   {expected}");
            }
            continue;
        }
        println!("{shown} ({took:?})");
        match &converter {
            Converter::Japanese(japanese) => {
                let segments = japanese.convert(typed);
                for (index, segment) in segments.iter().enumerate() {
                    println!(
                        "  {}: {}",
                        segment.reading,
                        texts(&japanese.candidates(&segments, index))
                    );
                }
                println!("  → {}", texts(&japanese.predict(typed, 8)));
            }
            Converter::Chinese(chinese) => {
                println!("  {}", chinese.split(typed).join(" "));
                println!("  {}", texts(&chinese.candidates(typed, 200)));
            }
        }
    }
    eprintln!(
        "opened in {opened:?}, {right} of {total} right, {:.1} % of the characters, {:?} each, {longest:?} at most",
        f64::from(same as u32) * 100.0 / f64::from(length.max(1) as u32),
        all / total.max(1),
    );
    Ok(())
}

fn texts(list: &[byo_conversion::Candidate]) -> String {
    let texts: Vec<String> = list
        .iter()
        .take(20)
        .map(|one| format!("{}{}", one.text, one.length))
        .collect();
    format!("{} ({})", texts.join(" "), list.len())
}
