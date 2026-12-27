use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::wire::{Schema, Writer};

type Sent = Arc<Mutex<VecDeque<(String, Value)>>>;
type Starts = Arc<Mutex<Vec<(u64, Place)>>>;

fn lock<T>(of: &Arc<Mutex<T>>) -> MutexGuard<'_, T> {
    of.lock().unwrap()
}

/// An engine that takes what the real one would, and does nothing
struct Fake {
    schema: Schema,
    sent: Sent,
    views: Mutex<u64>,
}

impl Engine for Fake {
    fn send(&self, name: &str, values: Value) {
        let message = self.schema.server.message(name);
        let message = message.unwrap_or_else(|| panic!("{name}"));
        if let Err(error) = Writer::message(&self.schema, &self.schema.server, message, &values) {
            panic!("{name}: {error:?}");
        }
        lock(&self.sent).push_back((name.into(), values));
    }

    /// Not a message, but among them for the tests
    fn set_sheet(&self, sheet: &str) -> bool {
        lock(&self.sent).push_back(("style.css".into(), sheet.into()));
        true
    }

    fn ask(&self, name: &str, values: Value) -> Option<Value> {
        self.send(name, values);
        let mut views = self.views.lock().unwrap();
        *views += 1;
        Some(record! { view_id: *views })
    }
}

struct Test {
    views: WebViews,
    take: Box<dyn Fn() -> String>,
    sent: Sent,
    starts: Starts,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sent, starts) = (Sent::default(), Starts::default());
        let for_start = starts.clone();
        let start = move |run: u64, place: &Place, _: &Look, _: Option<JoinHandle<()>>| {
            lock(&for_start).push((run, place.clone()));
        };
        let data = std::env::temp_dir().join("byo-webview-tests-have-none");
        let views = WebViews::new(out, "webview".into(), data, Box::new(start));
        Self {
            views,
            take: Box::new(take),
            sent,
            starts,
        }
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.views.command(command);
        }
        (self.take)()
    }

    /// Have the engine run that was asked for last. The first page is 101 in each.
    fn run(&mut self) -> (u64, Place) {
        let (run, place) = lock(&self.starts).pop().expect("nothing was started");
        let engine = Fake {
            schema: hub::schema(),
            sent: self.sent.clone(),
            views: Mutex::new(100),
        };
        let started = Started {
            engine: Box::new(engine),
            temporary: None,
        };
        self.views.started(run, Ok(started));
        (run, place)
    }

    /// A view of an app with a page that is there. It has the number 1.
    fn with(props: &str) -> (Self, u64) {
        let mut test = Self::new();
        test.send(&format!("?expand 0 app:v kind=web-view {props}"));
        let (run, _) = test.run();
        test.send("!resize 0 root-1 width=400 height=300 scale=2");
        (test, run)
    }

    fn hear(&mut self, run: u64, name: &str, value: Value) -> String {
        self.views.heard(run, name, &value);
        (self.take)()
    }

    fn sent(&self) -> Vec<(String, Value)> {
        lock(&self.sent).drain(..).collect()
    }

    fn got(&self, name: &str) -> Value {
        let sent = self.sent();
        let names: Vec<&String> = sent.iter().map(|(n, _)| n).collect();
        let found = sent.iter().find(|(n, _)| n == name);
        found
            .unwrap_or_else(|| panic!("no {name} in {names:?}"))
            .1
            .clone()
    }

    fn has(&self, name: &str) -> bool {
        self.sent().iter().any(|(n, _)| n == name)
    }
}

const PAGE: u64 = 101;

fn says(url: &str, title: &str, can_back: bool) -> Value {
    let state =
        record! { displayed_url: url, title: title, zoom_level: 1.0, can_navigate_back: can_back };
    record! { view_id: PAGE, state: state }
}

#[test]
fn standard_edit_menu() {
    let (mut test, _) = Test::with("url=\"https://a.org/\"");
    let shown = test.send("!focus 0 page-1 seat=c:s");
    assert!(
        shown.contains("+app-actions edit-1 for=app:v names=\"undo redo cut"),
        "{shown}"
    );
    test.sent();
    let shown = test.send("!activate-action 0 edit-1 name=paste-plain seat=c:s");
    assert!(
        shown.contains("!ack activate-action 0 handled=true"),
        "{shown}"
    );
    assert_eq!(
        test.got("view_paste").get("paste_mode").text(),
        "PlainTextOnly"
    );
    let shown = test.send("!blur 0 page-1 seat=c:s");
    assert!(shown.contains("-app-actions edit-1"), "{shown}");

    let (mut test, _) = Test::with("untrusted html=\"<p>a\"");
    let shown = test.send("!focus 0 page-1 seat=c:s");
    assert!(shown.contains("names=\"copy select-all\""), "{shown}");
    let shown = test.send("!activate-action 0 edit-1 name=paste seat=c:s");
    assert!(shown.contains("handled=false"), "{shown}");
    let shown = test.send("-web-view app:v");
    assert!(shown.contains("-app-actions edit-1"), "{shown}");
}

#[test]
fn a_page_for_an_app() {
    let mut test = Test::new();
    let start = (test.take)();
    assert!(
        start.contains("#claim web-view") && start.contains("web-view?back"),
        "{start}"
    );
    let shown = test.send(
        "?expand 7 app:v kind=web-view url=\"https://a.org/\" class=\"flex-1\" events=\"state\"",
    );
    assert!(
        shown.contains(".expand 7") && shown.contains("+view root-1") && shown.contains("flex-1"),
        "{shown}"
    );
    // What the app has put in is there until there is something to see.
    assert!(shown.contains("::_"), "{shown}");
    let (run, place) = test.run();
    assert_eq!(place, Place::Own("app".into()));
    let sent = test.sent();
    let find = |name: &str| &sent.iter().find(|(n, _)| n == name).unwrap().1;
    assert!(
        find("create_view")
            .get("request")
            .get("is_private")
            .text()
            .contains("No")
    );
    assert_eq!(find("view_load").get("url").text(), "https://a.org/");
    assert!(find("set_scripting_enabled").get("enabled").flag());
    test.send("!resize 0 root-1 width=400 height=300 scale=2");
    let size = test.got("view_set_viewport");
    assert_eq!(size.get("size").get("width").number(), 800.0);

    let out = test.hear(
        run,
        "view_state_changed",
        says("https://a.org/b", "B", true),
    );
    assert!(
        out.contains("!state") && out.contains("app:v") && out.contains("title=B"),
        "{out}"
    );
    assert!(
        out.contains("+state at-1") && out.contains("for=app:v"),
        "{out}"
    );
    let again = test.hear(
        run,
        "view_state_changed",
        says("https://a.org/b", "B", true),
    );
    assert!(!again.contains("!state"), "{again}");
    // From another start, which has ended
    let old = test.hear(
        run + 100,
        "view_state_changed",
        says("https://x.org/", "X", true),
    );
    assert_eq!(old, "");
    test.send(".back app:v");
    assert_eq!(
        test.got("view_traverse_the_history_by_delta")
            .get("delta")
            .number(),
        -1.0
    );
    test.send(".load app:v url=\"file:///etc/passwd\"");
    assert!(!test.has("view_load"));
    let gone = test.send("-web-view app:v");
    assert!(test.has("destroy_view"));
    assert!(gone.contains("-state at-1"), "{gone}");
}

#[test]
fn everyone_only_has_their_own_pages() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    test.send("?expand 1 other:v kind=web-view url=\"https://a.org/\"");
    let (second, place) = test.run();
    assert_eq!(place, Place::Own("other".into()));
    assert_ne!(run, second);
    // The same number for the engine, but another engine
    test.sent();
    let out = test.hear(
        second,
        "view_state_changed",
        says("https://b.org/", "B", false),
    );
    assert!(out.contains("other:v") && !out.contains("app:v"), "{out}");
    // The same app shares one, except for what is private.
    test.send("?expand 2 app:w kind=web-view url=\"https://a.org/\"");
    assert!(lock(&test.starts).is_empty());
    test.send("?expand 3 app:p kind=web-view url=\"https://a.org/\" private");
    assert_eq!(test.run().1, Place::Private("app".into()));
    let request = test.sent();
    let private = request.iter().filter(|(name, _)| name == "create_view");
    let last = private.last().unwrap().1.get("request").clone();
    assert!(last.get("is_private").text().contains("Yes"));
}

#[test]
fn a_page_that_another_one_opens() {
    let (mut test, run) = Test::with("url=\"https://a.org/\" events=\"window\"");
    let opens = |page: u64| {
        let state = record! { url: "https://a.org/login" };
        record! { view_id: PAGE, new_view_id: page, new_view_state: state }
    };
    let out = test.hear(run, "view_open_new_view", opens(500));
    assert!(out.contains("!window 0 app:v"), "{out}");
    let page = out.split("page=").nth(1).unwrap();
    let page: String = page.chars().take_while(char::is_ascii_digit).collect();
    // Someone else doesn't get it, however they know the number.
    test.send(&format!("?expand 1 other:v kind=web-view page={page}"));
    test.run();
    test.sent();
    let value = record! { view_id: 500_u64, state: record! { displayed_url: "https://a.org/in", title: "In" } };
    test.hear(run, "view_state_changed", value);
    let out = test.send(&format!(
        "?expand 2 app:w kind=web-view page={page} events=\"state\""
    ));
    assert!(out.contains("title=In"), "{out}");
    assert!(!test.has("create_view"));

    // Whoever doesn't want windows gets a link, and the page ends.
    test.send("?expand 3 app:v kind=web-view url=\"https://a.org/\" events=\"link\"");
    let out = test.hear(run, "view_open_new_view", opens(501));
    assert!(
        out.contains("!link 0 app:v") && out.contains("reason=window"),
        "{out}"
    );
    assert_eq!(test.got("destroy_view").get("view_id").id(), 501);
    assert!(!out.contains("!window"), "{out}");
}

#[test]
fn other_websites_are_for_the_browser() {
    let props = "url=\"https://a.org/app/\" scope=\"https://a.org/app/\" events=\"link\"";
    let (mut test, run) = Test::with(props);
    test.sent();
    let start = |url: &str| record! { view_id: PAGE, url: url };
    let out = test.hear(
        run,
        "view_navigation_load_start",
        start("https://a.org/app/x"),
    );
    assert!(out.is_empty() && !test.has("view_stop_loading"), "{out}");
    let out = test.hear(run, "view_navigation_load_start", start("https://b.org/"));
    assert!(test.has("view_stop_loading"));
    assert!(
        out.contains("!link 0 app:v") && out.contains("reason=scope"),
        "{out}"
    );
    // It is there nevertheless, so it goes back, without telling that again.
    test.hear(
        run,
        "view_state_changed",
        says("https://a.org/app/", "A", false),
    );
    let out = test.hear(run, "view_state_changed", says("https://b.org/", "B", true));
    assert!(test.has("view_traverse_the_history_by_delta"));
    assert!(!out.contains("!link"), "{out}");
}

#[test]
fn a_document_can_do_nothing() {
    let html = "<p onclick='x()'>Hi<script>x()</script><img src='https://t.org/a.png'>";
    let props = format!("untrusted html=\"{html}\" events=\"blocked,link\"");
    let mut test = Test::new();
    test.send(&format!("?expand 0 mail:v kind=web-view {props}"));
    let (run, place) = test.run();
    assert!(place.is_document() && !place.has_network());
    let sent = test.sent();
    let find = |name: &str| &sent.iter().find(|(n, _)| n == name).unwrap().1;
    assert!(!find("set_scripting_enabled").get("enabled").flag());
    let page = find("view_load_html").get("html").text();
    assert!(
        page.contains("Hi") && !page.contains("script>") && !page.contains("t.org/a.png"),
        "{page}"
    );
    let out = (test.take)();
    assert!(out.contains("!blocked 0 mail:v pictures=1"), "{out}");

    // A link is only told, and never opened by the engine.
    let link = format!(
        "{}{}",
        html::LINK,
        byo_kit::uri::encode(b"https://b.org/?q=1")
    );
    let value = record! { view_id: PAGE, answer_id: 4_u64, url: link.as_str() };
    let out = test.hear(run, "view_request_external_url_confirmation", value);
    assert!(
        out.contains("!link 0 mail:v") && out.contains("b.org/?q=1"),
        "{out}"
    );
    assert!(!test.got("view_answer").get("answer").flag());
    let value = record! { view_id: PAGE, url: "https://b.org/" };
    test.hear(run, "view_navigation_load_start", value);
    assert!(test.has("view_stop_loading"));
    // What someone has copied stays with them.
    test.send("+clipboard x:c types=text/plain");
    let out = test.hear(
        run,
        "app_read_clipboard_text",
        record! { request_id: 3_u64 },
    );
    assert!(!out.contains("?paste"), "{out}");
    assert_eq!(test.got("answer_clipboard_text").get("text").text(), "");
}

#[test]
fn it_goes_on_after_a_crash() {
    let (mut test, run) = Test::with("url=\"https://a.org/\" events=\"state\"");
    test.hear(
        run,
        "view_state_changed",
        says("https://a.org/b", "B", true),
    );
    test.sent();
    test.views.lost(run);
    test.run();
    assert_eq!(test.got("view_load").get("url").text(), "https://a.org/b");

    // Ours: the orchestrator has kept where it was.
    let mut test = Test::new();
    test.send("+state at-9 for=app:v given=\"https://a.org/\" url=\"https://a.org/b\"");
    let out = test.send("?expand 0 app:v kind=web-view url=\"https://a.org/\"");
    assert!(
        out.contains("-state at-9") && out.contains("+view root-10"),
        "{out}"
    );
    test.run();
    assert_eq!(test.got("view_load").get("url").text(), "https://a.org/b");

    // If it crashes all the time, it isn't started again by itself.
    let (mut test, mut run) = Test::with("url=\"https://a.org/\" events=\"state\"");
    for _ in 0..2 {
        test.views.lost(run);
        run = test.run().0;
    }
    test.views.lost(run);
    let out = (test.take)();
    assert!(lock(&test.starts).is_empty());
    assert!(
        out.contains("error=failed") && out.contains("+button do-again-1"),
        "{out}"
    );
    test.send("!press 0 do-again-1");
    test.run();
}

#[test]
fn it_isnt_installed() {
    let mut test = Test::new();
    test.send("?expand 0 app:v kind=web-view url=\"https://a.org/\" events=\"state\"");
    let (run, _) = lock(&test.starts).pop().unwrap();
    test.views.started(run, Err(String::new()));
    let out = (test.take)();
    assert!(
        out.contains("error=no-engine") && out.contains("Install Ladybird to browse the web"),
        "{out}"
    );
    let script = hub::COMPONENT.download.as_ref().unwrap();
    test.views.installer.way = component::Way::Download(script);
    let out = test.send("!press 0 do-get-component-1");
    assert!(
        out.contains("+task component-task") && out.contains("+button do-stop-component-1"),
        "{out}"
    );
    let failed = component::What::Ended(Err("No network".into()));
    test.views.component_says(component::News {
        run: 1,
        what: failed,
    });
    let out = (test.take)();
    assert!(
        out.contains("No network") && out.contains("+button do-get-component-1"),
        "{out}"
    );
    let out = test.send("!press 0 do-get-component-1");
    assert!(
        out.contains("+task component-task") && lock(&test.starts).is_empty(),
        "{out}"
    );
    test.views.component_says(component::News {
        run: 2,
        what: component::What::Ended(Ok(())),
    });
    let out = (test.take)();
    assert!(
        out.contains("-task component-task") && out.contains("+view page-1"),
        "{out}"
    );
    test.run();
}

#[test]
fn questions_of_a_page() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    let value = record! { view_id: PAGE, message: "Sure?" };
    let out = test.hear(run, "view_request_confirm", value);
    assert!(
        out.contains("+view card-1") && out.contains("Sure?"),
        "{out}"
    );
    test.sent();
    // Its keys aren't for the page meanwhile.
    let out = test.send("!keydown 0 page-1 key=a code=KeyA");
    assert!(out.contains("handled=false"), "{out}");
    let out = test.send("!press 0 say-yes-1");
    assert!(out.contains("-view veil-1"), "{out}");
    assert!(!test.sent().is_empty());
}

#[test]
fn keys_that_the_app_wants() {
    let (mut test, run) = Test::with("url=\"https://a.org/\" own-keys=\"Ctrl+W\" events=\"key\"");
    test.sent();
    let out = test.send("!keydown 0 page-1 key=w code=KeyW mod-ctrl");
    assert!(
        out.contains("handled=false") && !test.has("view_enqueue_key_event"),
        "{out}"
    );
    let out = test.send("!keydown 1 page-1 key=f code=KeyF mod-ctrl");
    assert!(out.contains("handled=true"), "{out}");
    let id = test.got("view_enqueue_key_event").get("input_id").id();
    let event = record! { type: Value::Choice("KeyDown".into(), 0) };
    let value = record! { view_id: PAGE, input_id: id, event: event };
    let out = test.hear(run, "view_finish_handling_key_event", value);
    assert!(
        out.contains("!key 0 app:v") && out.contains("key=f"),
        "{out}"
    );
}

#[test]
fn what_is_stored_can_go_away() {
    let (mut test, _) = Test::with("url=\"https://a.org/\"");
    test.sent();
    let out = test.send("?forget 4 app:v");
    assert!(out.contains(".forget 4") && !out.contains("error"), "{out}");
    assert!(test.has("destroy_view"));
    // There is a new engine if there is something to show again.
    assert!(lock(&test.starts).is_empty());
    test.send(".load app:v url=\"https://a.org/\"");
    test.run();
    assert_eq!(test.got("view_load").get("url").text(), "https://a.org/");
    let out = test.send("?forget 5 other:v");
    assert!(out.contains("error=busy"), "{out}");
}

#[test]
fn pages_look_like_the_desktop() {
    let (mut t, _) = Test::with("src=\"https://example.org\"");
    t.views.tick();
    t.sent();
    t.send(
        "+theme compositor:theme-light fg=\"#111111\" control=\"#dddddd\" accent=\"#ff0000\" \
                 +theme compositor:theme-dark fg=\"#eeeeee\" control=\"#444444\" accent=\"#ff0000\"",
    );
    t.send("+appearance settings:look color-scheme=light scroll-bars=always");
    t.views.tick();
    let sent = t.sent();
    let of = |name: &str| sent.iter().find(|(n, _)| n == name).unwrap().1.clone();
    assert!(
        of("style.css")
            .text()
            .contains("light-dark(#dddddd,#444444)")
    );
    assert_eq!(
        of("extension_command_activated").get("shortcut").text(),
        extension::SIGNAL
    );
    let info = of("ui_info_changed");
    assert!(info.get("info").get("scrollbars_always_shown").flag());
    // Nothing is new.
    t.views.tick();
    assert!(t.sent().is_empty());

    t.send("!change 0 wish-look value=plain");
    t.views.tick();
    assert!(!t.got("style.css").text().contains("light-dark("));
}
