//! Asking servers. This is the only place that does. There is one thread, so nobody is ever asked twice at once.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use byo_kit::web::{Curl as Program, Fetch, Hosts, Pace, Reply, Request, Trouble};
use byo_kit::{icons, wallpaper};

/// All of them want programs to say what they are. There is nothing about the person or the computer in it.
pub const AGENT: &str = concat!(
    "byo-wallpapers/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/byo-os/byo-os)"
);

/// How long to wait at least between two requests
const BETWEEN: Duration = Duration::from_millis(1500);
/// The same before a small picture
const BETWEEN_SMALL: Duration = Duration::from_millis(400);
/// If someone looks at a page with pictures, waiting a few seconds is better than having none.
const TRIES: usize = 4;
const WAIT: i64 = 15;
/// How large a picture can be, in bytes, and how long it can take
const LARGEST: u64 = 40_000_000;
const PATIENCE: Duration = Duration::from_secs(180);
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
    /// A small picture, of which there are many. Servers allow more of these.
    pub is_small: bool,
    /// Where to put it, without the end of its name, if it is a picture
    pub file: Option<PathBuf>,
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
    let (mut pace, mut small_pace) = (Pace::new(BETWEEN), Pace::new(BETWEEN_SMALL));
    while let Ok(question) = questions.recv() {
        match question.is_small {
            true => small_pace.wait(),
            false => pace.wait(),
        }
        let mut reply = get(&question, &Program);
        for _ in 1..TRIES {
            let wait = reply
                .as_ref()
                .filter(|r| question.is_small && r.status == 429);
            let wait = wait.and_then(|r| r.wait(jiff::Timestamp::now()));
            let Some(wait) = wait.filter(|w| *w <= WAIT) else {
                break;
            };
            std::thread::sleep(Duration::from_secs(wait.max(0) as u64 + 1));
            reply = get(&question, &Program);
        }
        pace.note();
        small_pace.note();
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

fn get(question: &Question, web: &dyn Fetch) -> Option<Reply> {
    let mut request = Request {
        hosts: Hosts::Within(question.family),
        moves: MOVES,
        headers: question.header.iter().cloned().collect(),
        ..Request::new(&question.url, AGENT)
    };
    if question.file.is_some() {
        (request.largest, request.time) = (LARGEST, PATIENCE);
    }
    match web.get(&request) {
        // It sends us to somebody else, or around in circles.
        Ok(reply) if reply.is_elsewhere() => Some(Reply::of(404, &[], b"")),
        Ok(reply) => Some(reply),
        // These aren't problems of the network.
        Err(Trouble::NotAllowed) => Some(Reply::of(404, &[], b"")),
        Err(Trouble::TooLarge) => Some(Reply::of(413, &[], b"")),
        Err(_) => None,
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Says(Result<Reply, Trouble>);

    impl Fetch for Says {
        fn get(&self, request: &Request) -> Result<Reply, Trouble> {
            assert_eq!(request.hosts, Hosts::Within("a.org"));
            assert_eq!(request.headers, ["A: b"]);
            assert_eq!((request.largest, request.time), (LARGEST, PATIENCE));
            self.0.clone()
        }
    }

    #[test]
    fn answers() {
        let question = Question {
            number: 0,
            url: "https://images.a.org/1.jpg".into(),
            family: "a.org",
            header: Some("A: b".into()),
            is_small: false,
            file: Some("/x/1".into()),
        };
        let get = |says| get(&question, &Says(says)).map(|r| r.status);
        assert_eq!(get(Ok(Reply::of(429, &[], b""))), Some(429));
        assert_eq!(get(Ok(Reply::of(302, &[], b""))), Some(404));
        assert_eq!(get(Err(Trouble::NotAllowed)), Some(404));
        assert_eq!(get(Err(Trouble::TooLarge)), Some(413));
        assert_eq!(get(Err(Trouble::Slow)), None);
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
