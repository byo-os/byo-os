//! The recovery kit: a page with a QR code and the same thing as words, for those who want to have it.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use byo_kit::paper::{Font, Kept, LEFT, Paper, keep};
use byo_kit::qr;
use byo_kit::{tr_later, tr_now};

const NOTES: [&str; 3] = [
    tr_later!(
        "With this page, you can recover your BYO/OS account if you lose all of your devices."
    ),
    tr_later!("On a new device, open Settings, and choose “Set Up Account” and “Sign In…”."),
    tr_later!(
        "Anyone who has this page can use your account. Keep it in a safe place, never enter what is on it on a website, and never \
         tell it to anyone."
    ),
];
const TITLE: &str = tr_later!("Recovery Kit");
const WORDS: &str = tr_later!("The same as words:");
const SERVER_OF: &str = tr_later!("Server of the account:");
/// What the folder is called that has the page while it is printed
pub const FOLDER: &str = "byo-recovery-kit";
/// A line with this has the words again, so that the file can be opened.
const MARK: &str = "words: ";
/// The same for where the account is, without which the words are of no use
const SERVER: &str = "server: ";
/// Files that we have made are much smaller.
const LONGEST: u64 = 1 << 20;

/// What gets someone back in, in both forms
#[derive(Clone, PartialEq)]
pub struct Kit {
    /// For the QR code
    pub text: String,
    pub words: Vec<String>,
    pub server: String,
}

/// Twenty-four words, which can be numbered. `None` if it is something else, as what is on a page has to be like that.
pub fn read(words: &str) -> Option<Vec<String>> {
    let is_number = |w: &&str| w.trim_end_matches('.').parse::<u8>().is_ok();
    let all = words.split_whitespace().filter(|w| !is_number(w)).take(25);
    let all: Vec<String> = all.map(str::to_lowercase).collect();
    let is_word = |w: &String| w.len() <= 16 && w.bytes().all(|b| b.is_ascii_lowercase());
    (all.len() == 24 && all.iter().all(is_word)).then_some(all)
}

/// The words in a file that someone has saved, and the server, which isn't in older ones
pub fn open(path: &Path) -> Option<(Vec<String>, String)> {
    // Reading others could take forever.
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    let file = File::open(path).ok()?;
    file.take(LONGEST).read_to_end(&mut data).ok()?;
    let data = String::from_utf8_lossy(&data);
    let marked = |mark: &str| {
        let mark = format!("%{mark}");
        data.lines().find_map(|line| line.strip_prefix(&*mark))
    };
    let server = marked(SERVER).map_or("", str::trim);
    let server = Some(server).filter(|s| crate::steps::is_server(s));
    let words = read(marked(MARK).unwrap_or(&data))?;
    Some((words, server.unwrap_or_default().to_owned()))
}

pub fn pdf(kit: &Kit) -> Vec<u8> {
    let all: Vec<&str> = (NOTES.into_iter().chain([TITLE, WORDS, SERVER_OF]))
        .map(|t| tr_now!(t))
        .collect();
    byo_kit::paper::in_words(&all, || page(kit))
}

fn page(kit: &Kit) -> Vec<u8> {
    let mut paper = Paper::new(tr_now!(TITLE), &NOTES.map(|n| tr_now!(n)));
    if let Some(code) = qr::code(&kit.text) {
        let top = paper.free().min(640.0);
        let side = (top - 400.0).min(220.0);
        paper.code(&code, ((595.0 - side) / 2.0, top), side);
    }
    paper.text(Font::Plain, 9, (LEFT, 370.0), tr_now!(WORDS));
    for (i, word) in kit.words.iter().enumerate() {
        let place = (LEFT + (i / 8 * 150) as f64, 350.0 - (i % 8 * 14) as f64);
        let line = format!("{:2}. {word}", i + 1);
        paper.text(Font::Fixed, 9, place, &line);
    }
    paper.comment(&format!("{MARK}{}", kit.words.join(" ")));
    if !kit.server.is_empty() {
        paper.text(Font::Plain, 9, (LEFT, 222.0), tr_now!(SERVER_OF));
        paper.text(Font::Fixed, 9, (LEFT + 150.0, 222.0), &kit.server);
        paper.comment(&format!("{SERVER}{}", kit.server));
    }
    paper.pdf()
}

/// The page, for as long as someone prints it
pub fn store(kit: &Kit) -> io::Result<Kept> {
    keep(FOLDER, "recovery-kit.pdf", &pdf(kit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Kit {
        Kit {
            text: "byo1:abc".into(),
            words: read(&"abandon ".repeat(24)).unwrap(),
            server: "devices.example.org".into(),
        }
    }

    #[test]
    fn only_words() {
        let words = "word ".repeat(24);
        assert_eq!(read(&words).unwrap().len(), 24);
        assert!(read(&"word ".repeat(23)).is_none());
        assert!(read(&"word ".repeat(25)).is_none());
        assert!(read(&words.replacen("word", "wo)rd", 1)).is_none());
        let numbered: String = (1..=24).map(|i| format!("{i}. Word\n")).collect();
        assert_eq!(read(&numbered), read(&words));
    }

    #[test]
    fn a_saved_page_can_be_opened() {
        let kept = store(&kit()).unwrap();
        let path = kept.path().to_owned();
        let page = String::from_utf8(fs::read(&path).unwrap()).unwrap();
        assert!(page.contains("(24. abandon) Tj") && page.contains(" re f\n"));
        assert_eq!(open(&path), Some((kit().words, kit().server)));
        fs::write(&path, b"\xff something else").unwrap();
        assert_eq!(open(&path), None);
        assert_eq!(open(path.parent().unwrap()), None);
    }
}
