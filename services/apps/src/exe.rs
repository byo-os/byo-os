//! Programs for Windows. They say themselves whether they are for a console.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// `IMAGE_SUBSYSTEM_WINDOWS_CUI`
const CONSOLE: u16 = 3;

/// What runs a program for Windows that needs a console, in one. `None` for anything else.
/// `wine start` would only have it opened somewhere else.
pub fn in_console(command: &[String]) -> Option<Vec<String>> {
    let (wine, words) = command.split_first()?;
    if !is_wine_itself(wine) {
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

fn is_wine_itself(word: &str) -> bool {
    let name = Path::new(word).file_name().and_then(|n| n.to_str());
    name.is_some_and(|n| n.starts_with("wine"))
}

/// Also with `env` before it, as in the files that Wine makes itself
pub fn is_wine(command: &[String]) -> bool {
    command.iter().any(|word| is_wine_itself(word))
}

/// `wine start` would end at once, and nobody would know what became of the program.
pub fn wait(command: &mut Vec<String>) {
    let Some(wine) = command.iter().position(|word| is_wine_itself(word)) else {
        return;
    };
    let is_start = |word: &String| {
        let word = word.to_lowercase();
        word == "start" || word.ends_with("\\start.exe")
    };
    let next = wine + 1;
    if command.get(next).is_some_and(is_start)
        && !command.iter().any(|w| w.eq_ignore_ascii_case("/wait"))
    {
        command.insert(next + 1, "/wait".to_owned());
    }
}

/// What is left of the codes of exceptions, such as 0xC0000005 for wrong addresses. The others are
/// for `abort`, a failed check of the stack or the heap, wrong instructions, C++, dividing by
/// zero, and a full stack.
pub fn is_crash(code: i32) -> bool {
    [5, 3, 9, 116, 29, 99, 148, 253].contains(&code)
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
    fn programs_that_wine_starts() {
        let of = |words: &str| {
            let mut words: Vec<String> = words.split(' ').map(str::to_owned).collect();
            wait(&mut words);
            words.join(" ")
        };
        let own = r"env WINEPREFIX=/p wine-stable C:\\windows\\command\\start.exe /Unix /x.lnk";
        let expected = own.replace("/Unix", "/wait /Unix");
        assert_eq!(of(own), expected);
        assert_eq!(of("wine start /unix /a"), "wine start /wait /unix /a");
        assert_eq!(of("wine start /wait /a"), "wine start /wait /a");
        assert_eq!(of("wine /start"), "wine /start");
        assert_eq!(of("game start"), "game start");
        let is_wine_command = |c: &str| is_wine(&[c.to_owned()]);
        assert!(is_wine_command("/usr/bin/wine64") && !is_wine_command("/usr/bin/game"));
    }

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
