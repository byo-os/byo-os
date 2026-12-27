//! Asking servers. This is the only place that does.
//!
//! Like the weather, it uses `curl`, which is on every computer that we run on. It gets the address over its stdin, so
//! that others can't see it in the list of processes. There is one thread, so nobody is ever asked twice at once.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use byo_kit::{icons, wallpaper};

/// All of them want programs to say what they are. There is nothing about the person or the computer in it.
pub const AGENT: &str = concat!(
    "byo-wallpapers/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/byo-os/byo-os)"
);

/// How long to wait at least between two requests
const BETWEEN: Duration = Duration::from_millis(1500);
/// How large an answer or a picture can be, in bytes
const LARGEST: [&str; 2] = ["8000000", "40000000"];
/// How long it can take, in seconds
const PATIENCE: [&str; 2] = ["30", "180"];
/// How many times a server can send us to another address
const MOVES: usize = 3;
/// A small file can have a picture in it that needs all of the memory.
const MOST_PIXELS: u64 = 60_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub number: u64,
    pub url: String,
    /// Only computers whose names end like this are asked, also if a server sends us on.
    pub family: &'static str,
    pub header: Option<String>,
    /// Where to put it, without the end of its name, if it is a picture
    pub file: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What a file has turned out to be
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub file: PathBuf,
    pub width: u32,
    pub height: u32,
    /// From 0 to 255 on average
    pub light: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub number: u64,
    /// `None` if nobody could be reached
    pub reply: Option<Reply>,
    /// If a picture was wanted, and it is one
    pub checked: Option<Checked>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// All answers with their headers, one after the other. Only the last one counts.
    fn read(mut data: &[u8]) -> Option<Self> {
        let mut reply = None;
        while data.starts_with(b"HTTP/") {
            let end = data.windows(4).position(|w| w == b"\r\n\r\n")?;
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            data = &data[end + 4..];
            let mut lines = head.lines();
            let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
            let headers = lines.filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            });
            reply = Some(Self {
                status,
                headers: headers.collect(),
                body: Vec::new(),
            });
        }
        let body = data.to_vec();
        reply.map(|reply| Self { body, ..reply })
    }

    /// For tests
    #[cfg(test)]
    pub fn of(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Self {
        let headers = headers.iter();
        Self {
            status,
            headers: headers
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.to_vec(),
        }
    }
}

/// Who asks. Tests have another one, which asks nobody.
pub trait Web {
    fn ask(&mut self, question: Question);
}

pub struct Curl(Sender<Question>);

impl Curl {
    pub fn new(tell: impl Fn(Answer) + Send + 'static) -> Self {
        let (sender, questions) = channel();
        std::thread::spawn(move || run(&questions, tell));
        Self(sender)
    }
}

impl Web for Curl {
    fn ask(&mut self, question: Question) {
        if self.0.send(question).is_err() {
            tracing::error!("nobody asks servers any more");
        }
    }
}

fn run(questions: &Receiver<Question>, tell: impl Fn(Answer)) {
    let mut last: Option<Instant> = None;
    while let Ok(question) = questions.recv() {
        if let Some(rest) = last.and_then(|l| BETWEEN.checked_sub(l.elapsed())) {
            std::thread::sleep(rest);
        }
        let mut reply = follow(&question, get);
        last = Some(Instant::now());
        let mut checked = None;
        if let (Some(file), Some(reply)) = (&question.file, &mut reply) {
            let data = std::mem::take(&mut reply.body);
            if reply.status == 200 {
                // Files can be broken in ways that nobody has thought of. That only means that this isn't a picture.
                let check = || keep(&data, file);
                let kept = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
                checked = kept.ok().flatten();
            }
        }
        tell(Answer {
            number: question.number,
            reply,
            checked,
        });
    }
}

/// Write it to a file if it is a picture that can be shown.
pub fn keep(data: &[u8], file: &Path) -> Option<Checked> {
    // What the server calls it doesn't matter.
    let end = match data {
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        _ => return None,
    };
    let (width, height) = icons::dimensions(data)?;
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MOST_PIXELS {
        tracing::warn!(
            "{} isn't used, as it has {width}x{height} pixels",
            file.display()
        );
        return None;
    }
    let file = file.with_extension(end);
    let new = file.with_extension("new");
    let written = std::fs::create_dir_all(file.parent()?).and_then(|()| std::fs::write(&new, data));
    if let Err(e) = written {
        tracing::warn!("can't write {}: {e}", new.display());
        return None;
    }
    let small = wallpaper::of_file(&new, (64, 36), wallpaper::Fit::Cover, [0; 3]);
    let light = small.map(|p| wallpaper::light(&p.rgba));
    let is_there = light.is_some() && std::fs::rename(&new, &file).is_ok();
    if !is_there {
        let _ = std::fs::remove_file(&new);
        return None;
    }
    Some(Checked {
        file,
        width,
        height,
        light: light? as u8,
    })
}

/// The computer that an address is on, if it is encrypted
pub fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    // A name could look like another one with these in it.
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    (!host.is_empty() && host.chars().all(is_plain)).then_some(host)
}

fn is_allowed(url: &str, family: &str) -> bool {
    let Some(host) = host(url) else {
        return false;
    };
    let is_family = host.strip_suffix(family).is_some_and(|h| h.ends_with('.'));
    is_family || host == family
}

/// Ask, also where the server says that it has moved to.
fn follow(
    question: &Question,
    get: impl Fn(&str, Option<&str>, bool) -> Option<Reply>,
) -> Option<Reply> {
    let refused = || {
        Some(Reply {
            status: 404,
            ..Reply::default()
        })
    };
    let mut url = question.url.clone();
    for _ in 0..=MOVES {
        if !is_allowed(&url, question.family) {
            tracing::warn!("{} sends us to somebody else", question.family);
            return refused();
        }
        let reply = get(&url, question.header.as_deref(), question.file.is_some())?;
        let to = match reply.status {
            301 | 302 | 303 | 307 | 308 => reply.header("location").unwrap_or_default(),
            _ => return Some(reply),
        };
        url = match to.starts_with('/') && !to.starts_with("//") {
            true => format!("https://{}{to}", host(&url)?),
            false => to.to_owned(),
        };
    }
    refused()
}

fn quoted(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What curl should do, in the format of its settings
fn config(url: &str, header: Option<&str>, is_picture: bool) -> String {
    let kind = usize::from(is_picture);
    let mut lines = vec![
        "silent".to_owned(),
        "globoff".to_owned(),
        // With gzip, and only the headers of the server itself
        "compressed".to_owned(),
        "include".to_owned(),
        "suppress-connect-headers".to_owned(),
        "connect-timeout = 10".to_owned(),
        format!("max-time = {}", PATIENCE[kind]),
        format!("max-filesize = {}", LARGEST[kind]),
        "proto = \"=https\"".to_owned(),
        format!("user-agent = {}", quoted(AGENT)),
        format!("url = {}", quoted(url)),
    ];
    lines.extend(header.map(|h| format!("header = {}", quoted(h))));
    lines.join("\n") + "\n"
}

fn get(url: &str, header: Option<&str>, is_picture: bool) -> Option<Reply> {
    let mut child = Command::new("curl")
        // First, so that nobody's settings count
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .inspect_err(|e| tracing::warn!("curl: {e}"))
        .ok()?;
    let mut input = child.stdin.take()?;
    let written = input.write_all(config(url, header, is_picture).as_bytes());
    drop(input);
    let output = child.wait_with_output().ok()?;
    if output.status.code() == Some(63) {
        // It is too large. That isn't a problem of the network.
        return Some(Reply {
            status: 413,
            ..Reply::default()
        });
    }
    // A part of an answer is none.
    (written.is_ok() && output.status.success())
        .then(|| Reply::read(&output.stdout))
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn answers() {
        let data =
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 429\r\nRetry-After: 30\r\n\r\n{\"a\":\r\n\r\n1}";
        let reply = Reply::read(data).unwrap();
        assert_eq!(
            (reply.status, reply.header("retry-after")),
            (429, Some("30"))
        );
        assert_eq!(reply.body, b"{\"a\":\r\n\r\n1}");
        assert_eq!(Reply::read(b""), None);
        assert_eq!(Reply::read(b"HTTP/2 200\r\n"), None);
    }

    #[test]
    fn what_is_said() {
        assert!(AGENT.starts_with("byo-wallpapers/") && AGENT.contains("github.com/byo-os/byo-os"));
        let said = config("https://a.org/?x=\"\n", Some("A: b\r\nX: 1"), false);
        assert!(said.contains("url = \"https://a.org/?x=\\\"\""), "{said}");
        assert!(said.contains("max-filesize = 8000000\n"));
        // Nothing gets another line by itself.
        assert!(said.ends_with("header = \"A: bX: 1\"\n"));
        assert!(config("https://a.org", None, true).contains("max-filesize = 40000000\n"));
    }

    #[test]
    fn moving() {
        let asked = RefCell::new(Vec::new());
        let ask = |to: &str| {
            asked.borrow_mut().clear();
            let question = Question {
                number: 0,
                url: "https://images.a.org/1.jpg".into(),
                family: "a.org",
                header: None,
                file: None,
            };
            let get = |url: &str, _: Option<&str>, _: bool| {
                asked.borrow_mut().push(url.to_owned());
                Some(match url == "https://images.a.org/1.jpg" {
                    false => Reply::of(200, &[], b"x"),
                    true => Reply::of(302, &[("location", to)], b""),
                })
            };
            let status = follow(&question, get).map(|r| r.status);
            (status, asked.borrow().len())
        };
        assert_eq!(ask("https://images2.a.org/1.jpg"), (Some(200), 2));
        assert_eq!(ask("/2.jpg"), (Some(200), 2));
        for other in [
            "https://evil.org/",
            "https://nota.org/",
            "http://images.a.org/",
            "https://images.a.org@evil.org/",
            "//evil.org/x",
            "",
        ] {
            assert_eq!(ask(other), (Some(404), 1), "{other}");
        }
        // It never ends.
        assert_eq!(ask("https://images.a.org/1.jpg"), (Some(404), 4));
    }

    #[test]
    fn only_pictures_are_kept() {
        let folder = std::env::temp_dir().join(format!("byo-walls-web-{}", std::process::id()));
        let file = folder.join("met-1");
        assert_eq!(keep(b"<html>Just a moment", &file), None);
        // It begins like one, but isn't.
        assert_eq!(keep(&[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3], &file), None);
        let picture = icons::Picture {
            width: 80,
            height: 40,
            rgba: [20, 20, 20, 255].repeat(80 * 40),
        };
        let png = picture.to_png().unwrap();
        let checked = keep(&png, &file).unwrap();
        assert_eq!((checked.width, checked.height), (80, 40));
        assert!((15..25).contains(&checked.light), "{}", checked.light);
        assert_eq!(checked.file, folder.join("met-1.png"));
        assert_eq!(std::fs::read(&checked.file).unwrap(), png);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
