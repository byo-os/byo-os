use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use byo::parser::parse;
use byo_feeds::{Answer as FeedAnswer, Enclosure, Feed, Item, Known};
use byo_kit::out::test_out;
use byo_kit::web::Stop;

use super::*;
use downloads::{File, Loader};
use online::Job;

/// December 24, 2026, 14:00 UTC
const NOW: i64 = 1_798_120_800;
const DAY: i64 = 86400;

/// A folder that goes when this does
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("byo-podcasts-test-{}-{n}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Keeps what would be asked.
#[derive(Clone, Default)]
struct Nobody(Rc<RefCell<Vec<Job>>>);

impl Online for Nobody {
    fn ask(&mut self, job: Job) {
        self.0.borrow_mut().push(job);
    }
}

/// The same for downloads
#[derive(Clone, Default)]
struct NoLoader(Rc<RefCell<Vec<(u64, File)>>>);

impl Loader for NoLoader {
    fn start(&mut self, number: u64, file: File, _: Stop) {
        self.0.borrow_mut().push((number, file));
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    web: Nobody,
    loader: NoLoader,
    folder: Folder,
}

fn item(id: &str, days_ago: i64) -> Item {
    Item {
        id: id.into(),
        title: format!("Episode {id}"),
        url: format!("https://a.org/{id}"),
        published: Timestamp::from_second(NOW - days_ago * DAY).ok(),
        duration: Some(1800),
        content: format!("<p>About {id}, see <a href=\"https://b.org/{id}\">this</a></p>"),
        enclosures: vec![Enclosure {
            url: format!("https://a.org/{id}.mp3"),
            mime: "audio/mpeg".into(),
            size: Some(10_000_000),
            ..Enclosure::default()
        }],
        ..Item::default()
    }
}

fn news(items: Vec<Item>) -> FeedAnswer {
    FeedAnswer::New(Box::new(byo_feeds::News {
        feed: Feed {
            title: "Bats".into(),
            author: "Ana".into(),
            home: "https://a.org".into(),
            items,
            ..Feed::default()
        },
        known: Known::default(),
        url: "https://a.org/feed".into(),
    }))
}

impl Test {
    fn new() -> Self {
        let folder = Folder::new();
        let (out, take) = test_out();
        let (web, loader) = (Nobody::default(), NoLoader::default());
        let kept = (
            Library::load(folder.0.join("data")),
            Books::load(folder.0.join("data/books.json")),
            folder.0.join("covers"),
        );
        let downloads = Downloads::new(Box::new(loader.clone()));
        let time = (TimeZone::UTC, NOW);
        let mut app = App::new(out, kept, Box::new(web.clone()), downloads, time);
        app.show();
        let mut test = Self {
            app,
            take: Box::new(take),
            web,
            loader,
            folder,
        };
        test.send("!resize 0 body width=980 height=700");
        test
    }

    /// With a podcast that has two episodes, of which one is new
    fn with_show() -> Self {
        let mut t = Self::new();
        let number = t.app.library.follow("https://a.org/feed", "");
        t.app.ask_feed(number);
        let asked = t.asked();
        assert!(
            matches!(&asked[..], [Job::Feed(1, url, _)] if url == "https://a.org/feed"),
            "{asked:?}"
        );
        t.hear(News::Feed(
            number,
            Ok(news(vec![item("one", 9), item("two", 1)])),
        ));
        t
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }

    fn hear(&mut self, news: News) -> String {
        self.app.hear(news);
        (self.take)()
    }

    fn asked(&self) -> Vec<Job> {
        self.web.0.take()
    }

    /// The start of the IDs on the page that one sees
    fn page(&self) -> String {
        format!("p{}", self.app.drawn.top().unwrap())
    }

    fn state(&mut self, path: &str, state: &str, position: f64) -> String {
        self.send(&format!(
            "!state 0 media path=\"{path}\" state={state} position={position} duration=1800"
        ))
    }
}

#[track_caller]
fn has(out: &str, part: &str) {
    assert!(out.contains(part), "no {part} in {out}");
}

#[track_caller]
fn lacks(out: &str, part: &str) {
    assert!(!out.contains(part), "{part} in {out}");
}

#[test]
fn a_window_with_nothing() {
    let mut t = Test::new();
    assert!(t.asked().is_empty(), "nobody is asked for anything");
    let out = t.send("!press 0 menu-play");
    has(&out, "handled=false");
    let out = t.send("!select 0 places selected=3");
    has(&out, "No Audiobooks");
    let out = t.send("!close 0 w");
    has(&out, "-app-window w");
    assert!(!t.app.goes_on());
}

#[test]
fn the_latest_episodes() {
    let mut t = Test::with_show();
    assert_eq!(t.app.library.latest(), ["1/two", "1/one"]);
    let page = t.page();
    let out = t.send(&format!("!open 0 {page}-list index=0"));
    has(&out, "Episode two");
    has(&out, "panes=content");
    // Only the address, and nothing of the HTML
    has(&out, "About two, see this");
    lacks(&out, "href");
    has(&out, "text-accent underline");
    let steps = t.app.drawn.pane(1).unwrap().serial;
    let out = t.send(&format!("!back 0 steps{steps}"));
    has(&out, "panes=sidebar");
}

#[test]
fn links_in_notes() {
    let mut t = Test::with_show();
    t.send("+opener files:opener");
    t.app.push(View::Episode("1/two".into()));
    let page = t.page();
    let out = t.send(&format!("!click 0 {page}-notes client-x=5 client-y=6"));
    has(&out, "?text-hit 1 ");
    // “this” begins at 15.
    let hit = |seq, index| format!(".text-hit {seq} target=podcasts:{page}-note-0 index={index}");
    let out = t.send(&hit(1, 16));
    has(&out, "?open ");
    has(&out, "https://b.org/two");
    t.send(&format!("!click 1 {page}-notes client-x=5 client-y=6"));
    lacks(&t.send(&hit(3, 2)), "?open ");
}

#[test]
fn it_plays_and_keeps_the_place() {
    let mut t = Test::with_show();
    t.app.play(&What::Episode("1/two".into()));
    let out = (t.take)();
    has(&out, "+media-view media");
    has(&out, "path=https://a.org/two.mp3");
    has(&out, "autoplay");
    has(&out, "+media-player player");
    let path = "https://a.org/two.mp3";
    t.state(path, "playing", 0.0);
    t.send("!position 0 media position=100.5");
    assert_eq!(t.app.library.mark("1/two").position, 100.5);
    // What plays goes on without the window.
    t.send("!close 0 w");
    assert!(t.app.goes_on());
    let out = t.send("!pause 0 player");
    has(&out, ".pause media");
    has(&out, "status=paused");
    let out = t.send("!stop 0 player");
    has(&out, "-media-view media");
    assert!(!t.app.goes_on());
    // The next time, it doesn't say 0 before it is there.
    t.app.show();
    t.app.play(&What::Episode("1/two".into()));
    has(&(t.take)(), "position=100.50");
    t.state(path, "playing", 0.0);
    t.app.keep_position();
    assert_eq!(t.app.library.mark("1/two").position, 100.5);
}

#[test]
fn a_connection_that_breaks_off() {
    let mut t = Test::with_show();
    let path = "https://a.org/two.mp3";
    t.app.library.enqueue("1/one", false);
    t.app.play(&What::Episode("1/two".into()));
    t.state(path, "playing", 600.0);
    let out = t.state(path, "ended", 600.0);
    lacks(&out, "one.mp3");
    assert!(!t.app.library.mark("1/two").is_played);
    assert_eq!(t.app.library.mark("1/two").position, 600.0);
    // It goes on there, and if there really is no more, that was the end.
    t.app.toggle();
    has(&(t.take)(), "position=600.00");
    t.state(path, "loading", 0.0);
    t.state(path, "playing", 600.0);
    has(&t.state(path, "ended", 601.0), "one.mp3");
    assert!(t.app.library.mark("1/two").is_played);
}

#[test]
fn the_media_daemon_starts_again() {
    let mut t = Test::with_show();
    let path = "https://a.org/two.mp3";
    t.app.play(&What::Episode("1/two".into()));
    t.state(path, "playing", 10.0);
    t.state(path, "playing", 900.0);
    t.app.pause();
    t.state(path, "loading", 0.0);
    let out = t.state(path, "playing", 0.0);
    has(&out, ".seek media position=900.00");
    has(&out, ".pause media");
    assert_eq!(t.app.library.mark("1/two").position, 900.0);
}

#[test]
fn up_next() {
    let mut t = Test::with_show();
    t.app.library.enqueue("1/one", false);
    t.app.play(&What::Episode("1/two".into()));
    let out = t.state("https://a.org/two.mp3", "ended", 1800.0);
    has(&out, "path=https://a.org/one.mp3");
    assert!(t.app.library.mark("1/two").is_played);
    assert!(t.app.library.queue().is_empty());
    // It stops at the end if someone wants to sleep then.
    t.app.library.enqueue("1/two", false);
    t.send("!activate 0 pop-sleep-end");
    t.state("https://a.org/one.mp3", "ended", 1800.0);
    assert!(t.app.now.is_none());
    assert_eq!(t.app.library.queue(), ["1/two"]);
}

#[test]
fn another_order() {
    let mut t = Test::with_show();
    t.app.library.enqueue("1/one", false);
    t.app.library.enqueue("1/two", false);
    t.app.go(View::Queue);
    has(&(t.take)(), "movable");
    let p = t.page();
    t.send(&format!(
        "!reorder 0 {p}-queue item={p}-q-1-row order=\"{p}-q-1-row\n{p}-q-0-row\""
    ));
    assert_eq!(t.app.library.queue(), ["1/two", "1/one"]);
    t.send(&format!("!press 0 {p}-q-1-remove"));
    assert_eq!(t.app.library.queue(), ["1/one"]);
}

#[test]
fn chapters_and_sleeping() {
    let mut t = Test::with_show();
    t.app.play(&What::Episode("1/two".into()));
    let path = "https://a.org/two.mp3";
    t.state(path, "playing", 1.0);
    t.send("!chapters 0 media chapters=\"0.00 Opening\n600.00 The cave\n1200.00 \"");
    assert_eq!(t.app.now.as_ref().unwrap().part(), Some(0));
    let out = t.send("!next 0 player");
    has(&out, ".seek media position=600.00");
    has(&out, "The cave");
    t.send("!activate 0 pop-sleep-part");
    assert_eq!(t.app.sleep, Some(Sleep::Part(1)));
    let out = t.send("!position 0 media position=1200.2");
    has(&out, ".pause media");
    assert_eq!(t.app.sleep, None);
}

#[test]
fn sleeping_after_a_while() {
    let mut t = Test::with_show();
    t.app.play(&What::Episode("1/two".into()));
    t.send("!activate 0 pop-sleep-5");
    let now = Instant::now();
    t.app.tick(now + Duration::from_secs(299));
    assert!(t.app.now.as_ref().unwrap().is_playing());
    t.app.tick(now + Duration::from_secs(301));
    assert!(!t.app.now.as_ref().unwrap().is_playing());
}

#[test]
fn speeds() {
    let mut t = Test::with_show();
    t.app.play(&What::Episode("1/two".into()));
    (t.take)();
    let out = t.send("!press 0 bar-speed");
    has(&out, "+popup popup at=bar-speed");
    let out = t.send("!activate 0 pop-speed-4");
    has(&out, ".set media speed=1.5");
    has(&out, "rate=1.5");
}

#[test]
fn downloading() {
    let mut t = Test::with_show();
    t.app.download("1/two", false);
    let (number, file) = t.loader.0.borrow()[0].clone();
    assert_eq!(file.url, "https://a.org/two.mp3");
    assert_eq!(file.path.extension(), Some("mp3".as_ref()));
    t.app.show_tasks();
    has(&(t.take)(), "+task task-1");
    std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
    std::fs::write(&file.path, "sound").unwrap();
    t.app.loaded(Loaded(number, Ok(())));
    has(&(t.take)(), "-task task-1");
    assert_eq!(t.app.library.downloaded(), ["1/two"]);
    // It is what plays then, and goes once it was heard.
    t.app.play(&What::Episode("1/two".into()));
    let path = file.path.to_string_lossy().into_owned();
    has(&(t.take)(), &path);
    t.state(&path, "ended", 1800.0);
    assert!(!file.path.exists() && t.app.library.downloaded().is_empty());
}

#[test]
fn a_limit_for_downloads() {
    let mut t = Test::with_show();
    t.app.settings.set("limit", "0.005", &t.app.out);
    t.app.download("1/two", true);
    assert!(t.app.downloads.all.is_empty());
    lacks(&(t.take)(), "+alert");
    t.app.download("1/two", false);
    has(&(t.take)(), "There isn’t enough space");
}

#[test]
fn nobody_is_asked_before_someone_agrees() {
    let mut t = Test::new();
    t.send("!activate 0 menu-follow");
    let (p, field) = (t.page(), t.app.field);
    let out = t.send(&format!("!change 0 {p}-field-{field} value=bats entered"));
    has(&out, "+app-window consent");
    has(&out, "api.podcastindex.org");
    assert!(t.asked().is_empty());
    let out = t.send("!press 0 consent-no");
    has(&out, "Nothing was sent.");
    assert!(t.asked().is_empty());
    t.send(&format!("!press 0 {p}-do-find"));
    t.send("!press 1 consent-yes");
    let asked = t.asked();
    let [Job::Search(number, text)] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(text, "bats");
    let hit = Hit {
        title: "Bats".into(),
        detail: "Ana".into(),
        url: "https://a.org/feed".into(),
    };
    // One of an older search doesn't count.
    lacks(
        &t.hear(News::Hits(number - 1, Ok(vec![hit.clone()]))),
        "Results",
    );
    has(&t.hear(News::Hits(*number, Ok(vec![hit]))), "Results");
    t.send(&format!("!press 0 {p}-hit-0"));
    assert!(matches!(&t.asked()[..], [Job::Feed(..)]));
    // The other server is another question.
    t.send("!activate 0 menu-free-books");
    let (p, field) = (t.page(), t.app.field);
    let out = t.send(&format!("!change 0 {p}-field-{field} value=Emma entered"));
    has(&out, "librivox.org");
    assert!(t.asked().is_empty());
}

#[test]
fn an_address() {
    let mut t = Test::new();
    // Any website can open one, so it is only shown.
    let out = t.send("!open 0 main url=\"podcast://a.org/feed\"");
    has(&out, "default-value=a.org/feed");
    assert!(t.asked().is_empty());
    let p = t.page();
    t.send(&format!("!press 0 {p}-do-find"));
    let asked = t.asked();
    let [Job::Find(number, address)] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(address, "a.org/feed");
    let FeedAnswer::New(found) = news(vec![item("one", 1)]) else {
        unreachable!();
    };
    t.hear(News::Find(*number, Ok(byo_feeds::Found::Feed(found))));
    assert_eq!(t.app.view(), &View::Show(1));
    assert_eq!(t.app.library.shows()[0].title, "Bats");
}

#[test]
fn a_free_book() {
    let mut t = Test::new();
    let library = t.folder.0.join("Audiobooks");
    std::fs::create_dir_all(&library).unwrap();
    let path = library.to_string_lossy().into_owned();
    t.app.settings.set("books", &path, &t.app.out);
    t.app.push(View::FreeBooks);
    let hit = Hit {
        title: "Emma: a novel".into(),
        ..Hit::default()
    };
    t.hear(News::FreeBook(
        hit,
        Ok(news(vec![item("a", 2), item("b", 1)])),
    ));
    let files: Vec<_> = t
        .loader
        .0
        .borrow()
        .iter()
        .map(|(_, f)| f.path.clone())
        .collect();
    assert_eq!(
        files,
        [library.join(".Emma a novel.download/01 Episode a.mp3")]
    );
    for number in [1, 1] {
        for (_, file) in t.loader.0.take() {
            std::fs::create_dir_all(file.path.parent().unwrap()).unwrap();
            std::fs::write(&file.path, "sound").unwrap();
        }
        t.app.loaded(Loaded(number, Ok(())));
    }
    assert!(library.join("Emma a novel/02 Episode b.mp3").exists());
    assert!(matches!(&t.asked()[..], [Job::Scan { .. }]));
}

#[test]
fn a_book_of_several_files() {
    let mut t = Test::new();
    let files = ["/b/01 One.mp3", "/b/02 Two.mp3"]
        .map(PathBuf::from)
        .to_vec();
    let book = books::Book {
        path: "/b".into(),
        title: "Emma".into(),
        author: "Jane Austen".into(),
        files,
        cover: None,
    };
    t.hear(News::Scan(vec![book]));
    t.app.play(&What::Book("/b".into()));
    has(&(t.take)(), "path=\"/b/01 One.mp3\"");
    t.state("/b/01 One.mp3", "playing", 20.0);
    t.send("!activate 0 menu-bookmark");
    let out = t.state("/b/01 One.mp3", "ended", 1800.0);
    has(&out, "path=\"/b/02 Two.mp3\"");
    let mark = t.app.books.mark("/b");
    assert_eq!((mark.file, mark.position), (1, 0.0));
    assert_eq!(mark.bookmarks[0].position, 20.0);
    t.app.go_to_bookmark("/b", 0);
    assert_eq!(t.app.now.as_ref().unwrap().file, 0);
    t.app.play_book("/b", 1, 0.0, true);
    t.state("/b/02 Two.mp3", "ended", 1800.0);
    assert!(t.app.books.mark("/b").is_finished && t.app.now.is_none());
}

#[test]
fn unfollowing() {
    let mut t = Test::with_show();
    t.app.push(View::Show(1));
    let p = t.page();
    let out = t.send(&format!("!press 0 {p}-do-on-unfollow"));
    has(&out, "Unfollow “Bats”?");
    t.send("!press 0 alert-unfollow button=unfollow");
    assert!(t.app.library.shows().is_empty());
    assert_eq!(t.app.view(), &View::Latest);
}

#[test]
fn lists_of_other_apps() {
    let mut t = Test::with_show();
    std::fs::create_dir_all(&t.folder.0).unwrap();
    let path = t.folder.0.join("a.opml").to_string_lossy().into_owned();
    t.app.export(&path);
    t.app.unfollow(1);
    t.app.import(&path);
    let show = &t.app.library.shows()[0];
    assert_eq!((&*show.title, &*show.url), ("Bats", "https://a.org/feed"));
    assert!(matches!(&t.asked()[..], [Job::Feed(..)]));
    assert!(Path::new(&path).exists());
}

#[test]
fn on_a_phone() {
    let mut t = Test::with_show();
    t.send("!configure 0 w width=390 height=800 device=phone");
    let out = t.send("!resize 0 body width=390 height=800");
    // What someone follows is on the page for it.
    lacks(&out, "+source-item following");
    t.app.play(&What::Episode("1/two".into()));
    has(&(t.take)(), "+view bar-line");
    let out = t.send("!click 0 bar-title");
    has(&out, "+app-window now");
    has(&out, "+slider now-seek");
    let out = t.send("!input 0 now-seek value=60");
    has(&out, "1:00");
    has(
        &t.send("!change 0 now-seek value=90"),
        ".seek media position=90.00",
    );
    has(&t.send("!close 0 now"), "-app-window now");
    device::set("w", false);
}

#[test]
fn pages_have_an_address() {
    let mut t = Test::with_show();
    let places = [
        "/",
        "/up-next",
        "/podcasts",
        "/podcasts/1",
        "/podcasts/1/two",
        "/downloads",
        "/follow",
    ];
    for place in places {
        assert!(t.app.navigate(place), "{place}");
        assert_eq!(t.app.route(), place);
    }
    for gone in ["/podcasts/2", "/podcasts/1/three", "/x", ""] {
        assert!(!t.app.navigate(gone), "{gone}");
    }
    assert_eq!(t.app.route(), "/follow");
}

#[test]
fn looking_for_episodes_in_the_background() {
    let mut t = Test::with_show();
    let number = t.app.library.shows()[0].number;
    t.app.library.show_mut(number).unwrap().checked = 0;
    (t.app.is_open, t.app.in_background) = (false, true);
    let now = Instant::now();
    t.app.tick(now);
    // It waits for what people have chosen.
    assert!(t.asked().is_empty() && t.app.goes_on());
    t.app.settings.start(&t.app.out);
    let out = (t.take)();
    let ids = out.split("+setting ").skip(1);
    let ids: Vec<_> = ids.filter_map(|s| s.split(' ').next()).collect();
    for id in ids {
        // An hour, for the one that says how often
        t.send(&format!("!change 0 {id} value=60"));
    }
    t.app.tick(now);
    assert!(matches!(&t.asked()[..], [Job::Feed(..)]));
    assert!(t.app.goes_on());
    t.hear(News::Feed(number, Ok(FeedAnswer::Same)));
    assert!(!t.app.goes_on());
}
