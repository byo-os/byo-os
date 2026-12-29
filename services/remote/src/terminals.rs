//! `ssh office` in any terminal, for linked devices: a file with what `ssh` has to know about them, and one line in
//! `~/.ssh/config` that includes it. That line is only added if someone wants it, and only that line is ever removed.

use std::io;
use std::path::{Path, PathBuf};

use byo_kit::files;

use crate::hosts::{Computer, Store};
use crate::keys::{Files, host_of};
use crate::ssh::{for_option, linked};

/// In the folder for settings
pub const FILE: &str = "byo-os/ssh_config";

const HEAD: &str = "# Made by BYO/OS for your linked devices. Changes here are lost.\n";
const NOTE: &str = "# Linked devices of BYO/OS";

/// Larger ones aren't what people write.
const LARGEST: usize = 4 * 1024 * 1024;

/// All linked devices that have told us their key. Whatever has the name of one in `~/.ssh/config` counts more, so that one
/// only has its other name here.
pub fn hosts(
    all: &[Computer],
    store: &Store,
    own: &[String],
    pipe: &Path,
    files: &Files,
) -> String {
    let mut text = HEAD.to_owned();
    for computer in all {
        let Some(device) = &computer.device else {
            continue;
        };
        let Some(user) = store.user_of(device).filter(|_| files.is_known(device)) else {
            continue;
        };
        let Some(options) = linked(device, user, pipe, files) else {
            continue;
        };
        let host = host_of(device);
        let is_taken = own.contains(&computer.id);
        let names = if is_taken {
            host
        } else {
            format!("{} {host}", computer.id)
        };
        text.push_str(&format!("\nHost {names}\n"));
        for (name, value) in options {
            text.push_str(&format!("  {name} {value}\n"));
        }
    }
    text
}

fn line(file: &Path) -> Option<String> {
    // `%` means nothing here.
    Some(format!("Include {}", for_option(file)?.replace("%%", "%")))
}

fn is_ours(text: &str, line: &str) -> bool {
    text.trim() == line
}

/// `~/.ssh/config` with our line. It has to be before the first `Host`, or it would only count for that one.
fn with(config: &str, line: &str) -> String {
    match config.lines().any(|l| is_ours(l, line)) {
        true => config.to_owned(),
        false => format!("{NOTE}\n{line}\n\n{config}"),
    }
}

fn without(config: &str, line: &str) -> String {
    let mut text = String::new();
    let mut lines = config.split_inclusive('\n').peekable();
    while let Some(one) = lines.next() {
        let is_note = one.trim() == NOTE && lines.peek().is_some_and(|next| is_ours(next, line));
        if is_note {
            continue;
        }
        if is_ours(one, line) {
            // The empty line that came with it
            if lines.peek().is_some_and(|next| next.trim().is_empty()) {
                lines.next();
            }
            continue;
        }
        text.push_str(one);
    }
    text
}

fn read(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.len() > LARGEST => Err(io::ErrorKind::FileTooLarge.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

/// The two files
#[derive(Debug, Clone)]
pub struct Terminals {
    config: PathBuf,
    file: PathBuf,
}

impl Terminals {
    /// The home folder, and the one for settings
    pub fn new(home: &Path, config: &Path) -> Self {
        Self {
            config: home.join(".ssh/config"),
            file: config.join(FILE),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn write(&self, hosts: &str) -> io::Result<()> {
        if std::fs::read_to_string(&self.file).is_ok_and(|old| old == hosts) {
            return Ok(());
        }
        files::store(&self.file, hosts)
    }

    pub fn is_on(&self) -> bool {
        let config = read(&self.config).unwrap_or_default();
        line(&self.file).is_some_and(|line| config.lines().any(|l| is_ours(l, &line)))
    }

    pub fn set(&self, is_on: bool) -> io::Result<()> {
        let line = line(&self.file).ok_or(io::ErrorKind::InvalidInput)?;
        let old = read(&self.config)?;
        let new = match is_on {
            true => with(&old, &line),
            false => without(&old, &line),
        };
        if new == old {
            return Ok(());
        }
        if std::fs::symlink_metadata(&self.config).is_ok() {
            return files::write(&self.config, new);
        }
        // `ssh` wants nobody else to be able to change these.
        if let Some(folder) = self.config.parent() {
            byo_kit::folders::make_private(folder)?;
        }
        files::store(&self.config, new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::Device;
    use crate::keys::tests::key;

    #[test]
    fn only_our_line_comes_and_goes() {
        let line = "Include \"/home/ana/.config/byo-os/ssh_config\"";
        for config in [
            "",
            "Host a\n  User b\n",
            "\n\n# x\nInclude other\nHost a",
            "Host a\r\n",
        ] {
            let new = with(config, line);
            assert!(new.starts_with(NOTE) && new.ends_with(config));
            assert_eq!(with(&new, line), new);
            assert_eq!(without(&new, line), config);
            assert_eq!(without(config, line), config);
        }
        // Someone has moved it.
        let moved = format!("Host a\n  {line}\nHost b\n");
        assert_eq!(without(&moved, line), "Host a\nHost b\n");
    }

    #[test]
    fn the_files() {
        let home =
            std::env::temp_dir().join(format!("byo-remote-terminals-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let terminals = Terminals::new(&home, &home.join(".config"));
        assert!(!terminals.is_on());
        terminals.set(true).unwrap();
        assert!(terminals.is_on());
        let mut store = Store::open(home.join("remote.toml"));
        let devices = ["Laptop", "NAS", "New"].map(|name| Device {
            id: format!("id-{name}"),
            name: name.into(),
            is_own: true,
        });
        let all = store.all(&[], &devices);
        let files = Files::new(home.join("state"));
        for device in ["id-Laptop", "id-NAS"] {
            store.set_user(device, "ana").unwrap();
            files.trust(device, &key(1)).unwrap();
        }
        let text = hosts(
            &all,
            &store,
            &["nas".into()],
            Path::new("/usr/bin/pipe"),
            &files,
        );
        assert!(
            text.contains("\nHost laptop byo-id-Laptop\n  HostName byo-id-Laptop\n"),
            "{text}"
        );
        assert!(text.contains("\nHost byo-id-NAS\n"), "{text}");
        assert!(
            text.contains("  ProxyCommand '/usr/bin/pipe' id-NAS shell\n"),
            "{text}"
        );
        // That one hasn't told us a key yet.
        assert!(!text.contains("id-New"), "{text}");
        terminals.write(&text).unwrap();
        // They aren't there twice in our list.
        assert!(crate::hosts::of_config(&home).is_empty());
        terminals.set(false).unwrap();
        assert!(!terminals.is_on());
        std::fs::remove_dir_all(home).unwrap();
    }
}
