//! Programs for Windows say themselves whether they are for a console.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// `IMAGE_SUBSYSTEM_WINDOWS_CUI`
const CONSOLE: u16 = 3;

/// What runs a program for Windows that needs a console, in one. `None` for anything else.
/// `wine start` would only have it opened somewhere else.
pub fn in_console(command: &[String]) -> Option<Vec<String>> {
    let (wine, words) = command.split_first()?;
    let name = Path::new(wine).file_name()?.to_str()?;
    if !name.starts_with("wine") {
        return None;
    }
    let is_program = |word: &String| {
        let extension = Path::new(word).extension();
        extension.is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    };
    let at = words.iter().position(is_program)?;
    let is_console = subsystem(Path::new(&words[at])) == Some(CONSOLE);
    is_console.then(|| [std::slice::from_ref(wine), &words[at..]].concat())
}

fn subsystem(path: &Path) -> Option<u16> {
    let mut file = File::open(path).ok()?;
    let mut start = [0; 64];
    file.read_exact(&mut start).ok()?;
    if !start.starts_with(b"MZ") {
        return None;
    }
    let at = u32::from_le_bytes(start[60..].try_into().ok()?);
    file.seek(SeekFrom::Start(at.into())).ok()?;
    // The signature, the header of the file, and enough of the other one
    let mut header = [0; 4 + 20 + 70];
    file.read_exact(&mut header).ok()?;
    let subsystem = &header[4 + 20 + 68..];
    let is_it = header.starts_with(b"PE\0\0");
    is_it.then(|| u16::from_le_bytes([subsystem[0], subsystem[1]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsystems() {
        let folder = std::env::temp_dir().join(format!("byo-exe-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let make = |name: &str, subsystem: u8| {
            let mut data = vec![0; 200];
            data[..2].copy_from_slice(b"MZ");
            data[60] = 80;
            data[80..84].copy_from_slice(b"PE\0\0");
            data[80 + 24 + 68] = subsystem;
            let path = folder.join(name);
            std::fs::write(&path, data).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let (console, window) = (make("c.EXE", 3), make("w.exe", 2));
        let of = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
            in_console(&words)
        };
        let expected = ["/usr/bin/wine", &console, "a"].map(str::to_owned);
        let command = ["/usr/bin/wine", "start", "/unix", &console, "a"];
        assert_eq!(of(&command), Some(expected.to_vec()));
        assert_eq!(of(&["wine", &window]), None);
        assert_eq!(of(&["cat", &console]), None);
        assert_eq!(of(&["wine", "/none.exe"]), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
