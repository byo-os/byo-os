//! Pages to print or save, such as a recovery kit: a PDF of a single page (A4) with text and a QR code. Places on it are in points, from
//! the lower left corner, and where the text begins, or the upper left corner of a code.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use crate::files;
use crate::folders::{self, Temporary};
use crate::qr::Code;

/// Where lines begin
pub const LEFT: f64 = 72.0;
/// About so many letters are in a line of a paragraph.
const MOST: usize = 88;

/// Those that every program for PDFs has
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Font {
    Bold = 1,
    Plain = 2,
    Fixed = 3,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paper {
    content: String,
    comments: String,
    free: f64,
}

/// Letters of Windows-1252 that have another number in Unicode
const OTHERS: [(char, u8); 20] = [
    ('€', 0x80),
    ('‚', 0x82),
    ('„', 0x84),
    ('…', 0x85),
    ('Š', 0x8a),
    ('‹', 0x8b),
    ('Œ', 0x8c),
    ('Ž', 0x8e),
    ('‘', 0x91),
    ('’', 0x92),
    ('“', 0x93),
    ('”', 0x94),
    ('•', 0x95),
    ('–', 0x96),
    ('—', 0x97),
    ('š', 0x9a),
    ('›', 0x9b),
    ('œ', 0x9c),
    ('ž', 0x9e),
    ('Ÿ', 0x9f),
];

/// As the text of a PDF, whose fonts know the letters of Windows-1252. `None` if there is one that they don't have.
fn escaped(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            '\u{a1}'..='\u{ff}' => {
                let _ = write!(out, "\\{:03o}", u32::from(c));
            }
            _ => {
                let (_, code) = OTHERS.iter().find(|(other, _)| *other == c)?;
                let _ = write!(out, "\\{code:03o}");
            }
        }
    }
    Some(out)
}

/// Whether all characters can be on a page. A password would be another one without some of them.
pub fn can_show(text: &str) -> bool {
    escaped(text).is_some()
}

/// With usual spaces, as the fonts have no others. Not for passwords.
fn with_spaces(text: &str) -> String {
    text.replace(['\u{a0}', '\u{202f}'], " ")
}

/// Do something in the language of the person, or in English if one of these translations has letters that can't be on a page. Half of a page that
/// someone needs in an emergency would be worse than one in another language.
pub fn in_words<T>(translations: &[&str], f: impl FnOnce() -> T) -> T {
    match translations.iter().all(|t| can_show(&with_spaces(t))) {
        true => f(),
        false => crate::localized::within("en", f),
    }
}

/// Lines that are short enough for a page
fn in_lines(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("there is always one");
        if !line.is_empty() && line.chars().count() + word.chars().count() >= MOST {
            lines.push(word.to_owned());
            continue;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines
}

impl Paper {
    /// A page with a title at the top, and some paragraphs below it. There is space for others from [`Self::free`] on.
    pub fn new(title: &str, notes: &[&str]) -> Self {
        let mut paper = Self::default();
        paper.text(Font::Bold, 22, (LEFT, 760.0), title);
        paper.free = 730.0;
        for line in notes.iter().flat_map(|n| in_lines(n)) {
            paper.text(Font::Plain, 11, (LEFT, paper.free), &line);
            paper.free -= 15.0;
        }
        paper
    }

    /// The first line that is free below the paragraphs
    pub fn free(&self) -> f64 {
        self.free
    }

    /// A line of text. Nothing is written if a character of it can't be, see [`can_show`].
    pub fn text(&mut self, font: Font, size: u32, (x, y): (f64, f64), text: &str) {
        let text = match font {
            Font::Fixed => escaped(text),
            _ => escaped(&with_spaces(text)),
        };
        let Some(text) = text else {
            tracing::warn!("a line can't be written on paper");
            return;
        };
        let font = font as u8;
        let _ = writeln!(
            self.content,
            "BT /F{font} {size} Tf {x} {y} Td ({text}) Tj ET"
        );
    }

    pub fn code(&mut self, code: &Code, (x, y): (f64, f64), width: f64) {
        let size = width / code.side as f64;
        for (i, _) in code.dark.iter().enumerate().filter(|(_, dark)| **dark) {
            let x = x + (i % code.side) as f64 * size;
            let y = y - (i / code.side + 1) as f64 * size;
            // A bit larger, so that there are no lines between them
            let size = size + 0.05;
            let _ = writeln!(self.content, "{x:.2} {y:.2} {size:.2} {size:.2} re f");
        }
    }

    /// A line of the file that nobody sees, for programs that read it. It begins with a `%`.
    pub fn comment(&mut self, text: &str) {
        let text = text.replace(char::is_control, " ");
        let _ = writeln!(self.comments, "%{text}");
    }

    pub fn pdf(&self) -> Vec<u8> {
        let font = |name: &str| {
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
            )
        };
        let page = &self.content;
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
        let mut out = format!("%PDF-1.4\n{}", self.comments);
        let mut places = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            places.push(out.len());
            let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", i + 1);
        }
        let table = out.len();
        let count = objects.len() + 1;
        let _ = write!(out, "xref\n0 {count}\n0000000000 65535 f \n");
        for place in places {
            let _ = writeln!(out, "{place:010} 00000 n ");
        }
        let _ = write!(
            out,
            "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
        );
        out.into_bytes()
    }
}

/// A page while someone prints it, as `print-dialog` only takes files. It is removed when this is dropped.
#[derive(Debug)]
pub struct Kept {
    path: PathBuf,
    _folder: Temporary,
}

impl Kept {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Keep it where nobody else can read it: in memory, if the system has a folder for that. `program` is what the folder is called, which is
/// also for [`folders::tidy`] at the start of the program, in case it crashed with a page.
pub fn keep(program: &str, file: &str, pdf: &[u8]) -> io::Result<Kept> {
    let folder = folders::temporary(program)?;
    let path = folder.join(file);
    files::store(&path, pdf)?;
    Ok(Kept {
        path,
        _folder: folder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qr;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn a_page_that_can_be_read() {
        let mut paper = Paper::new("Kit", &["One", "Two"]);
        paper.text(Font::Fixed, 12, (LEFT, 618.0), "a (b) \\ ü");
        paper.text(Font::Fixed, 12, (LEFT, 600.0), "пароль");
        paper.code(&qr::code("byo1:abc").unwrap(), (187.0, 640.0), 220.0);
        paper.comment("words: a\nb");
        let pdf = String::from_utf8(paper.pdf()).unwrap();
        assert!(pdf.starts_with("%PDF-1.4\n%words: a b\n1 0 obj\n"));
        assert!(pdf.contains("BT /F1 22 Tf 72 760 Td (Kit) Tj ET\n"));
        assert!(pdf.contains("BT /F2 11 Tf 72 715 Td (Two) Tj ET\n"));
        assert!(pdf.contains("(a \\(b\\) \\\\ \\374) Tj") && pdf.contains(" re f\n"));
        assert_eq!(pdf.matches(" Tj").count(), 4);
        // Everything is where the table at the end says.
        let table = pdf.rsplit("startxref\n").next().unwrap();
        let table: usize = table.lines().next().unwrap().parse().unwrap();
        assert!(pdf[table..].starts_with("xref\n0 8\n"));
        for (i, line) in pdf[table..].lines().skip(3).take(7).enumerate() {
            assert_eq!(line.len(), 19);
            let place: usize = line[..10].parse().unwrap();
            assert!(pdf[place..].starts_with(&format!("{} 0 obj", i + 1)));
        }
        let page = pdf.split("stream\n").nth(1).unwrap();
        let page = page.strip_suffix("\nend").unwrap();
        assert!(pdf.contains(&format!("/Length {} ", page.len())));
    }

    #[test]
    fn what_can_be_written() {
        assert!(can_show("Größe (1)"));
        assert!(!can_show("пароль") && !can_show("a\nb"));
    }

    #[test]
    fn nobody_else_can_read_it() {
        let name = format!("byo-kit-paper-{}", std::process::id());
        let kept = keep(&name, "kit.pdf", b"x").unwrap();
        let path = kept.path().to_owned();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(kept);
        assert!(!path.exists() && !path.parent().unwrap().exists());
    }
}
