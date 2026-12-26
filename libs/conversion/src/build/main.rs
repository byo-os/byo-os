//! Makes the dictionaries out of the data that `fetch.sh` has downloaded: `byo-conversion-build japanese|chinese FROM TO`.

mod chinese;
mod japanese;

use std::collections::HashMap;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let [what, from, to] = arguments.as_slice() else {
        eprintln!(
            "Use: byo-conversion-build japanese|chinese <folder with the data> <folder for the dictionaries>"
        );
        return ExitCode::from(2);
    };
    let (from, to) = (PathBuf::from(from), PathBuf::from(to));
    let done = std::fs::create_dir_all(&to).and_then(|()| match what.to_str() {
        Some("japanese") => japanese::build(&from, &to),
        Some("chinese") => chinese::build(&from, &to),
        _ => Err(std::io::Error::other("it is either japanese or chinese")),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: PathBuf) -> Result<String> {
    std::fs::read_to_string(&path)
        .map_err(|error| std::io::Error::new(error.kind(), format!("{}: {error}", path.display())))
}

/// Others may be using the one that is there, so it is replaced as a whole.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let new = folder.join(format!("{name}.new"));
    std::fs::write(&new, bytes)?;
    std::fs::rename(&new, folder.join(name))?;
    println!("{name}: {:.1} MB", bytes.len() as f64 / 1e6);
    Ok(())
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Texts, each of them once.
#[derive(Default)]
struct Pool {
    bytes: Vec<u8>,
    places: HashMap<Vec<u8>, u32>,
}

impl Pool {
    /// With other bytes right after the text. `None` if it is too long.
    fn add(&mut self, text: &str, more: &[u8]) -> Option<u32> {
        let mut whole = Vec::new();
        byo_conversion::format::pack(&mut whole, text)?;
        whole.extend_from_slice(more);
        if let Some(place) = self.places.get(&whole) {
            return Some(*place);
        }
        let place = self.bytes.len() as u32;
        self.bytes.extend_from_slice(&whole);
        self.places.insert(whole, place);
        Some(place)
    }
}
