//! Files that are on their way to this computer: episodes, and all chapters of a free audiobook. The program `curl` gets them, as
//! `byo_kit::web` only keeps answers in memory.
//!
//! A file is called `….part` until all of it is there, so nobody takes a part for the whole.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use byo_kit::tr;
use byo_kit::web::{Request, Stop, quoted};

use crate::library::Id;
use crate::online::AGENT;

/// So many files at once
const AT_ONCE: usize = 2;
/// A video can be that large.
const LARGEST: u64 = 8 << 30;
const LONGEST: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Episode(Id),
    /// A free audiobook, which gets this folder once it is there. Until then, it is in a hidden one.
    Book(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub url: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Waiting,
    Running,
    Paused,
    Failed(String),
}

pub struct Download {
    pub number: u64,
    pub title: String,
    pub what: What,
    pub files: Vec<File>,
    /// The one that is on its way, or comes next
    pub at: usize,
    pub state: State,
    /// Of that file, in bytes. The second one is 0 if nobody knows.
    pub done: u64,
    pub total: u64,
    stop: Stop,
}

/// Who gets files. Tests have another one, which gets none.
pub trait Loader {
    /// Say `Downloads::loaded` with this number and `stop` once it is over.
    fn start(&mut self, number: u64, file: File, stop: Stop);
}

/// The end of a file, and why it isn't there, in words for people
pub struct Loaded(pub u64, pub Result<(), String>);

pub struct Curl<F>(pub F);

impl<F: Fn(Loaded) + Clone + Send + 'static> Loader for Curl<F> {
    fn start(&mut self, number: u64, file: File, stop: Stop) {
        let tell = self.0.clone();
        std::thread::spawn(move || {
            let result = load(&file, &stop);
            // Whoever has stopped it knows.
            if !stop.is_stopped() {
                tell(Loaded(number, result));
            }
        });
    }
}

fn part(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

/// What the servers say about it
fn head(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".head");
    name.into()
}

/// What to say if curl ends with that. See “Exit codes” in its manual.
fn trouble(code: Option<i32>) -> &'static str {
    match code {
        Some(5..=7) => tr!("The server couldn’t be reached."),
        Some(22) => tr!("The file isn’t on the server any more."),
        Some(23) => tr!("The file couldn’t be saved. There may not be enough space."),
        Some(28) => tr!("The server took too long."),
        Some(63) => tr!("The file is too large."),
        _ => tr!("The connection was interrupted."),
    }
}

fn load(file: &File, stop: &Stop) -> Result<(), String> {
    let (part, head) = (part(&file.path), head(&file.path));
    if let Some(folder) = file.path.parent()
        && let Err(e) = fs::create_dir_all(folder)
    {
        tracing::warn!("can't make a folder: {e}");
        return Err(trouble(Some(23)).into());
    }
    let has_begun = fs::metadata(&part).is_ok_and(|i| i.len() > 0);
    let mut code = run(file, stop, has_begun)?;
    // Not all servers can go on in the middle, and what is there may be all of it.
    if has_begun && matches!(code, Some(22 | 33 | 36)) {
        let _ = fs::remove_file(&part);
        code = run(file, stop, false)?;
    }
    let _ = fs::remove_file(&head);
    match code {
        Some(0) => fs::rename(&part, &file.path).map_err(|_| trouble(Some(23)).into()),
        code => Err(trouble(code).into()),
    }
}

/// Returns how curl has ended.
fn run(file: &File, stop: &Stop, goes_on: bool) -> Result<Option<i32>, String> {
    let request = Request {
        largest: LARGEST,
        time: LONGEST,
        ..Request::new(&file.url, AGENT)
    };
    let mut settings = request.settings();
    let path = |path: PathBuf| quoted(&path.to_string_lossy());
    settings.extend([
        // Podcasts often send us through several servers that count. All of them have to be encrypted.
        "location".to_owned(),
        "max-redirs = 12".to_owned(),
        "proto-redir = \"=https\"".to_owned(),
        "fail".to_owned(),
        // Nothing has come for a minute.
        "speed-limit = 1".to_owned(),
        "speed-time = 60".to_owned(),
        format!("output = {}", path(part(&file.path))),
        format!("dump-header = {}", path(head(&file.path))),
    ]);
    if goes_on {
        settings.push("continue-at = \"-\"".to_owned());
    }
    let child = Command::new("curl")
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        // Nothing is written there, but it stays open for as long as curl runs.
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = child.map_err(|e| {
        tracing::warn!("curl: {e}");
        trouble(None).to_owned()
    })?;
    let (input, output) = (child.stdin.take(), child.stdout.take());
    if !stop.hold(child) {
        return Err(trouble(None).into());
    }
    if let Some(mut input) = input {
        let _ = input.write_all((settings.join("\n") + "\n").as_bytes());
    }
    // Until then, `stop` can end it. `Stop::end` takes it away.
    if let Some(mut output) = output {
        let _ = output.read_to_end(&mut Vec::new());
    }
    Ok(stop.end().and_then(|status| status.code()))
}

/// How large a file is, from what the servers have said. The last one counts.
fn total(head: &str) -> Option<u64> {
    let mut all = None;
    for line in head.lines() {
        if line.starts_with("HTTP/") {
            all = None;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            // `bytes 100-999/1000`, if it goes on in the middle
            "content-range" => {
                all = value.rsplit('/').next().and_then(|n| n.trim().parse().ok());
            }
            "content-length" if all.is_none() => all = value.trim().parse().ok(),
            _ => {}
        }
    }
    all
}

impl Download {
    /// Whether one of its files is on the way now
    pub fn is_running(&self) -> bool {
        self.state == State::Running
    }

    /// From 0 to 1, if it is known
    pub fn share(&self) -> Option<f64> {
        let file = match self.total {
            0 if self.files.len() == 1 => return None,
            0 => 0.0,
            total => (self.done as f64 / total as f64).min(1.0),
        };
        Some((self.at as f64 + file) / self.files.len().max(1) as f64)
    }

    /// See how much of the file is there.
    fn measure(&mut self) {
        let Some(file) = self.files.get(self.at) else {
            return;
        };
        self.done = fs::metadata(part(&file.path)).map_or(0, |i| i.len());
        let head = fs::read_to_string(head(&file.path)).unwrap_or_default();
        self.total = total(&head).unwrap_or(0).max(self.total);
    }

    fn forget_parts(&self) {
        for file in &self.files {
            let _ = fs::remove_file(part(&file.path));
            let _ = fs::remove_file(head(&file.path));
        }
    }
}

pub struct Downloads {
    pub all: Vec<Download>,
    loader: Box<dyn Loader>,
    next: u64,
}

/// What `Downloads::loaded` has to say
#[derive(Debug, PartialEq)]
pub enum Over {
    /// There is more of it to come, or it isn't there any more.
    Nothing,
    Done(What, Vec<PathBuf>),
    Failed,
}

impl Downloads {
    pub fn new(loader: Box<dyn Loader>) -> Self {
        Self {
            all: Vec::new(),
            loader,
            next: 0,
        }
    }

    pub fn is_running(&self) -> bool {
        self.all.iter().any(Download::is_running)
    }

    pub fn of(&self, id: &str) -> Option<&Download> {
        let is_it = |d: &&Download| matches!(&d.what, What::Episode(i) if i == id);
        self.all.iter().find(is_it)
    }

    pub fn find(&self, number: u64) -> Option<&Download> {
        self.all.iter().find(|d| d.number == number)
    }

    pub fn add(&mut self, title: &str, what: What, files: Vec<File>) {
        if files.is_empty() || self.all.iter().any(|d| d.what == what) {
            return;
        }
        self.next += 1;
        self.all.push(Download {
            number: self.next,
            title: title.to_owned(),
            what,
            files,
            at: 0,
            state: State::Waiting,
            done: 0,
            total: 0,
            stop: Stop::default(),
        });
        self.start_some();
    }

    fn start_some(&mut self) {
        let running = self.all.iter().filter(|d| d.is_running()).count();
        let waiting = self.all.iter_mut().filter(|d| d.state == State::Waiting);
        for download in waiting.take(AT_ONCE.saturating_sub(running)) {
            download.state = State::Running;
            download.stop = Stop::default();
            (download.done, download.total) = (0, 0);
            let file = download.files[download.at].clone();
            self.loader
                .start(download.number, file, download.stop.clone());
        }
    }

    pub fn loaded(&mut self, Loaded(number, result): Loaded) -> Over {
        let Some(at) = self.all.iter().position(|d| d.number == number) else {
            return Over::Nothing;
        };
        let download = &mut self.all[at];
        // It was paused or stopped at the last moment.
        if !download.is_running() {
            return Over::Nothing;
        }
        let over = match result {
            Err(trouble) => {
                download.state = State::Failed(trouble);
                Over::Failed
            }
            Ok(()) => {
                download.at += 1;
                (download.done, download.total) = (0, 0);
                match download.at < download.files.len() {
                    true => {
                        download.state = State::Waiting;
                        // The rest of a book comes before anything else.
                        let download = self.all.remove(at);
                        self.all.insert(0, download);
                        Over::Nothing
                    }
                    false => {
                        let download = self.all.remove(at);
                        let paths = download.files.into_iter().map(|f| f.path);
                        Over::Done(download.what, paths.collect())
                    }
                }
            }
        };
        self.start_some();
        over
    }

    pub fn pause(&mut self, number: u64) {
        if let Some(download) = self.all.iter_mut().find(|d| d.number == number) {
            download.stop.stop();
            download.state = State::Paused;
        }
        self.start_some();
    }

    /// Go on, or try again.
    pub fn resume(&mut self, number: u64) {
        let download = self.all.iter_mut().find(|d| d.number == number);
        if let Some(download) = download.filter(|d| !d.is_running()) {
            download.state = State::Waiting;
        }
        self.start_some();
    }

    /// Returns what it was, without the parts that have come.
    pub fn cancel(&mut self, number: u64) -> Option<Download> {
        let at = self.all.iter().position(|d| d.number == number)?;
        let download = self.all.remove(at);
        download.stop.stop();
        download.forget_parts();
        self.start_some();
        Some(download)
    }

    pub fn cancel_all(&mut self) -> Vec<Download> {
        let all: Vec<_> = self.all.iter().map(|d| d.number).collect();
        // The others don't have to start before they go.
        for download in &mut self.all {
            if download.state == State::Waiting {
                download.state = State::Paused;
            }
        }
        all.into_iter().filter_map(|n| self.cancel(n)).collect()
    }

    /// See how far they are.
    pub fn measure(&mut self) {
        self.all
            .iter_mut()
            .filter(|d| d.is_running())
            .for_each(Download::measure);
    }
}

/// What a file with this address and type should end with
pub fn end_of(url: &str, mime: &str) -> &'static str {
    const KNOWN: [&str; 12] = [
        "mp3", "m4a", "m4b", "mp4", "m4v", "mov", "ogg", "opus", "aac", "flac", "webm", "wav",
    ];
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let end = path.rsplit('/').next().unwrap_or_default();
    let end = end.rsplit_once('.').map_or("", |(_, end)| end);
    if let Some(known) = KNOWN.into_iter().find(|k| end.eq_ignore_ascii_case(k)) {
        return known;
    }
    match mime {
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/ogg" => "ogg",
        "audio/opus" => "opus",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        _ => "mp3",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[derive(Clone, Default)]
    struct Nobody(Rc<RefCell<Vec<(u64, String)>>>);

    impl Loader for Nobody {
        fn start(&mut self, number: u64, file: File, _: Stop) {
            self.0.borrow_mut().push((number, file.url));
        }
    }

    fn files(urls: &[&str]) -> Vec<File> {
        let one = |url: &&str| File {
            url: (*url).to_owned(),
            path: format!("/nowhere/{url}").into(),
        };
        urls.iter().map(one).collect()
    }

    #[test]
    fn one_after_the_other() {
        let nobody = Nobody::default();
        let mut all = Downloads::new(Box::new(nobody.clone()));
        all.add("A", What::Episode("1/a".into()), files(&["a"]));
        all.add("Book", What::Book("/b".into()), files(&["b1", "b2"]));
        all.add("C", What::Episode("1/c".into()), files(&["c"]));
        all.add("C", What::Episode("1/c".into()), files(&["c"]));
        assert_eq!(all.all.len(), 3);
        let started = || {
            nobody
                .0
                .borrow_mut()
                .drain(..)
                .map(|(_, u)| u)
                .collect::<Vec<_>>()
        };
        assert_eq!(started(), ["a", "b1"]);
        assert_eq!(all.loaded(Loaded(2, Ok(()))), Over::Nothing);
        assert_eq!(started(), ["b2"]);
        assert_eq!(all.all[0].share(), Some(0.5));
        let done = all.loaded(Loaded(1, Ok(())));
        assert_eq!(
            done,
            Over::Done(What::Episode("1/a".into()), vec!["/nowhere/a".into()])
        );
        assert_eq!(started(), ["c"]);
        assert_eq!(all.loaded(Loaded(3, Err("No".into()))), Over::Failed);
        assert_eq!(all.of("1/c").unwrap().state, State::Failed("No".into()));
        all.resume(3);
        assert_eq!(started(), ["c"]);
        all.pause(3);
        // It had already ended.
        assert_eq!(all.loaded(Loaded(3, Ok(()))), Over::Nothing);
        assert_eq!(all.cancel_all().len(), 2);
        assert!(all.all.is_empty() && started().is_empty());
    }

    #[test]
    fn how_large() {
        let head = "HTTP/2 302\r\ncontent-length: 5\r\nlocation: x\r\n\r\nHTTP/2 200\r\nContent-Length: 1000\r\n\r\n";
        assert_eq!(total(head), Some(1000));
        let head =
            "HTTP/1.1 206\r\nContent-Range: bytes 100-999/1000\r\nContent-Length: 900\r\n\r\n";
        assert_eq!(total(head), Some(1000));
        assert_eq!(total("HTTP/2 200\r\n\r\n"), None);
    }

    #[test]
    fn names() {
        assert_eq!(end_of("https://a.org/b/c.M4A?x=y.mp3", ""), "m4a");
        assert_eq!(end_of("https://a.org/play/123", "audio/ogg"), "ogg");
        assert_eq!(end_of("https://a.org/run.sh", "application/x-sh"), "mp3");
    }
}
