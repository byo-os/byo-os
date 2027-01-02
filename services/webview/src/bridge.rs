//! What pages of installed apps and of the browser say to us, and we to them, and what `sight.js` says about all pages.
//!
//! The engine has no message for this, but it can start a program for an extension, and pass on messages between both. That
//! program is this one again: it only copies between the engine and a socket, which the daemon or the browser that has
//! started the engine listens at. Nothing listens at a port, and the socket is in a folder that only this user can open.
//!
//! ```text
//! page - app.js - bridge.js - relay.js - engine - relay() - Bridge
//! ```
//!
//! What is in a message is from a page, so it can be anything. Which view and address it is from is what the engine says.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use byo_kit::folders::{self, Temporary};
use serde_json::{Value, json};

use crate::sight::Sight;
use crate::{place, platform};

/// What the engine calls our extension
pub const EXTENSION: &str = "webapps@byo-os.org";
/// What our extension calls this program, also in `relay.js`
const HOST: &str = "org.byo.webapps";
/// Where the socket is, for the program that the engine starts
const SOCKET: &str = "BYO_WEB_BRIDGE";

/// How much a page can say at once, in bytes. Its address is in there, too.
const LONGEST: u32 = 64 * 1024;
/// How many messages a view can send at once, and in a second. `bridge.js` never sends that many.
const BURST: f64 = 30.0;
const PACE: f64 = 10.0;
/// The same for `sight.js`, which says where a page is scrolled to for each picture, and where a finger has selected to
const SIGHTS: f64 = 200.0;
/// How many places to drag a window there can be in a page, and how far from its left edge they can end
const PLACES: usize = 16;
const WIDEST: u32 = 100_000;

/// Copy between the engine and the socket, if that is what we were started for. Returns whether it was, once that is over.
/// Has to be the first thing that a program does.
#[must_use]
pub fn relay() -> bool {
    let Some(socket) = std::env::var_os(SOCKET) else {
        return false;
    };
    // The engine gives us the path of the manifest, and who wants to talk.
    if std::env::args_os().nth(2).as_deref() != Some(OsStr::new(EXTENSION)) {
        return false;
    }
    if let Err(error) = copy(Path::new(&socket)) {
        eprintln!("pages can't talk to BYO/OS: {error}");
    }
    true
}

fn copy(socket: &Path) -> io::Result<()> {
    let mut from_us = UnixStream::connect(socket)?;
    let mut to_us = from_us.try_clone()?;
    std::thread::spawn(move || {
        let _ = pass(&mut from_us, &mut io::stdout().lock());
        std::process::exit(0);
    });
    pass(&mut io::stdin().lock(), &mut to_us)
}

fn pass(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                to.write_all(&buffer[..count])?;
                to.flush()?;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// What an app shows at its icon
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    None,
    /// There is something, but not how much.
    Dot,
    Count(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// A page is there.
    Opened,
    Closed,
    Badge(Badge),
    /// Where nothing in the page takes clicks at the height of the title bar: where each of these begins, and how wide it is
    Drag(Vec<(u32, u32)>),
    /// It wants to be installed.
    Install,
}

/// Something from the page at the top of a view
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// For answers. The next page in the same view has another one.
    pub port: u64,
    /// What the engine calls the view
    pub view: u64,
    /// Where the page was when it was loaded. The engine says so, not the page.
    pub url: String,
    pub what: What,
}

/// What `sight.js` has measured in the page at the top of a view
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub port: u64,
    pub view: u64,
    pub what: Sight,
}

#[derive(Debug, Clone, PartialEq)]
pub enum News {
    Said(Said),
    Seen(Seen),
    /// None of the pages can be reached any more, until they say something again.
    Gone,
}

/// `[x, width, x, width …]`. All of it is wrong if anything is.
fn places(at: &Value) -> Option<Vec<(u32, u32)>> {
    let numbers = at.as_array().filter(|all| all.len() <= 2 * PLACES)?;
    let numbers = numbers.iter().map(|n| u32::try_from(n.as_u64()?).ok());
    let numbers: Vec<u32> = numbers.collect::<Option<_>>()?;
    let (pairs, []) = numbers.as_chunks::<2>() else {
        return None;
    };
    let is_fine = |[x, width]: &[u32; 2]| x.checked_add(*width).is_some_and(|end| end <= WIDEST);
    let places = pairs.iter().map(|[x, width]| (*x, *width));
    pairs.iter().all(is_fine).then(|| places.collect())
}

impl News {
    fn parse(data: &[u8]) -> Option<Self> {
        let all: Value = serde_json::from_slice(data).ok()?;
        if all["by"] != "sight" {
            return Said::parse(&all).map(Self::Said);
        }
        let what = match (all["is"].as_str(), all["says"].as_str()) {
            (Some("opened"), _) => Sight::Opened,
            (Some("closed"), _) => Sight::Closed,
            (None, Some(says)) => Sight::parse(&serde_json::from_str(says).ok()?)?,
            _ => return None,
        };
        Some(Self::Seen(Seen {
            port: all["port"].as_u64()?,
            view: all["tab"].as_u64()?,
            what,
        }))
    }
}

impl Said {
    fn parse(all: &Value) -> Option<Self> {
        let what = match (all["is"].as_str(), all["says"].as_str()) {
            (Some("opened"), _) => What::Opened,
            (Some("closed"), _) => What::Closed,
            (None, Some(says)) => {
                let says: Value = serde_json::from_str(says).ok()?;
                match says["kind"].as_str()? {
                    "badge" if says["count"].is_null() => What::Badge(Badge::Dot),
                    "badge" => What::Badge(match says["count"].as_u64()? {
                        0 => Badge::None,
                        count => Badge::Count(count),
                    }),
                    "drag" => What::Drag(places(&says["at"])?),
                    "install" => What::Install,
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Self {
            port: all["port"].as_u64()?,
            view: all["tab"].as_u64()?,
            url: all["url"].as_str()?.to_owned(),
            what,
        })
    }
}

/// How much each view may still say
#[derive(Default)]
struct Limits(HashMap<(u64, bool), (f64, Instant)>);

impl Limits {
    fn allow(&mut self, news: &News, now: Instant) -> bool {
        // It is only told once that a page is gone, and has to be known.
        let (view, is_over, burst, pace) = match news {
            News::Said(said) => (said.view, said.what == What::Closed, BURST, PACE),
            News::Seen(seen) => (seen.view, seen.what == Sight::Closed, SIGHTS, SIGHTS),
            News::Gone => return true,
        };
        if is_over {
            return true;
        }
        if self.0.len() > 1000 {
            self.0.clear();
        }
        let (left, then) = self.0.entry((view, pace > PACE)).or_insert((burst, now));
        let passed = now.saturating_duration_since(*then).as_secs_f64();
        (*left, *then) = ((*left + passed * pace).min(burst), now);
        let is_fine = *left >= 1.0;
        if is_fine {
            *left -= 1.0;
        }
        is_fine
    }
}

/// One message, or nothing if it is too long
fn next(from: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length);
    if length > LONGEST {
        let skipped = io::copy(&mut from.take(u64::from(length)), &mut io::sink())?;
        return match skipped == u64::from(length) {
            true => Ok(None),
            false => Err(io::ErrorKind::UnexpectedEof.into()),
        };
    }
    let mut data = vec![0; length as usize];
    from.read_exact(&mut data)?;
    Ok(Some(data))
}

type Link = Arc<Mutex<Option<UnixStream>>>;

fn lock(link: &Link) -> MutexGuard<'_, Option<UnixStream>> {
    link.lock().unwrap_or_else(|e| e.into_inner())
}

/// Our end of it. All of it ends when this is dropped.
#[derive(Debug)]
pub struct Bridge {
    folder: Temporary,
    link: Link,
    is_over: Arc<AtomicBool>,
    /// Another thread writes, as the engine may take its time.
    messages: Sender<Vec<u8>>,
}

impl Bridge {
    /// Where an engine that is started now can reach us. What pages say goes to `tell`.
    pub fn open(tell: impl FnMut(News) + Send + 'static) -> io::Result<Self> {
        let bridge = Self::listen(tell)?;
        register(&platform::hosts(), &std::env::current_exe()?)?;
        Ok(bridge)
    }

    fn listen(tell: impl FnMut(News) + Send + 'static) -> io::Result<Self> {
        let folder = folders::temporary(place::TEMPORARY)?;
        let listener = UnixListener::bind(folder.join("s"))?;
        let (link, is_over) = (Link::default(), Arc::new(AtomicBool::new(false)));
        let (messages, to_send) = mpsc::channel();
        let (for_reading, is_over_too) = (link.clone(), is_over.clone());
        std::thread::spawn(move || hear(&listener, &for_reading, &is_over_too, tell));
        let for_writing = link.clone();
        std::thread::spawn(move || write(&to_send, &for_writing));
        Ok(Self {
            folder,
            link,
            is_over,
            messages,
        })
    }

    /// What the engine has to have in its environment
    pub fn environment(&self) -> (&'static str, OsString) {
        (SOCKET, self.folder.join("s").into_os_string())
    }

    /// Tell a page something, which is lost if it is gone.
    pub fn tell(&self, port: u64, message: &Value) {
        let message = json!({ "port": port, "say": message }).to_string();
        let Ok(length) = u32::try_from(message.len()) else {
            return;
        };
        let mut data = length.to_ne_bytes().to_vec();
        data.extend(message.into_bytes());
        let _ = self.messages.send(data);
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        if let Some(link) = lock(&self.link).take() {
            let _ = link.shutdown(Shutdown::Both);
        }
        // It may wait for someone.
        let _ = UnixStream::connect(self.folder.join("s"));
    }
}

fn hear(
    listener: &UnixListener,
    link: &Link,
    is_over: &AtomicBool,
    mut tell: impl FnMut(News) + Send,
) {
    for stream in listener.incoming() {
        if is_over.load(Ordering::SeqCst) {
            return;
        }
        let pair = stream.and_then(|s| Ok((s.try_clone()?, s)));
        let Ok((for_writing, mut stream)) = pair else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        *lock(link) = Some(for_writing);
        // There is one engine, so there is one of these at a time.
        let mut limits = Limits::default();
        while let Ok(data) = next(&mut stream) {
            let news = data.and_then(|data| News::parse(&data));
            if let Some(news) = news.filter(|n| limits.allow(n, Instant::now())) {
                tell(news);
            }
        }
        *lock(link) = None;
        tell(News::Gone);
    }
}

fn write(messages: &Receiver<Vec<u8>>, link: &Link) {
    for message in messages {
        // It isn't locked meanwhile, as this may take a while.
        let stream = lock(link).as_ref().and_then(|s| s.try_clone().ok());
        if let Some(mut stream) = stream
            && let Err(error) = stream.write_all(&message)
        {
            tracing::warn!("can't tell a page something: {error}");
        }
    }
}

/// Tell the engine that our extension may start this program. It does nothing without the variable that only an engine of
/// ours has, so it doesn't matter to a Ladybird that someone has installed.
fn register(folder: &Path, program: &Path) -> io::Result<()> {
    let manifest = json!({
        "name": HOST,
        "description": "Installed web apps in BYO/OS",
        "path": program.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": [EXTENSION],
    });
    let (path, content) = (
        folder.join(format!("{HOST}.json")),
        format!("{manifest:#}\n"),
    );
    if std::fs::read(&path).is_ok_and(|old| old == content.as_bytes()) {
        return Ok(());
    }
    byo_kit::files::store(&path, content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn framed(text: &str) -> Vec<u8> {
        let mut data = (text.len() as u32).to_ne_bytes().to_vec();
        data.extend(text.as_bytes());
        data
    }

    fn says(says: &str) -> Option<What> {
        let all = json!({ "port": 1, "tab": 2, "url": "https://a.org/", "says": says });
        said(&all.to_string()).map(|s| s.what)
    }

    fn said(text: &str) -> Option<Said> {
        match News::parse(text.as_bytes())? {
            News::Said(said) => Some(said),
            _ => None,
        }
    }

    #[test]
    fn what_pages_say() {
        let badge = |badge| Some(What::Badge(badge));
        assert_eq!(
            says(r#"{"kind":"badge","count":3}"#),
            badge(Badge::Count(3))
        );
        assert_eq!(says(r#"{"kind":"badge","count":0}"#), badge(Badge::None));
        assert_eq!(says(r#"{"kind":"badge"}"#), badge(Badge::Dot));
        assert_eq!(says(r#"{"kind":"install"}"#), Some(What::Install));
        assert_eq!(says(r#"{"kind":"badge","count":"3 more"}"#), None);
        assert_eq!(says(r#"{"kind":"badge","count":-1}"#), None);
        let drag = |at: &str| says(&format!(r#"{{"kind":"drag","at":{at}}}"#));
        assert_eq!(
            drag("[80,20,200,300]"),
            Some(What::Drag(vec![(80, 20), (200, 300)]))
        );
        assert_eq!(drag("[]"), Some(What::Drag(Vec::new())));
        let many = format!("[{}]", ["1"; 34].join(","));
        for at in [
            "5",
            "[1]",
            "[-1,2]",
            "[1,\"2\"]",
            "[1.5,2]",
            "[1,4294967295]",
            &many,
        ] {
            assert_eq!(drag(at), None, "{at}");
        }
        for text in ["", "5", "{}", r#"{"kind":"load"}"#, r#"{"kind":5}"#] {
            assert_eq!(says(text), None, "{text}");
        }
        // What it says about where it is from doesn't count.
        let text = json!({
            "port": 7, "tab": 2, "url": "https://a.org/",
            "says": r#"{"kind":"badge","tab":9,"url":"https://b.org/","port":1}"#,
        });
        let said = said(&text.to_string()).unwrap();
        assert_eq!((said.port, said.view, &*said.url), (7, 2, "https://a.org/"));
        let opened = r#"{"port":1,"tab":2,"url":"https://a.org/","is":"opened"}"#;
        assert_eq!(super::tests::said(opened).unwrap().what, What::Opened);
        assert_eq!(super::tests::said(r#"{"is":"opened","tab":-1}"#), None);
    }

    #[test]
    fn a_page_cant_say_too_much() {
        let mut limits = Limits::default();
        let start = Instant::now();
        let said = |view, what| {
            News::Said(Said {
                port: 1,
                view,
                url: String::new(),
                what,
            })
        };
        let badge = said(1, What::Badge(Badge::Dot));
        let count = (0..100).filter(|_| limits.allow(&badge, start)).count();
        assert_eq!(count, BURST as usize);
        // Others still can.
        assert!(limits.allow(&said(2, What::Install), start));
        assert!(limits.allow(&said(1, What::Closed), start));
        assert!(limits.allow(&badge, start + Duration::from_secs(1)));
        // What is measured is counted on its own.
        let seen = News::Seen(Seen {
            port: 2,
            view: 1,
            what: Sight::Opened,
        });
        let count = (0..1000).filter(|_| limits.allow(&seen, start)).count();
        assert_eq!(count, SIGHTS as usize);

        let long = "x".repeat(LONGEST as usize + 1);
        let data = [framed(&long), framed("y")].concat();
        let mut data = data.as_slice();
        assert_eq!(next(&mut data).unwrap(), None);
        assert_eq!(next(&mut data).unwrap(), Some(b"y".to_vec()));
        assert!(next(&mut data).is_err());
    }

    #[test]
    fn both_directions() {
        let (sender, news) = mpsc::channel();
        let bridge = Bridge::listen(move |n| drop(sender.send(n))).unwrap();
        let (_, socket) = bridge.environment();
        let mut engine = UnixStream::connect(&socket).unwrap();
        let text = r#"{"port":4,"tab":2,"url":"https://a.org/x","is":"opened"}"#;
        engine.write_all(&framed(text)).unwrap();
        let wait = Duration::from_secs(10);
        let News::Said(said) = news.recv_timeout(wait).unwrap() else {
            panic!("it is something else");
        };
        assert_eq!((said.view, said.what), (2, What::Opened));
        bridge.tell(said.port, &json!({ "kind": "end" }));
        engine.set_read_timeout(Some(wait)).unwrap();
        let got = next(&mut engine).unwrap().unwrap();
        let got: Value = serde_json::from_slice(&got).unwrap();
        assert_eq!(got, json!({ "port": 4, "say": { "kind": "end" } }));
        drop(engine);
        assert_eq!(news.recv_timeout(wait), Ok(News::Gone));
        let folder = Path::new(&socket).parent().unwrap().to_owned();
        assert!(folder.exists());
        drop(bridge);
        assert!(!folder.exists());
    }

    #[test]
    fn the_engine_finds_this_program() {
        let folder = std::env::temp_dir().join(format!("byo-hosts-{}", std::process::id()));
        register(&folder, Path::new("/usr/bin/byo-webview")).unwrap();
        let data = std::fs::read(folder.join("org.byo.webapps.json")).unwrap();
        let all: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(all["path"], "/usr/bin/byo-webview");
        assert_eq!(all["allowed_extensions"], json!([EXTENSION]));
        std::fs::remove_dir_all(folder).unwrap();
        // The script asks for the same name.
        let relay = include_str!("../extension/relay.js");
        assert!(relay.contains(&format!("\"{HOST}\"")));
    }
}
