//! `byo-open file-or-url…` opens things with the apps for them, from terminals and programs of all
//! kinds. It is also what they find as `xdg-open`, and does the same as that.
//!
//! It joins the session over the socket that `BYO_SOCKET` says, and asks whoever has an `opener`.
//! Without a session of BYO/OS, the next `xdg-open` does it.

use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
#[cfg(unix)]
use std::time::Duration;

use byo::Command;
use byo::emitter::Emitter;
use byo::parser::parse;
use byo::scanner::{Handler, Scanner};
use byo_kit::out::val;
use byo_kit::programs::become_one;
use byo_kit::props::get;

/// How long to wait for an answer
#[cfg(unix)]
const PATIENCE: Duration = Duration::from_secs(20);

const USAGE: &str = "Usage: xdg-open { file | URL }…
       xdg-open { --help | --manual | --version }

Opens files, folders and URLs with the apps for them.";

/// As `xdg-open` ends
enum Failure {
    NoSuchFile = 2,
    NoTool = 3,
    Failed = 4,
}

#[derive(Debug, PartialEq)]
enum Item {
    File(PathBuf),
    Url(String),
}

/// `None` if there is no such file.
fn item(word: &str) -> Option<Item> {
    let scheme = word.split_once(':').map(|(s, _)| s).filter(|s| {
        let is_known = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
        let is_drive = cfg!(windows) && s.len() == 1;
        s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(is_known) && !is_drive
    });
    let path = match scheme {
        Some(scheme) if scheme.eq_ignore_ascii_case("file") => {
            let rest = &word[scheme.len() + 1..];
            let path = rest.strip_prefix("//").unwrap_or(rest);
            // There can be the name of a computer before it, and a part of the file after it.
            let (host, path) = path.split_at(path.find('/')?);
            let path = path.split(['#', '?']).next().unwrap_or_default();
            byo_kit::uri::to_path(&format!("{host}{path}"))?
        }
        // It can be a file with a colon in its name.
        Some(_) if !Path::new(word).exists() => return Some(Item::Url(word.to_owned())),
        _ => std::path::absolute(word).ok()?,
    };
    path.exists().then_some(Item::File(path))
}

#[derive(Default)]
struct Commands(Vec<Command>);

impl Handler for Commands {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .ok()
            .and_then(|p| parse(p).ok());
        self.0.extend(commands.unwrap_or_default());
    }
}

/// Ask the session to open them. Returns what went wrong with one, if anything.
fn open(stream: &mut (impl Read + Write), items: &[Item]) -> io::Result<Result<(), String>> {
    Emitter::new(&mut *stream).frame(|em| em.observe("opener"))?;
    let (files, urls): (Vec<_>, Vec<_>) = items.iter().partition(|i| matches!(i, Item::File(_)));
    let files: Vec<_> = files
        .iter()
        .filter_map(|i| match i {
            Item::File(path) => Some(path.to_string_lossy()),
            Item::Url(_) => None,
        })
        .collect();
    let mut requests: Vec<_> = urls
        .iter()
        .filter_map(|i| match i {
            Item::Url(url) => Some(val("url", url.as_str())),
            Item::File(_) => None,
        })
        .collect();
    if !files.is_empty() {
        requests.insert(0, val("paths", files.join("\n")));
    }

    let mut scanner = Scanner::new();
    let mut commands = Commands::default();
    let mut buffer = vec![0; 16384];
    let mut left = requests.len();
    let mut has_asked = false;
    let mut result = Ok(());
    while left > 0 {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        scanner.feed(&buffer[..count], &mut commands);
        for command in commands.0.drain(..) {
            match command {
                Command::Upsert { kind, id, .. } if kind == "opener" && !has_asked => {
                    has_asked = true;
                    Emitter::new(&mut *stream).frame(|em| {
                        let mut requests = (0..).zip(&requests);
                        requests.try_for_each(|(seq, item)| {
                            em.request("open", seq, &id, std::slice::from_ref(item))
                        })
                    })?;
                }
                Command::Response { kind, props, .. } if kind.as_str() == "open" => {
                    left -= 1;
                    if let Some(error) = get(&props, "error") {
                        result = Err(error.to_owned());
                    }
                }
                // Such as whether this still responds
                Command::Event { kind, seq, .. } => {
                    let kind = kind.as_str();
                    let props = [val("handled", "false")];
                    Emitter::new(&mut *stream).frame(|em| em.ack(kind, seq, &props))?;
                }
                _ => {}
            }
        }
    }
    Ok(result)
}

/// The session that this is in, if any
#[cfg(unix)]
fn session() -> Option<io::Result<UnixStream>> {
    let stream = UnixStream::connect(std::env::var_os("BYO_SOCKET")?).ok()?;
    let result = stream.set_read_timeout(Some(PATIENCE));
    Some(result.map(|()| stream))
}

/// Without the sockets of Unix, nobody can join one.
#[cfg(not(unix))]
fn session() -> Option<io::Result<io::Empty>> {
    None
}

/// The next one that isn't this one
fn real_one() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    let paths = std::env::var_os("PATH")?;
    let mut found = std::env::split_paths(&paths).map(|p| p.join("xdg-open"));
    found.find(|p| p.canonicalize().is_ok_and(|p| p != own))
}

fn fail(text: &str, failure: Failure) -> ExitCode {
    eprintln!("xdg-open: {text}");
    ExitCode::from(failure as u8)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some("--help" | "--manual" | "-h") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--version") => {
            println!("byo-open {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        None => {
            eprintln!("{USAGE}");
            return ExitCode::from(1);
        }
        Some(word) if word.starts_with('-') && !Path::new(word).exists() => {
            eprintln!("xdg-open: unexpected option '{word}'\n{USAGE}");
            return ExitCode::from(1);
        }
        Some(_) => {}
    }
    let Some(session) = session() else {
        let Some(other) = real_one() else {
            return fail("this isn't in a session of BYO/OS", Failure::NoTool);
        };
        let error = become_one(Process::new(other).args(&words));
        return fail(&error.to_string(), Failure::NoTool);
    };
    let mut items = Vec::new();
    for word in &words {
        match item(word) {
            Some(item) => items.push(item),
            None => return fail(&format!("'{word}' doesn't exist"), Failure::NoSuchFile),
        }
    }
    match session.and_then(|mut stream| open(&mut stream, &items)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) if e == "no-app" => fail("there is no app that can open this", Failure::NoTool),
        Ok(Err(e)) => fail(&format!("it can't be opened: {e}"), Failure::Failed),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            fail("nobody answers. Is byo-apps running?", Failure::NoTool)
        }
        Err(e) => fail(&e.to_string(), Failure::Failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items() {
        let file = |path: &str| Some(Item::File(path.into()));
        let url = |url: &str| Some(Item::Url(url.into()));
        assert_eq!(item("/usr"), file("/usr"));
        assert_eq!(item("file:///usr#a"), file("/usr"));
        assert_eq!(item("file://host/%75sr"), file("/usr"));
        assert_eq!(item("file:/usr"), file("/usr"));
        assert_eq!(item("https://a.org/b?c"), url("https://a.org/b?c"));
        assert_eq!(item("mailto:a@b.org"), url("mailto:a@b.org"));
        assert_eq!(item("/none"), None);
        assert_eq!(item("a b:c"), None);
    }

    #[test]
    fn asking() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        let say = |stream: &mut UnixStream, text: &str| {
            write!(stream, "\x1b_B{text}\x1b\\").unwrap();
        };
        let items = [
            Item::Url("a:b".into()),
            Item::File("/x y".into()),
            Item::File("/z".into()),
        ];
        say(&mut theirs, "+opener apps:opener");
        say(&mut theirs, "!ping 0 _ .open 0 app=apps:x");
        say(&mut theirs, ".open 1 error=no-app");
        assert_eq!(open(&mut ours, &items).unwrap(), Err("no-app".into()));
        drop(ours);
        let mut out = String::new();
        theirs.read_to_string(&mut out).unwrap();
        assert!(
            out.contains("?open 0 apps:opener paths=\"/x y\\n/z\""),
            "{out}"
        );
        assert!(out.contains("?open 1 apps:opener url=a:b"), "{out}");
        assert!(out.contains("!ack ping 0"), "{out}");
    }
}
