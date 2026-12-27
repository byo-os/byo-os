//! What is asked of other computers in between. It can take long, so each of these has a thread.

use std::path::{Path, PathBuf};

use crate::connection::{self, Helper, Line, output};
use crate::entries::{App, Listed};
use crate::sftp::Trouble;
use crate::{place, ssh};

const PROGRAM: &str = "byo-remote-helper";

/// No icon is larger.
const LARGEST_ICON: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub enum Task {
    /// Find the app there that opens a file.
    Opener(String),
    /// End an app that nobody shows any more.
    Stop(String),
    /// See again which apps there are.
    Apps,
    /// Put the helper there. The number is that of the request to answer.
    Install(u64),
    /// Get the icon of an app, to this file.
    Icon { app: App, to: PathBuf },
}

pub enum Done {
    Opener(String, Option<App>),
    Apps(Helper),
    /// Why it didn't work, for people
    Installed(u64, Result<Helper, String>),
    Icon(App),
    Nothing,
}

impl Task {
    pub fn run(self, line: &Line) -> Done {
        let helper = |words: &[&str]| {
            let line_there = ssh::helper(words);
            output(ssh::run(&line.address, &line.control, &line_there))
        };
        match self {
            Self::Opener(path) => {
                let app = helper(&["opener", &path]).and_then(|t| Listed::read(&t));
                let app = app.and_then(|l| l.apps.into_iter().next());
                Done::Opener(path, app)
            }
            Self::Stop(token) => {
                helper(&["stop", &token]);
                Done::Nothing
            }
            Self::Apps => Done::Apps(connection::apps(&line.address, &line.control)),
            Self::Install(seq) => Done::Installed(seq, install(line)),
            Self::Icon { app, to } => match icon(line, &app.icon_file, &to) {
                Ok(()) => Done::Icon(app),
                Err(e) => {
                    tracing::info!("no icon for {}: {e:?}", app.id);
                    Done::Nothing
                }
            },
        }
    }
}

fn icon(line: &Line, from: &str, to: &Path) -> Result<(), Trouble> {
    let sftp = line.sftp.as_ref().ok_or(Trouble::Offline)?;
    let mut data = Vec::new();
    let mut count = 0;
    sftp.read(from, &mut data, &mut |bytes| {
        count += bytes as usize;
        count <= LARGEST_ICON
    })?;
    Ok(byo_kit::files::store(to, &data)?)
}

/// What `uname -sm` calls the system that a program is for, as in the names of our files
fn system_of(uname: &str) -> Option<(&'static str, &'static str)> {
    // The shell there may have said something before.
    let mut words = uname.lines().last()?.split_whitespace();
    let system = match words.next()? {
        "Linux" => "linux",
        "Darwin" => "macos",
        _ => return None,
    };
    let kind = match words.next()? {
        "x86_64" | "amd64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        _ => return None,
    };
    Some((system, kind))
}

/// The helper for such a computer, if we have one
fn program_for((system, kind): (&str, &str), folder: &Path) -> Option<PathBuf> {
    let own = std::env::consts::OS == system && std::env::consts::ARCH == kind;
    let names = [
        Some(format!("{PROGRAM}-{system}-{kind}")),
        own.then(|| PROGRAM.to_owned()),
    ];
    let mut paths = names.into_iter().flatten().map(|n| folder.join(n));
    paths.find(|p| p.is_file())
}

/// Copy the helper to `~/.local/bin` there. Nothing else there is touched.
fn install(line: &Line) -> Result<Helper, String> {
    let uname = output(ssh::run(&line.address, &line.control, ssh::SYSTEM));
    let uname = uname.unwrap_or_default();
    let ours = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = ours.parent().unwrap_or(Path::new("/"));
    let program = system_of(&uname).and_then(|s| program_for(s, folder));
    let Some(program) = program else {
        let system = uname.lines().last().unwrap_or_default().trim().to_owned();
        let system = if system.is_empty() {
            "that system".into()
        } else {
            system
        };
        return Err(format!(
            "There is no Remote Apps Helper for {system} on this computer. Build byo-remote-helper there with cargo \
             instead."
        ));
    };
    upload(line, &program).map_err(|e| match e {
        Trouble::Denied => "The other computer doesn’t allow files in ~/.local/bin.".to_owned(),
        Trouble::Offline => "The connection was lost.".to_owned(),
        Trouble::Failed(text) => text,
        _ => "The helper couldn’t be copied.".to_owned(),
    })?;
    match connection::apps(&line.address, &line.control) {
        Helper::There(listed) => Ok(Helper::There(listed)),
        // Such as a program for another version of the C library
        _ => Err("The helper was copied to ~/.local/bin, but it doesn’t run there.".into()),
    }
}

fn upload(line: &Line, program: &Path) -> Result<(), Trouble> {
    let sftp = line.sftp.as_ref().ok_or(Trouble::Unsupported)?;
    let mut folder = line.home.clone();
    for name in [".local", "bin"] {
        folder = place::join(&folder, name);
        if sftp.facts(&folder, true).is_err() {
            sftp.make_folder(&folder)?;
        }
    }
    let path = place::join(&folder, PROGRAM);
    let new = format!("{path}.new");
    // One that was left there when a connection was lost
    let _ = sftp.remove_file(&new);
    sftp.write(&mut std::fs::File::open(program)?, &new, &mut |_| true)?;
    sftp.make_program(&new)?;
    match sftp.remove_file(&path) {
        Ok(()) | Err(Trouble::Gone) => {}
        Err(e) => return Err(e),
    }
    sftp.rename(&new, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems() {
        assert_eq!(
            system_of("Welcome\nLinux x86_64\n"),
            Some(("linux", "x86_64"))
        );
        assert_eq!(system_of("Darwin arm64"), Some(("macos", "aarch64")));
        for other in ["", "FreeBSD amd64", "Linux riscv64", "Linux"] {
            assert_eq!(system_of(other), None);
        }
    }

    #[test]
    fn which_program() {
        let folder = std::env::temp_dir().join(format!("byo-remote-which-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("byo-remote-helper"), "").unwrap();
        std::fs::write(folder.join("byo-remote-helper-plan9-x86_64"), "").unwrap();
        let own = (std::env::consts::OS, std::env::consts::ARCH);
        assert!(
            program_for(own, &folder)
                .unwrap()
                .ends_with("byo-remote-helper")
        );
        assert!(program_for(("plan9", "x86_64"), &folder).is_some());
        assert_eq!(program_for(("plan9", "aarch64"), &folder), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
