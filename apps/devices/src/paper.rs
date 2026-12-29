//! The recovery kit: a page with a QR code and the same thing as words, for those who want to have it. `print-dialog` only
//! takes files, so the page is in a folder that nobody else can read, for as long as that is open.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use byo_kit::{files, folders};

use crate::qr;

const TITLE: &str = "Recovery Kit";
/// Nothing in here may have parentheses or backslashes, which mean something in a PDF, or anything but ASCII.
const NOTES: [&str; 4] = [
    "This page gets you back in to your BYO/OS account if you lose all of your devices.",
    "On a new device, open Devices, and choose \"Get Back In to Your Account\".",
    "Anyone who has this page can take over your account. Keep it in a safe place, never",
    "enter what is on it on a website, and never tell it to anyone.",
];
const FILE: &str = "recovery-kit.pdf";
/// A comment with this has the words again, so that the file can be opened.
const MARK: &str = "%words: ";
/// Files that we have made are much smaller.
const LONGEST: u64 = 1 << 20;
/// How wide the QR code is on paper, in points
const WIDTH: usize = 220;

/// What gets someone back in, in both forms
#[derive(Clone, PartialEq)]
pub struct Kit {
    /// For the QR code
    pub text: String,
    pub words: Vec<String>,
}

/// Twenty-four words, which can be numbered. `None` if it is something else, as what is on a page has to be like that.
pub fn read(words: &str) -> Option<Vec<String>> {
    let is_number = |w: &&str| w.trim_end_matches('.').parse::<u8>().is_ok();
    let all = words.split_whitespace().filter(|w| !is_number(w)).take(25);
    let all: Vec<String> = all.map(str::to_lowercase).collect();
    let is_word = |w: &String| w.len() <= 16 && w.bytes().all(|b| b.is_ascii_lowercase());
    (all.len() == 24 && all.iter().all(is_word)).then_some(all)
}

/// The words in a file that someone has saved
pub fn open(path: &Path) -> Option<Vec<String>> {
    // Reading others could take forever.
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    let file = File::open(path).ok()?;
    file.take(LONGEST).read_to_end(&mut data).ok()?;
    let data = String::from_utf8_lossy(&data);
    let marked = data.lines().find_map(|line| line.strip_prefix(MARK));
    read(marked.unwrap_or(&data))
}

/// The page, with fonts that every program for PDFs has. Nothing in it needs to be escaped, see [`read`].
pub fn pdf(kit: &Kit) -> Vec<u8> {
    let mut page = format!("BT /F1 22 Tf 72 760 Td ({TITLE}) Tj ET\n");
    for (i, note) in NOTES.iter().enumerate() {
        let _ = writeln!(page, "BT /F2 11 Tf 72 {} Td ({note}) Tj ET", 730 - i * 16);
    }
    if let Some((side, dark)) = qr::squares(&kit.text) {
        let size = WIDTH as f64 / side as f64;
        for (i, _) in dark.iter().enumerate().filter(|(_, is_dark)| **is_dark) {
            let x = 187.0 + (i % side) as f64 * size;
            let y = 640.0 - (i / side + 1) as f64 * size;
            // A bit larger, so that there are no lines between them.
            let size = size + 0.05;
            let _ = writeln!(page, "{x:.2} {y:.2} {size:.2} {size:.2} re f");
        }
    }
    let _ = writeln!(page, "BT /F2 9 Tf 72 370 Td (The same as words:) Tj ET");
    for (i, word) in kit.words.iter().enumerate() {
        let (x, y) = (72 + i / 8 * 150, 350 - i % 8 * 14);
        let _ = writeln!(page, "BT /F3 9 Tf {x} {y} Td ({:2}. {word}) Tj ET", i + 1);
    }
    let font = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} >>");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
        font("Helvetica-Bold"),
        font("Helvetica"),
        font("Courier"),
    ];
    let mut out = format!("%PDF-1.4\n{MARK}{}\n", kit.words.join(" "));
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let table = out.len();
    let count = objects.len() + 1;
    let _ = write!(out, "xref\n0 {count}\n0000000000 65535 f \n");
    for place in places {
        let _ = write!(out, "{place:010} 00000 n \n");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
    );
    out.into_bytes()
}

/// Where the page is while someone prints it: in memory if there is a folder for that.
pub fn folder() -> PathBuf {
    let memory = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let memory = memory.filter(|m| m.is_absolute());
    memory
        .unwrap_or_else(folders::cache)
        .join("byo-os/device-center")
}

pub fn store(folder: &Path, kit: &Kit) -> io::Result<PathBuf> {
    folders::keep_private(folder)?;
    let path = folder.join(FILE);
    files::store(&path, pdf(kit))?;
    Ok(path)
}

/// It is also done at the start, in case we have crashed.
pub fn remove(folder: &Path) {
    if let Err(e) = fs::remove_file(folder.join(FILE))
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("can't remove the page with the recovery kit: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Kit {
        Kit {
            text: "byo1:abc".into(),
            words: read(&"abandon ".repeat(24)).unwrap(),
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
    fn a_page_that_can_be_read() {
        let pdf = String::from_utf8(pdf(&kit())).unwrap();
        assert!(pdf.contains("(24. abandon) Tj") && pdf.contains(" re f\n"));
        // Everything is where the table at the end says.
        let table = pdf.rsplit("startxref\n").next().unwrap();
        let table: usize = table.lines().next().unwrap().parse().unwrap();
        assert!(pdf[table..].starts_with("xref\n0 8\n"));
        let places = pdf[table..].lines().skip(3).take(7);
        for (i, line) in places.enumerate() {
            assert_eq!(line.len(), 19);
            let place: usize = line[..10].parse().unwrap();
            assert!(pdf[place..].starts_with(&format!("{} 0 obj", i + 1)));
        }
        let page = pdf.split("stream\n").nth(1).unwrap();
        let page = page.strip_suffix("\nend").unwrap();
        assert!(pdf.contains(&format!("/Length {} ", page.len())));
    }

    #[test]
    fn a_saved_page_can_be_opened() {
        let folder = std::env::temp_dir().join(format!("byo-kit-{}", std::process::id()));
        let path = store(&folder, &kit()).unwrap();
        assert_eq!(open(&path), Some(kit().words));
        fs::write(&path, b"\xff something else").unwrap();
        assert_eq!(open(&path), None);
        assert_eq!(open(&folder), None);
        remove(&folder);
        assert!(!path.exists());
        fs::remove_dir(&folder).unwrap();
    }
}
