use std::cell::RefCell;
use std::rc::Rc;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::open::Contents;
use crate::store::tests::{Folder, found};

struct Test {
    app: WebApp,
    take: Box<dyn Fn() -> String>,
    store: Store,
    id: String,
    work: Rc<RefCell<Vec<Work>>>,
    _folder: Folder,
}

impl Test {
    /// An app with everything below `https://www.a.org/notes/`, and what it has drawn
    fn new(name: &str) -> (Self, String) {
        Self::with(name, Start::default())
    }

    fn with(name: &str, start: Start) -> (Self, String) {
        let folder = Folder::new(name);
        let store = Store::new(folder.0.clone());
        let app = store.install(&found(), "Notes").unwrap();
        let id = app.id.clone();
        let (out, take) = test_out();
        let work = Rc::<RefCell<Vec<Work>>>::default();
        let for_app = work.clone();
        let begin = move |work| for_app.borrow_mut().push(work);
        let app = WebApp::new(out, store.clone(), app, start, Box::new(begin));
        let mut test = Self {
            app,
            take: Box::new(take),
            store,
            id,
            work,
            _folder: folder,
        };
        let shown = test.send("+opener apps:opener");
        (test, shown)
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.app.command(command);
        }
        (self.take)()
    }
}

#[test]
fn a_window_without_a_browser() {
    let (mut test, shown) = Test::new("window");
    for part in [
        "+app main app-id=org.byo.WebApp.a_org_",
        "+app-window w-0",
        "+web-view page-0",
        "url=https://www.a.org/notes/",
        "scope=https://www.a.org/notes/",
        "background-color=#001020",
    ] {
        let shown = shown.replace('"', "");
        assert!(shown.contains(part), "{part} in {shown}");
    }
    let out = test.send("!state 0 page-0 url=\"https://www.a.org/notes/x\" title=X back");
    assert!(out.contains("X — Notes"), "{out}");
    // Only what is different is drawn.
    assert!(!out.contains("+web-view"), "{out}");
    let out = test.send("!activate 0 menu-back-0 !activate 1 menu-zoom-in-0");
    assert!(
        out.contains(".back page-0") && out.contains(".zoom page-0 by=in"),
        "{out}"
    );
    // One of its shortcuts, while it runs
    let out = test.send("!action 0 main name=go-0");
    assert!(
        out.contains(".load page-0") && out.contains("notes/new") && out.contains(".activate w-0"),
        "{out}"
    );
    assert!(
        test.send("!action 1 main name=go-7")
            .contains("handled=false")
    );
    // The page is asked first.
    let out = test.send("!close 0 w-0");
    assert!(
        out.contains(".close page-0") && !test.app.is_over(),
        "{out}"
    );
    test.send("!close 0 page-0");
    assert!(test.app.is_over());
}

/// Only what the bar at the top looks like
fn bar(out: &str) -> &str {
    let at = out
        .find("+view bar-0 ")
        .unwrap_or_else(|| panic!("no bar in {out}"));
    out[at..].split('{').next().unwrap()
}

#[test]
fn the_color_of_the_top() {
    let (mut test, shown) = Test::new("colors");
    // A dark one fits both, and the corners are those of the window.
    let first = bar(&shown);
    assert!(
        first.contains("#001020") && first.contains("rounded-t-concentric"),
        "{first}"
    );
    let mut found = found();
    found.manifest.theme = Some(0xf0_f2f5);
    test.app.done(Done::Checked(Ok(found.clone())));
    let out = (test.take)();
    assert!(
        !bar(&out).contains("background-color") && out.contains("text-fg"),
        "{out}"
    );
    // It changes while the app runs.
    let out = test.send("+appearance settings:look color-scheme=light accent=blue");
    assert!(
        bar(&out).contains("#f0f2f5") && out.contains("text-black"),
        "{out}"
    );
    // The page is only mentioned, for the order.
    assert!(!out.contains("+web-view"), "{out}");
    assert!(
        !test
            .send("@appearance settings:look accent=red")
            .contains("bar-0")
    );
    let out = test.send("@appearance settings:look color-scheme=dark");
    assert!(!bar(&out).contains("background-color"), "{out}");
    // The website has one for that.
    found.manifest.theme_dark = Some(0x11_1b21);
    test.app.done(Done::Checked(Ok(found)));
    assert!(bar(&(test.take)()).contains("#111b21"));
}

#[test]
fn an_address_is_no_title() {
    let (mut test, _) = Test::new("titles");
    let url = "url=\"https://www.a.org/notes/\"";
    assert!(
        test.send(&format!("!state 0 page-0 {url} title=Mine"))
            .contains("Mine — Notes")
    );
    // The first one is where it was sent from.
    for title in [
        "https://a.org/",
        "https://www.a.org/notes/",
        "www.a.org/notes/",
        "about:blank",
        " ",
    ] {
        test.send(&format!("!state 1 page-0 {url} title=Mine"));
        let out = test.send(&format!("!state 2 page-0 {url} title=\"{title}\""));
        let out = out.replace('"', "");
        assert!(
            out.contains("@app-window w-0 title=Notes"),
            "{title}: {out}"
        );
    }
}

/// The window daemon says where its buttons are.
const COVERED: &str = "width=1000 height=720 safe-area=\"28 0 0 0\" safe-corners=\"72 0 0 0\"";

#[test]
fn buttons_to_go_back() {
    let (mut test, shown) = Test::new("navigation");
    // Only a title, as low as others
    assert!(shown.contains("bar-height=28"), "{shown}");
    assert!(!shown.contains("+button do-back-0"), "{shown}");
    let out = test.send("!activate 0 menu-navigation-0");
    assert!(
        out.contains("bar-height=toolbar-sm") && out.contains("+button-group steps-0"),
        "{out}"
    );
    assert!(out.contains("+button do-forward-0"), "{out}");
    let out = test.send("!press 0 do-forward-0");
    assert!(out.contains(".forward page-0"), "{out}");
    assert_eq!(test.store.memory(&test.id).navigation, Some(true));
    let out = test.send("!activate 1 menu-navigation-0");
    assert!(
        out.contains("bar-height=28") && !out.contains("+button"),
        "{out}"
    );
    // At a page of others, one can always go back.
    let out = test.send("!state 0 page-0 url=\"https://login.org/\" title=X back");
    assert!(
        out.contains("+button do-back-0") && out.contains("+text site-0"),
        "{out}"
    );
}

#[test]
fn a_page_that_fills_the_window() {
    let (mut test, _) = Test::new("overlay");
    test.send(&format!("!configure 0 w-0 {COVERED}"));
    let out = test.send("!activate 0 menu-hide-title-0");
    assert!(
        out.contains("bar-height=36") && out.contains("-view bar-0"),
        "{out}"
    );
    // There is more around our buttons in a higher bar.
    assert!(out.contains("title-bar=\"36 80 0\""), "{out}");
    assert!(
        out.contains("+view left-0") && !out.contains("+view right-0"),
        "{out}"
    );
    assert_eq!(test.store.memory(&test.id).hides_title, Some(true));
    // Whose page it is can always be seen.
    let own = "url=\"https://www.a.org/notes/\" title=Notes";
    let out = test.send("!state 0 page-0 url=\"https://login.org/\" title=X");
    assert!(
        out.contains("+text site-0") && !out.contains("title-bar="),
        "{out}"
    );
    assert!(out.contains("-view left-0"), "{out}");
    let out = test.send(&format!("!state 1 page-0 {own}"));
    assert!(out.contains("title-bar="), "{out}");
    let out = test.send("!window 0 page-0 page=17 url=\"https://www.a.org/notes/x\" popup");
    assert!(
        out.contains("+view bar-1") && !out.contains("title-bar="),
        "{out}"
    );
    // With a title bar, there is nothing on top of the page.
    let bare = "width=1000 height=700 safe-area=\"0 0 0 0\" safe-corners=\"0 0 0 0\"";
    let out = test.send(&format!("!configure 1 w-0 {bare}"));
    assert!(
        out.contains("+web-view page-0") && !out.contains("title-bar="),
        "{out}"
    );
    test.send(&format!("!configure 2 w-0 {COVERED}"));
    // Only one of both is possible.
    let out = test.send("!activate 1 menu-navigation-0");
    assert!(
        out.contains("+button do-back-0") && !out.contains("title-bar="),
        "{out}"
    );
}

#[test]
fn a_website_that_is_made_to_fill_it() {
    let (mut test, _) = Test::new("made-for-overlay");
    test.send(&format!("!configure 0 w-0 {COVERED}"));
    let mut found = found();
    found.manifest.is_overlay = true;
    test.app.done(Done::Checked(Ok(found)));
    let out = (test.take)();
    assert!(out.contains("title-bar=\"36 80 0\""), "{out}");
    // Nobody has to like that.
    let out = test.send("!activate 0 menu-hide-title-0");
    assert!(
        out.contains("+view bar-0") && !out.contains("title-bar="),
        "{out}"
    );
    assert_eq!(test.store.memory(&test.id).hides_title, Some(false));
}

#[test]
fn links_to_elsewhere() {
    let (mut test, _) = Test::new("links");
    // It wants to log in somewhere else first.
    let out = test.send("!link 0 page-0 url=\"https://login.org/\" reason=scope");
    assert!(
        !out.contains("?open") && out.contains("+button do-here-0"),
        "{out}"
    );
    let out = test.send("!press 0 do-here-0");
    assert!(
        out.contains(".load page-0") && !out.contains(" scope=") && !out.contains("do-here"),
        "{out}"
    );
    let out = test.send("!state 0 page-0 url=\"https://login.org/\" title=\"Log in\"");
    assert!(
        out.contains("+text site-0") && out.contains("login.org"),
        "{out}"
    );
    // Back at its own pages, everything else is for the browser again.
    let out = test.send("!state 1 page-0 url=\"https://www.a.org/notes/\" title=Notes");
    assert!(
        out.contains(" scope=") && !out.contains("+text site-0"),
        "{out}"
    );
    let out = test.send("!link 1 page-0 url=\"https://b.org/\" reason=scope");
    assert!(out.contains("?open") && out.contains("b.org"), "{out}");
    // Someone wants that everything is here.
    let out = test.send("!activate 0 menu-follow-0");
    assert!(
        out.contains("+web-view page-0") && !out.contains(" scope="),
        "{out}"
    );
}

#[test]
fn windows_of_pages() {
    let (mut test, _) = Test::new("popups");
    let out =
        test.send("!window 0 page-0 page=17 url=\"https://login.org/\" popup width=400 height=500");
    assert!(
        out.contains("+app-window w-1") && out.contains("page=17") && out.contains("width=400"),
        "{out}"
    );
    // Whose page it is comes first.
    assert!(out.contains("login.org"), "{out}");
    let out = test.send("!window 1 page-0 page=18 url=\"https://b.org/\"");
    assert!(
        out.contains("?open") && !out.contains("+app-window"),
        "{out}"
    );
    let out = test.send("!close 0 page-1");
    assert!(
        out.contains("-app-window w-1") && !test.app.is_over(),
        "{out}"
    );
}

#[test]
fn it_can_go_away() {
    let (mut test, _) = Test::new("removal");
    let out = test.send("!activate 0 menu-remove-0");
    assert!(out.contains("+alert removal"), "{out}");
    let out = test.send("!press 0 removal button=cancel");
    assert!(out.contains("-alert removal"), "{out}");
    test.send("!activate 1 menu-remove-0");
    let out = test.send("!press 1 removal button=remove checked");
    assert!(out.contains("?forget 1 page-0"), "{out}");
    // If that doesn't work, it stays, as nobody could do it later.
    let out = test.send(".forget 1 error=busy");
    assert!(out.contains("busy") && !test.app.is_over(), "{out}");
    assert!(test.store.load(&test.id).is_some());
    test.send("!press 2 removal button=remove checked .forget 2");
    assert!(test.app.is_over() && test.store.load(&test.id).is_none());
}

#[test]
fn sharing_the_page() {
    let (mut test, _) = Test::new("share");
    let out = test.send("!activate 0 menu-share-0 seat=c:s");
    let out = out.replace('"', "");
    assert!(
        out.contains("+share share-0 parent=w-0 url=https://www.a.org/notes/")
            && out.contains("seat=c:s"),
        "{out}"
    );
    assert!(test.send("!done 0 share-0").contains("-share share-0"));
}

#[test]
fn a_number_at_the_icon() {
    let (mut test, shown) = Test::new("badge");
    let shown = shown.replace('"', "");
    assert!(
        shown.contains("app-scope=https://www.a.org/notes/") && shown.contains("display="),
        "{shown}"
    );
    let out = test.send("!badge 0 page-0 count=3");
    assert!(out.contains("@app main badge=3"), "{out}");
    let out = test.send("!badge 1 page-0 dot");
    assert!(
        out.contains("@app main badge") && !out.contains("badge="),
        "{out}"
    );
    assert!(test.send("!badge 2 page-0").contains("@app main ~badge"));
}

#[test]
fn files_go_to_the_website_only_if_someone_agrees() {
    let (mut test, _) = Test::new("open");
    let out = test.send("!open 0 main paths=\"/tmp/a.txt\"");
    assert!(
        out.contains("+alert opening") && out.contains("a.txt"),
        "{out}"
    );
    assert!(out.contains("www.a.org gets a copy"), "{out}");
    let out = test.send("!press 0 opening button=cancel");
    assert!(out.contains("-alert opening") && test.work.borrow().is_empty());
    test.send("!open 1 main paths=\"/tmp/a.txt\"");
    test.send("!press 1 opening button=open checked");
    let Some(Work::Read(number, launch)) = test.work.borrow_mut().pop() else {
        panic!("nothing is read");
    };
    assert_eq!(launch.url, "https://www.a.org/notes/open");
    // Nobody is asked again, and what was opened last counts.
    let out = test.send("!open 2 main paths=\"/tmp/b.txt\"");
    assert!(!out.contains("+alert"), "{out}");
    test.app
        .done(Done::Read(number, launch.clone(), Ok(Contents::default())));
    assert_eq!((test.take)(), "");
    test.app.done(Done::Read(
        number + 1,
        launch.clone(),
        Ok(Contents::default()),
    ));
    let out = (test.take)();
    assert!(
        out.contains("?launch 1 page-0") && out.contains("notes/open"),
        "{out}"
    );
    test.app
        .done(Done::Read(number + 1, launch, Err("Too large".into())));
    let out = (test.take)();
    assert!(
        out.contains("+alert failure") && out.contains("Too large"),
        "{out}"
    );
    assert!(
        test.send("!press 2 failure button=ok")
            .contains("-alert failure")
    );
}

#[test]
fn addresses_and_what_is_shared() {
    let (mut test, _) = Test::new("addresses");
    let out = test.send("!open 0 main url=\"web+note:x y\"");
    assert!(
        out.contains(".load page-0") && out.contains("n=web%2Bnote%3Ax%20y"),
        "{out}"
    );
    for url in ["mailto:a@b.org", "https://b.org/", "javascript:x"] {
        let out = test.send(&format!("!open 1 main url=\"{url}\""));
        assert!(
            out.contains("handled=false") && !out.contains(".load"),
            "{out}"
        );
    }
    let out = test.send("!share 0 main text=Hi");
    assert!(out.contains("handled=true"), "{out}");
    let Some(Work::Read(_, launch)) = test.work.borrow_mut().pop() else {
        panic!("nothing is read");
    };
    assert_eq!(
        launch.post.as_deref(),
        Some("https://www.a.org/notes/share")
    );
    assert!(test.send("!share 1 main").contains("handled=false"));
}

#[test]
fn it_begins_with_what_is_opened() {
    let of = |words: &[&str]| Start::of(words.iter().map(|w| (*w).to_owned()));
    let (_, shown) = Test::with("begin", of(&["--open", "web+note:1"]));
    assert!(shown.contains("notes/?n=web%2Bnote%3A1"), "{shown}");
    let (_, shown) = Test::with("begin-files", of(&["--open", "file:///tmp/a.txt"]));
    assert!(
        shown.contains("notes/open") && shown.contains("+alert opening"),
        "{shown}"
    );
    let (_, shown) = Test::with("begin-shortcut", of(&["go-0"]));
    assert!(shown.contains("notes/new"), "{shown}");
    let (_, shown) = Test::with("begin-nothing", of(&["--open"]));
    assert!(!shown.contains("notes/open"), "{shown}");
}

#[test]
fn another_name_has_to_be_agreed_to() {
    let (mut test, _) = Test::new("rename");
    test.send("+appearance settings:look color-scheme=light");
    let mut found = found();
    found.manifest.name = "My Bank".into();
    found.manifest.theme = Some(0xff_ffff);
    test.app.done(Done::Checked(Ok(found)));
    let out = (test.take)();
    assert!(
        out.contains("+alert update") && out.contains("My Bank"),
        "{out}"
    );
    // Colors are different at once.
    assert!(out.contains("#ffffff"), "{out}");
    assert_eq!(test.app.app.name, "Notes");
    test.send("!press 0 update button=update");
    assert_eq!(test.app.app.name, "My Bank");
    assert_eq!(test.store.load(&test.id).unwrap().name, "My Bank");
}

#[test]
fn buttons_on_a_phone() {
    let (mut test, _) = Test::new("phone");
    let out = test.send("!configure 0 w-0 width=390 height=844 device=phone mode=maximized");
    assert!(
        out.contains("+toolbar foot-bar-0") && out.contains("+button do-back-0"),
        "{out}"
    );
    let out = test.send("!configure 1 w-0 width=800 height=600");
    assert!(out.contains("-view foot-0"), "{out}");
}
