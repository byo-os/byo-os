use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use byo::parser::parse;
use byo_kit::out::test_out;
use byo_kit::web::{Reply, Request, Trouble};

use super::*;
use crate::epub::tests::{files, write};

/// December 24, 2026, 14:00 UTC
const NOW: i64 = 1_798_120_800;

const FEED: &str = "<rss version='2.0'><channel><title>A Blog</title><link>https://a.org/</link>\
    <item><guid>1</guid><title>First</title><link>https://a.org/1</link><pubDate>Thu, 24 Dec 2026 10:00:00 GMT</pubDate>\
    <description><![CDATA[<p>Hello <a href='/x'>there</a></p><img src='/p.png' alt='P'><img src='https://b.net/q.png' alt='Q'>]]></description></item>\
    <item><guid>2</guid><title>Second</title><link>https://a.org/2</link><pubDate>Wed, 23 Dec 2026 10:00:00 GMT</pubDate>\
    <description>Short</description></item></channel></rss>";

/// A folder that goes when this does
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("byo-reader-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Keeps what would be asked, and has only a few pages.
#[derive(Default)]
struct Server(Mutex<Vec<String>>);

impl Fetch for Server {
    fn get(&self, request: &Request) -> Result<Reply, Trouble> {
        self.0.lock().unwrap().push(request.url.clone());
        let long = "This is a sentence with some words in it. ".repeat(10);
        let (status, body) = match request.url.as_str() {
            "https://a.org/feed" => (200, FEED.to_owned()),
            "https://a.org/2" => (
                200,
                format!("<body><article><p>{long}</p></article></body>"),
            ),
            _ => (404, String::new()),
        };
        let mut reply = Reply::of(status, &[], body.as_bytes());
        reply.url.clone_from(&request.url);
        Ok(reply)
    }
}

type Job = Box<dyn FnOnce() -> Done + Send>;

/// Jobs wait until a test wants them to be done.
struct Later(Sender<Job>);

impl Workers for Later {
    fn add(&self, job: Job) {
        self.0.send(job).unwrap();
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    jobs: Receiver<Job>,
    server: Arc<Server>,
    folder: Folder,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, jobs) = channel();
        let server = Arc::new(Server::default());
        let folder = Folder::new();
        let folders = Folders {
            data: Some(folder.file("data")),
            cache: Some(folder.file("cache")),
        };
        let app = App::new(
            out,
            "reader".into(),
            (server.clone(), Box::new(Later(sender))),
            folders,
            (TimeZone::UTC, NOW),
        );
        let mut test = Self {
            app,
            take: Box::new(take),
            jobs,
            server,
            folder,
        };
        test.app
            .settings
            .set("folder", &test.folder.0.to_string_lossy(), &test.app.out);
        test
    }

    /// With the main window
    fn open() -> Self {
        let mut test = Self::new();
        test.send("!open 0 main");
        test.send("!resize 0 body width=1100 height=700");
        test
    }

    /// With a feed that has two articles
    fn with_feed() -> Self {
        let mut test = Self::open();
        test.send("!press 0 do-add");
        test.send("!input 0 add-field value=a.org/feed");
        test.send("!press 1 add-ok");
        test.work();
        test.send("!range 0 articles first=0 last=1");
        test
    }

    fn send(&mut self, text: &str) -> String {
        self.app.commands(parse(text).unwrap());
        (self.take)()
    }

    fn work(&mut self) -> String {
        while let Ok(job) = self.jobs.try_recv() {
            self.app.done(job());
            self.app.finish();
        }
        (self.take)()
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.server.0.lock().unwrap())
    }

    fn with_book() -> (Self, String) {
        let mut test = Self::new();
        let path = test.folder.file("a.epub");
        write(&path, &files());
        test.send(&format!("!open 0 main paths=\"{}\"", path.display()));
        let out = test.work();
        (test, out)
    }

    /// Say how high all that is in the book is.
    fn lay_out(&mut self) -> String {
        let paper = &self.app.books[0].reading.paper;
        let (number, count) = (paper.number, paper.blocks.len());
        let sizes = (0..count).map(|i| {
            let seq = number as usize * 100 + i;
            format!("!resize {seq} b1-in-{number}-{i} width=600 height=30 ")
        });
        let sizes: String = sizes.collect();
        self.send(&sizes)
    }
}

fn has(out: &str, what: &str) {
    assert!(out.contains(what), "no {what} in {out}");
}

fn has_not(out: &str, what: &str) {
    assert!(!out.contains(what), "{what} in {out}");
}

#[test]
fn nobody_is_asked_before_a_feed_is_added() {
    let mut test = Test::open();
    test.work();
    let out = test.send("!press 0 now-add");
    has(&out, "BBC News");
    has(&out, "sees your IP address");
    test.work();
    test.send("!input 0 add-field value=a.org/feed");
    test.work();
    assert!(test.asked().is_empty());
    test.send("!press 1 add-ok");
    test.work();
    let asked = test.asked();
    assert_eq!(asked[0], "https://a.org/feed");
    assert!(
        asked.iter().all(|url| url.starts_with("https://a.org/")),
        "{asked:?}"
    );
    assert_eq!(test.app.store.subs()[0].name(), "A Blog");
}

#[test]
fn reading_articles() {
    let mut test = Test::with_feed();
    assert_eq!(test.app.list.len(), 2);
    let feed = test.app.store.subs()[0].id.clone();
    assert_eq!(test.app.store.unread(&feed), 2);
    test.asked();
    let out = test.send("!select 0 articles selected=0");
    has(&out, "Images from other servers weren’t loaded.");
    let out = test.send("!resize 1 a-stage width=600 height=600");
    has(&out, "content=\"Hello there\"");
    test.work();
    // The one of another server isn't asked for.
    assert_eq!(test.asked(), ["https://a.org/p.png"]);
    assert_eq!(test.app.store.unread(&feed), 1);
    test.send("!press 2 now-images");
    test.work();
    assert!(test.asked().contains(&"https://b.net/q.png".to_owned()));
    let out = test.send("!keydown 0 body key=j code=KeyJ");
    has(&out, ".select articles selected=1");
    has(&out, "content=Short");
    test.send("!keydown 1 body key=m code=KeyM");
    assert_eq!(test.app.store.unread(&feed), 1);
}

#[test]
fn the_full_text() {
    let mut test = Test::with_feed();
    test.send("!select 0 articles selected=1");
    test.send("!resize 1 a-stage width=600 height=600");
    let out = test.send("!press 2 do-full");
    has(&out, "Loading full text…");
    has(&test.work(), "This is a sentence");
    has(&test.send("!press 3 do-full"), "content=Short");
}

#[test]
fn links_go_to_the_browser() {
    let mut test = Test::with_feed();
    test.send("+opener apps:opener");
    test.send("!select 0 articles selected=0");
    test.send("!resize 1 a-stage width=600 height=600");
    let number = test.app.article.paper.number;
    let out = test.send("!pointerdown 0 a-page client-x=5 client-y=5 button=0");
    has(&out, "?text-hit ");
    has(&out, "capture=true");
    let hit = |seq: u64| format!(".text-hit {seq} target=reader:a-text-{number}-0 index=8");
    let seq = test.app.next;
    test.send(&hit(seq));
    test.send("!pointerup 0 a-page client-x=5 client-y=5 button=0");
    let seq = test.app.next;
    let out = test.send(&hit(seq));
    has(&out, " apps:opener url=");
    has(&out, "https://a.org/x");
}

#[test]
fn lists_of_feeds() {
    let mut test = Test::with_feed();
    let path = test.folder.file("list.opml");
    let text = "<opml><body><outline text='News'><outline text='B' xmlUrl='https://b.org/feed'/></outline></body></opml>";
    fs::write(&path, text).unwrap();
    test.asked();
    let out = test.send(&format!("!open 1 main paths=\"{}\"", path.display()));
    has(&out, "Import 1 feed?");
    assert_eq!(test.app.store.subs().len(), 1);
    let out = test.send("!press 0 alert-import button=import");
    has(&out, "label=News");
    test.work();
    assert_eq!(test.asked()[0], "https://b.org/feed");
    let to = test.folder.file("out.opml");
    test.send("!press 1 menu-export");
    test.send(&format!("!select 1 file-export paths=\"{}\"", to.display()));
    let list = byo_feeds::opml::parse(&fs::read(&to).unwrap()).unwrap();
    assert_eq!(list.len(), 2);
}

#[test]
fn a_book_in_its_own_window() {
    let (mut test, out) = Test::with_book();
    has(&out, "+app-window b1 title=\"A & B\"");
    assert_eq!(test.app.books[0].reading.paper.language, "en");
    // There is only the book.
    has_not(&out, "+app-window w ");
    assert!(!test.app.is_open);
    test.send("!resize 0 b1-stage width=700 height=600");
    test.lay_out();
    let out = test.send("!keydown 0 b1-body key=ArrowRight");
    // It is all on one page, so this is the next file.
    has(&out, "The end is a sentence.");
    let out = test.send("!press 0 b1-do-bookmark");
    has(&out, "Remove Bookmark");
    let key = test.app.books[0].key.clone();
    assert_eq!(test.app.states.get(&key).unwrap().bookmarks.len(), 1);
    test.send("!close 0 b1");
    assert!(!test.app.goes_on());
    let again = States::load(Some(test.folder.file("data/books")));
    assert_eq!(again.get(&key).unwrap().place.page, 1);
}

#[test]
fn searching_in_a_book() {
    let (mut test, _) = Test::with_book();
    let out = test.send("!press 0 b1-do-find");
    has(&out, "+text-field b1-find");
    test.send("!change 0 b1-find value=sentence entered");
    has(&test.work(), "The end is a sentence.");
    test.send("!resize 0 b1-stage width=700 height=600");
    test.send("!select 0 b1-list selected=0");
    has(&test.lay_out(), "13-21 bg-accent/35");
}

#[test]
fn highlights_with_notes() {
    let (mut test, _) = Test::with_book();
    test.send("!resize 0 b1-stage width=700 height=600");
    test.lay_out();
    test.app.books[0].reading.paper.selection =
        Some((paper::Spot::new(1, 0), paper::Spot::new(1, 5)));
    let out = test.send("!press 0 b1-menu-note");
    has(&out, "+alert b1-alert-note");
    has(&out, "0-5 bg-yellow-400/40");
    let out = test.send("!press 1 b1-alert-note button=ok text=\"Why?\"");
    has(&out, "0-5 bg-yellow-400/40 border-b-2 border-accent");
}

#[test]
fn books_that_cannot_be_read() {
    let mut test = Test::new();
    let path = test.folder.file("b.epub");
    fs::write(&path, "nothing").unwrap();
    test.send(&format!("!open 0 main paths=\"{}\"", path.display()));
    has(&test.work(), "isn’t an EPUB book");
}

#[test]
fn addresses_are_typed_in_but_not_asked() {
    let mut test = Test::new();
    let out = test.send("!open 0 main url=\"feed:https://a.org/feed\"");
    has(&out, "https://a.org/feed");
    test.work();
    assert!(test.asked().is_empty());
}

#[test]
fn it_ends_unless_there_are_notifications() {
    let mut test = Test::with_feed();
    let feed = test.app.store.subs()[0].id.clone();
    test.app.store.change(&feed, |s| s.notifies = true);
    assert!(test.app.commands(parse("!close 0 w").unwrap()));
    test.app.store.change(&feed, |s| s.notifies = false);
    assert!(!test.app.finish());
    assert!(test.folder.file("data/feeds.json").exists());
}

#[test]
fn news_in_the_background() {
    let mut test = Test::with_feed();
    let feed = test.app.store.subs()[0].id.clone();
    test.app.store.change(&feed, |s| s.notifies = true);
    let sub = test.app.store.sub(&feed).unwrap().clone();
    let fresh = vec![Article {
        title: "Hello".into(),
        ..Article::default()
    }];
    test.app.in_background = true;
    // It waits for what people have chosen.
    assert!(test.app.finish());
    (test.take)();
    test.app.notify(&feed, &fresh);
    let out = (test.take)();
    has(&out, "+background-notification ");
    has(&out, &format!("url=byo-reader:feed/{feed}"));
    has(&out, sub.name());
    // Nothing is due, so it ends, although this feed has notifications.
    test.app.has_asked = true;
    assert!(!test.app.finish());

    // Someone chooses the notification, which starts it again.
    test.app.in_background = false;
    let out = test.send(&format!("!open 9 main url=\"byo-reader:feed/{feed}\""));
    has(&out, ".activate w");
    assert!(test.app.choice == Choice::Feed(feed));
}

#[test]
fn free_books_are_only_asked_for_after_a_question() {
    let mut test = Test::open();
    test.work();
    let out = test.send("!navigate 0 nav route=/books/free");
    has(&out, "Pride and Prejudice");
    let out = test.send("!press 0 free-get-0");
    has(&out, "www.gutenberg.org");
    has(&out, "+app-window consent");
    test.send("!press 1 consent-no");
    test.work();
    assert!(test.asked().is_empty());

    test.send("!input 0 free-find value=alice");
    test.work();
    assert!(test.asked().is_empty());
    let out = test.send("!change 0 free-find value=alice entered");
    has(&out, "“alice”");
    has(&test.send("!press 2 consent-yes"), "Searching…");
    let out = test.work();
    has(&out, "couldn’t answer (error 404)");
    assert!(test.asked()[0].starts_with("https://www.gutenberg.org/ebooks/search.opds/"));
    // Another website is another question.
    test.send("!change 1 free-source value=archive");
    has(
        &test.send("!change 2 free-find value=alice entered"),
        "archive.org",
    );
    test.work();
    assert!(test.asked().is_empty());
}

#[test]
fn sections_at_the_side() {
    let mut test = Test::with_feed();
    test.send("!select 0 places selected=6");
    has(&test.work(), "No Books");
    let out = test.send("!change 0 side-4 collapsed=true");
    has(&out, "collapsed");
    has_not(&out, "label=\"Free Books\"");
    let out = test.send("!change 1 side-4 collapsed=false");
    has(&out, "label=\"Free Books\"");
    has(&test.send("!press 0 head-add"), "+app-window add-sheet");
}

#[test]
fn japanese_books_are_vertical() {
    let mut test = Test::new();
    let path = test.folder.file("a.epub");
    let text =
        "<p>吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。</p>".repeat(9);
    let page = format!("<html><body>{text}</body></html>");
    let mut files = files();
    for (_, data) in files.iter_mut().filter(|(n, _)| n.contains("/text/")) {
        *data = &page;
    }
    write(&path, &files);
    test.send(&format!("!open 0 main paths=\"{}\"", path.display()));
    has(&test.work(), "writing-vertical-rl");
    let out = test.send("!press 0 pop-writing-horizontal");
    assert!(out.is_empty() || !out.contains("vertical"));
}
