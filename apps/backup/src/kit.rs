//! The backup key: a page with the password of the backups, also as a QR code. `print-dialog` only takes files, so the page is
//! in a folder that nobody else can read, for as long as that is open.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use byo_kit::icons::Picture;
use byo_kit::{files, folders};
use byo_kit::{here, tr_later};
use qrcode::{Color, EcLevel, QrCode};

const FILE: &str = "backup-key.pdf";
/// Pixels for each square, and how much light there has to be around all of them, in squares
const PIXELS: usize = 8;
const QUIET: usize = 4;
/// How wide the code is on the screen, about, and on paper, in points
const WIDTH: usize = 200;
const PAPER_WIDTH: usize = 180;
/// So many letters of the password fit into a line on paper.
const LINE: usize = 64;
/// The code begins below those.
const MOST_LINES: usize = 5;

/// About so many letters of other text
const TEXT_LINE: usize = 88;

const TITLE: &str = tr_later!("Backup Key");
const PASSWORD: &str = tr_later!("Password:");
// Translators: instead of a password that can’t be printed as text, above a QR code
const ONLY_CODE: &str = tr_later!("only in the code below");

const NOTES: [&str; 3] = [
    tr_later!("This page opens the backups of your computer if you lose it."),
    tr_later!(
        "On a new computer, open Backups, choose “Add Location”, and select the disk or device with the backup. \
         Then enter this password, or scan the code."
    ),
    tr_later!(
        "Anyone who has this page and your backup can read your files. Keep it in a safe place."
    ),
];

#[derive(Clone, PartialEq)]
pub struct Kit {
    pub password: String,
    /// For the QR code
    pub code: String,
}

/// How many squares are next to each other, and which are dark, row after row
fn squares(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let dark = code.to_colors().into_iter().map(|c| c == Color::Dark);
    Some((code.width(), dark.collect()))
}

/// The code for the screen, with how wide it should be there, so that each square is a whole number of pixels. It is always dark
/// on light, as many cameras can't read it otherwise.
pub fn picture(text: &str) -> Option<(Picture, usize)> {
    let (squares, dark) = squares(text)?;
    let all = squares + 2 * QUIET;
    let is_dark = |x: usize, y: usize| {
        let (Some(x), Some(y)) = (x.checked_sub(QUIET), y.checked_sub(QUIET)) else {
            return false;
        };
        x < squares && y < squares && dark[y * squares + x]
    };
    let side = all * PIXELS;
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let light = if is_dark(x / PIXELS, y / PIXELS) {
                0
            } else {
                255
            };
            rgba.extend([light, light, light, 255]);
        }
    }
    let size = u32::try_from(side).ok()?;
    let picture = Picture {
        width: size,
        height: size,
        rgba,
    };
    Some((picture, all * (WIDTH / all).max(3)))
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

/// As the text of a PDF, whose fonts know the letters of Windows-1252. `None` if there is one that they don't have, as the
/// password would be another one then.
fn escaped(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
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

/// With usual spaces, as the fonts have no others
fn simple(text: &str) -> String {
    text.replace(['\u{a0}', '\u{202f}'], " ")
}

fn in_lines(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("there is always one");
        if line.is_empty() {
            line.push_str(word);
        } else if line.chars().count() + word.chars().count() < TEXT_LINE {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

pub fn pdf(kit: &Kit) -> Vec<u8> {
    // The fonts only have Latin letters, so all of it is in English if the language needs others.
    let all = NOTES.into_iter().chain([TITLE, PASSWORD, ONLY_CODE]);
    let is_latin = all
        .map(|t| here!().of(t))
        .all(|t| escaped(&simple(t)).is_some());
    let text = |text: &'static str| match is_latin {
        true => simple(here!().of(text)),
        false => text.to_owned(),
    };
    let mut page = String::new();
    let mut write = |font: &str, y: usize, text: &str| {
        let _ = writeln!(page, "BT /{font} Tf 72 {y} Td ({text}) Tj ET");
    };
    write("F1 22", 760, &escaped(&text(TITLE)).unwrap_or_default());
    let mut y = 730;
    for line in NOTES.iter().flat_map(|n| in_lines(&text(n))) {
        write("F2 11", y, &escaped(&line).unwrap_or_default());
        y -= 16;
    }
    y -= 26;
    let letters: Vec<char> = kit.password.chars().collect();
    let lines = letters
        .chunks(LINE)
        .map(|l| escaped(&l.iter().collect::<String>()));
    let lines: Option<Vec<String>> = lines.collect();
    // If it can't be written, or is too long, there is still the code.
    let lines = lines.filter(|l| l.len() <= MOST_LINES);
    let lines = lines.unwrap_or_else(|| escaped(&text(ONLY_CODE)).into_iter().collect());
    write("F2 11", y, &escaped(&text(PASSWORD)).unwrap_or_default());
    for (i, line) in lines.iter().enumerate() {
        write("F3 12", y - 22 - i * 16, line);
    }
    let code_top = (y - 110) as f64;
    if let Some((side, dark)) = squares(&kit.code) {
        let size = PAPER_WIDTH as f64 / side as f64;
        for (i, _) in dark.iter().enumerate().filter(|(_, is_dark)| **is_dark) {
            let x = 72.0 + (i % side) as f64 * size;
            let y = code_top - (i / side + 1) as f64 * size;
            // A bit larger, so that there are no lines between them
            let size = size + 0.05;
            let _ = writeln!(page, "{x:.2} {y:.2} {size:.2} {size:.2} re f");
        }
    }
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>")
    };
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
    let mut out = "%PDF-1.4\n".to_owned();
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

/// Where the page is while someone prints it: in memory if there is a folder for that
pub fn folder() -> PathBuf {
    let memory = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let memory = memory.filter(|m| m.is_absolute());
    memory
        .unwrap_or_else(folders::cache)
        .join("byo-os/backup-browser")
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
        tracing::warn!("can't remove the page with the backup key: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit(password: &str) -> Kit {
        Kit {
            password: password.into(),
            code: format!("byo1:backup:{password}"),
        }
    }

    #[test]
    fn a_page_that_can_be_read() {
        let pdf = String::from_utf8(pdf(&kit("a (b) \\ ü"))).unwrap();
        assert!(pdf.contains("(a \\(b\\) \\\\ \\374) Tj") && pdf.contains(" re f\n"));
        // Everything is where the table at the end says.
        let table = pdf.rsplit("startxref\n").next().unwrap();
        let table: usize = table.lines().next().unwrap().parse().unwrap();
        assert!(pdf[table..].starts_with("xref\n0 8\n"));
        for (i, line) in pdf[table..].lines().skip(3).take(7).enumerate() {
            let place: usize = line[..10].parse().unwrap();
            assert!(pdf[place..].starts_with(&format!("{} 0 obj", i + 1)));
        }
    }

    #[test]
    fn no_line_is_too_long() {
        let lines = in_lines(NOTES[1]);
        assert_eq!((lines.len(), lines.join(" ")), (2, NOTES[1].to_owned()));
        assert!(lines.iter().all(|l| l.len() <= TEXT_LINE + 6));
    }

    #[test]
    fn never_another_password() {
        let pdf = String::from_utf8(pdf(&kit("пароль пароль"))).unwrap();
        assert!(pdf.contains("only in the code below"));
        let (picture, width) = picture("byo1:backup:abc").unwrap();
        assert_eq!(
            picture.rgba.len(),
            (picture.width * picture.height * 4) as usize
        );
        assert_eq!(width % (picture.width as usize / PIXELS), 0);
    }

    #[test]
    fn nobody_else_can_read_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("byo-backup-kit-{}", std::process::id()));
        let path = store(&folder, &kit("abc")).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        remove(&folder);
        assert!(!path.exists());
        fs::remove_dir(&folder).unwrap();
    }
}
