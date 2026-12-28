//! What our own programs on this computer say to each other over a socket that nobody else can open: `byo-remote`, one
//! `byo-remote-run` for each app, and `byo-remote` once more where `ssh` asks for a password.
//!
//! These are lines of words, which are encoded so that they can have anything in them:
//!
//! ```text
//! → app <client> <computer> <app> <can it be found again>      byo-remote-run is there
//! ← go <address> <control> <home>                              there is a connection
//! → up | lost | gone                                           how it is with the app
//! → open <path> …    → link <url>                              the app wants to open something
//! → failed <why> [missing | old]                               it couldn't even start, maybe because of the helper
//! → stop <token>                                               nobody shows this app there any more
//! ← quit
//!
//! → ask <computer> <by hand> <hint> <prompt>                   ssh has a question
//! ← yes <answer>    ← no
//! ```

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use byo_remote_helper::{decode, encode, folder};

/// No line is longer than that.
const LONGEST: u64 = 256 * 1024;

/// Our folder for sockets. Each session of the desktop has its own.
pub fn folder() -> io::Result<PathBuf> {
    let session = std::env::var_os("BYO_SOCKET").map(PathBuf::from);
    let session = session.and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
    let is_fine = |s: &String| s.len() < 12 && s.bytes().all(|b| b.is_ascii_alphanumeric());
    let session = session.filter(is_fine).unwrap_or_else(|| "0".into());
    let path = folder::private("byo-remote")?.join(session);
    folder::make(&path)?;
    Ok(path)
}

pub fn socket() -> io::Result<PathBuf> {
    Ok(folder()?.join("door"))
}

pub fn write(to: &mut impl Write, words: &[&str]) -> io::Result<()> {
    let words: Vec<String> = words.iter().map(|w| encode(w)).collect();
    let mut line = words.join(" ");
    line.push('\n');
    to.write_all(line.as_bytes())
}

pub fn words(line: &str) -> Vec<String> {
    line.trim_end_matches('\n').split(' ').map(decode).collect()
}

/// Read lines until the end, or until `f` has had enough.
pub fn read(from: &UnixStream, mut f: impl FnMut(Vec<String>) -> bool) {
    let mut from = BufReader::new(from);
    loop {
        let mut line = String::new();
        match (&mut from).take(LONGEST).read_line(&mut line) {
            Ok(count) if count > 0 && line.ends_with('\n') && f(words(&line)) => {}
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let (mut a, b) = UnixStream::pair().unwrap();
        write(&mut a, &["ask", "", "x y\nz", "ü"]).unwrap();
        write(&mut a, &["no"]).unwrap();
        a.write_all(b"half").unwrap();
        drop(a);
        let mut all = Vec::new();
        read(&b, |words| {
            all.push(words);
            true
        });
        assert_eq!(all, [vec!["ask", "", "x y\nz", "ü"], vec!["no"]]);
    }
}
