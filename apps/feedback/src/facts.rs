//! What a report says about the computer, and the names that must not be in it.

use std::path::PathBuf;

use crate::scrub::Names;

#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Which BYO/OS it is
    pub version: String,
    /// The rest, with a fact in each line
    pub computer: Vec<String>,
    pub names: Names,
}

/// Programs are asked for some of it, so this can take a moment.
pub fn find() -> Facts {
    let variable = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
    let mut names = Names {
        home: byo_kit::folders::home().to_string_lossy().into_owned(),
        user: variable("USER")
            .or_else(|| variable("LOGNAME"))
            .unwrap_or_default(),
        computer: String::new(),
    };
    let home = names.home.trim_end_matches('/').len();
    names.home.truncate(home);
    let mut computer = Vec::new();
    // The report is in English, as it is for those who make this.
    for (name, value) in byo_kit::localized::within("en", byo_about::facts) {
        match name {
            "Name" => names.computer = value,
            _ => computer.push(format!("{name}: {value}")),
        }
    }
    let version = byo_about::VERSION.trim_start_matches("Version ");
    let version = match revision() {
        Some(revision) => format!("BYO/OS: {version} ({revision})"),
        None => format!("BYO/OS: {version}"),
    };
    Facts {
        version,
        computer,
        names,
    }
}

/// Of the code that the programs were built from. `build.sh` and `install.sh` write it down.
fn revision() -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let folder = program.parent()?;
    let files: [PathBuf; 2] = [
        folder.join("byo-built"),
        folder.join("../share/byo-os/revision"),
    ];
    let mut texts = files.iter().filter_map(|f| std::fs::read_to_string(f).ok());
    texts.find_map(|text| short(&text))
}

fn short(revision: &str) -> Option<String> {
    let revision = revision.trim();
    let is_one = revision.len() >= 9 && revision.bytes().all(|b| b.is_ascii_hexdigit());
    is_one.then(|| revision[..9].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions() {
        let long = "3f2a9c1d4e5f60718293a4b5c6d7e8f901234567\n";
        assert_eq!(short(long).as_deref(), Some("3f2a9c1d4"));
        assert_eq!(short("unknown"), None);
        assert_eq!(short(""), None);
    }
}
