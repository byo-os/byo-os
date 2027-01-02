use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::wire::{Schema, Writer};
use crate::{extension, html};

type Sent = Arc<Mutex<VecDeque<(String, Value)>>>;
type Starts = Arc<Mutex<Vec<(u64, Place, Role)>>>;
/// What scripts in pages were told, with their ports
type Told = Arc<Mutex<Vec<(u64, serde_json::Value)>>>;

fn lock<T>(of: &Arc<Mutex<T>>) -> MutexGuard<'_, T> {
    of.lock().unwrap()
}

/// An engine that takes what the real one would, and does nothing
struct Fake {
    schema: Schema,
    sent: Sent,
    told: Told,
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

    fn tell_page(&self, port: u64, message: &serde_json::Value) {
        lock(&self.told).push((port, message.clone()));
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
    told: Told,
    starts: Starts,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sent, starts) = (Sent::default(), Starts::default());
        let for_start = starts.clone();
        let start =
            move |run: u64, place: &Place, _: &Look, role: &Role, _: Option<JoinHandle<()>>| {
                lock(&for_start).push((run, place.clone(), role.clone()));
            };
        let data = std::env::temp_dir().join("byo-webview-tests-have-none");
        let views = WebViews::new(out, "webview".into(), data, Box::new(start));
        Self {
            views,
            take: Box::new(take),
            sent,
            told: Told::default(),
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
        let (run, place, _) = lock(&self.starts).pop().expect("nothing was started");
        let engine = Fake {
            schema: hub::schema(),
            sent: self.sent.clone(),
            told: self.told.clone(),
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

/// What the engine was told of the mouse
fn mouse(test: &Test) -> Vec<String> {
    let sent = test.sent().into_iter();
    let events = sent.filter(|(name, _)| name == "view_enqueue_mouse_event");
    let kinds = events.map(|(_, value)| value.get("event").get("type").text().to_owned());
    kinds.collect()
}

#[test]
fn a_mouse_is_a_finger_on_a_phone() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    let press = "!pointerdown 0 page-1 x=5 y=5 button=0 seat=c:s";
    let release = "!pointerup 0 page-1 x=5 y=5 button=0 seat=c:s";
    test.sent();
    // On a computer, it selects text, also outside.
    let shown = test.send(press);
    assert!(shown.contains("capture"), "{shown}");
    test.send("!pointermove 0 page-1 x=9 y=5 buttons=1");
    test.send(release);
    assert_eq!(mouse(&test), ["MouseDown", "MouseMove", "MouseUp"]);

    test.send("?expand 1 app:v kind=web-view url=\"https://a.org/\" device=phone");
    test.sent();
    let shown = test.send(press);
    assert!(!shown.contains("capture"), "{shown}");
    test.send("!pointermove 0 page-1 x=9 y=5 buttons=1");
    // It scrolls, so nothing was pressed.
    test.send("!pointercancel 0 page-1 x=9 y=5");
    assert!(mouse(&test).is_empty());
    test.send("!scroll 0 page-1 delta-y=-30 phase=move x=5 y=5");
    let event = test.got("view_enqueue_mouse_event");
    assert_eq!(event.get("event").get("wheel_delta_y").number(), 30.0);
    test.send(press);
    test.send(release);
    assert_eq!(mouse(&test), ["MouseDown", "MouseUp"]);

    // Holding text selects a word, and more if the finger moves on.
    let hold = "!pointerdown 1 page-1 x=5 y=5 button=2 seat=c:s \
                !pointerup 1 page-1 x=5 y=5 button=2 seat=c:s";
    test.send(press);
    test.send(hold);
    assert_eq!(mouse(&test), ["MouseDown", "MouseUp"]);
    let shown = test.hear(run, "view_request_context_menu", about("dogs", false));
    assert!(!shown.contains("+popup"), "{shown}");
    let shown = test.send("!pointermove 1 page-1 x=60 y=5");
    assert!(shown.contains("capture"), "{shown}");
    assert_eq!(mouse(&test), ["MouseDown", "MouseMove"]);
    test.send(release);
    assert_eq!(mouse(&test), ["MouseUp", "MouseDown", "MouseUp"]);
    let shown = test.hear(
        run,
        "view_request_context_menu",
        about("dogs and cats", false),
    );
    assert!(shown.contains("+popup context-1"), "{shown}");

    // Without moving, the menu is there once the finger is gone.
    test.send(press);
    test.send(hold);
    let shown = test.hear(run, "view_request_context_menu", about("dogs", false));
    assert!(!shown.contains("+popup"), "{shown}");
    let shown = test.send(release);
    assert!(shown.contains("+popup context-1"), "{shown}");
    // If there is nothing to select, it is there at once.
    test.send(press);
    test.send(hold);
    let shown = test.hear(run, "view_request_context_menu", about("", false));
    assert!(shown.contains("+popup context-1"), "{shown}");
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

const TOOLS: &str = "+writing-tools a:writing available languages=German +dictionary d:all +speech s:main \
    +dictation l:main +opener apps:opener";

/// What a menu of the right button is about
fn about(text: &str, is_editable: bool) -> Value {
    let place = record! { x: 20, y: 40 };
    let request = record! {
        kind: "Page", widget_position: place, is_editable: is_editable, selected_text: Some(text),
    };
    record! { view_id: PAGE, request: request }
}

fn field(is_secret: bool) -> Value {
    let ime = record! {
        is_enabled: true, is_sensitive: is_secret, cursor_position: 3, anchor_position: 0,
        text_before_cursor: "one", text_after_cursor: " two",
    };
    record! { view_id: PAGE, state: record! { input_method_state: ime, zoom_level: 1.0 } }
}

#[test]
fn what_fields_are_for() {
    let purpose = |is_enabled: bool, is_sensitive: bool, mode: &str| {
        let mode = Value::Choice(mode.to_owned(), 0);
        crate::cards::purpose(&record! {
            is_enabled: is_enabled, is_sensitive: is_sensitive, input_mode: mode,
        })
    };
    assert_eq!(purpose(true, false, "Email"), "email");
    assert_eq!(purpose(true, false, "Numeric"), "numeric");
    assert_eq!(purpose(true, true, "Numeric"), "password");
    assert_eq!(purpose(true, false, "None"), "");
    assert_eq!(purpose(false, false, "Email"), "");

    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    let ime = record! { is_enabled: true, input_mode: Value::Choice("URL".to_owned(), 3) };
    let state = record! { input_method_state: ime, zoom_level: 1.0 };
    let shown = test.hear(
        run,
        "view_state_changed",
        record! { view_id: PAGE, state: state },
    );
    assert!(shown.contains("input-purpose=url"), "{shown}");
}

#[test]
fn what_is_on_a_page() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    test.send("?page-contents 7 webview:page-1");
    test.got("view_request_accessibility_tree");
    let tree = || record! { view_id: PAGE, sequence: 1u64 };
    let shown = test.hear(run, "view_accessibility_tree_received", tree());
    assert!(shown.contains(".page-contents 7 error=failed"), "{shown}");
    let shown = test.hear(run, "view_accessibility_tree_received", tree());
    assert!(!shown.contains("page-contents"), "{shown}");
}

#[test]
fn what_is_selected() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    test.send(TOOLS);
    let shown = test.hear(run, "view_request_context_menu", about("dogs", false));
    for part in [
        "+menu-item ctx-look-up-1 label=\"Look Up “dogs”\"",
        "+menu-item ctx-search-1 label=\"Search the Web for “dogs”\"",
        "+menu-item ctx-writing-1",
        "+menu-item ctx-speak-1 label=\"Speak Selection\"",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    assert!(!shown.contains("proofread"), "{shown}");
    // A page can't start any of that, whatever it says.
    assert!(
        !shown.contains("?write") && !shown.contains(".speak"),
        "{shown}"
    );
    let shown = test.send("!activate 0 ctx-search-1 seat=c:s");
    assert!(
        shown.contains("?open") && shown.contains("duckduckgo.com/?q=dogs"),
        "{shown}"
    );
    test.sent();
    let shown = test.send("!activate 1 ctx-write-summarize-1 seat=c:s");
    assert!(!shown.contains("?write"), "{shown}");
    let request = test
        .got("view_request_selected_text")
        .get("request_id")
        .id();
    let text = Some(b"dogs".to_vec());
    let value = record! { view_id: PAGE, request_id: request, text: text };
    let shown = test.hear(run, "view_selected_text", value);
    assert!(
        shown.contains("a:writing action=summarize text=dogs seat=c:s at=webview:spot-1"),
        "{shown}"
    );

    // Dictionaries ask by themselves with ⌃⌘D.
    test.send("?text-context 7 webview:page-1 seat=c:s");
    let request = test
        .got("view_request_selected_text")
        .get("request_id")
        .id();
    let text = Some(b"dogs".to_vec());
    let value = record! { view_id: PAGE, request_id: request, text: text };
    let shown = test.hear(run, "view_selected_text", value);
    assert!(
        shown.contains(".text-context 7 error=read-only selected=dogs caret=webview:spot-1"),
        "{shown}"
    );
}

#[test]
fn rewriting_what_is_in_a_page() {
    let (mut test, run) = Test::with("url=\"https://a.org/\"");
    test.send(TOOLS);
    let shown = test.send("!focus 0 page-1 seat=c:s");
    assert!(
        shown.contains("select-all speak\" disabled=\"stop-speaking dictate\""),
        "{shown}"
    );
    // The menu may be there before it is known what is typed.
    let shown = test.hear(run, "view_request_context_menu", about("one", true));
    assert!(!shown.contains("ctx-writing-1"), "{shown}");
    let shown = test.hear(run, "view_state_changed", field(false));
    assert!(
        shown.contains("ctx-write-proofread-1") && shown.contains("select-all speak dictate"),
        "{shown}"
    );
    // The press of the right button is about what was selected before.
    test.send("!pointerdown 0 page-1 seat=c:s button=2 x=5 y=5");
    test.hear(run, "view_request_context_menu", about("one", true));
    test.sent();
    let say = |test: &mut Test, text: &str| {
        let request = test
            .got("view_request_selected_text")
            .get("request_id")
            .id();
        let text = Some(text.as_bytes().to_vec());
        let value = record! { view_id: PAGE, request_id: request, text: text };
        test.hear(run, "view_selected_text", value)
    };
    test.send("!activate 0 ctx-write-rewrite-1 seat=c:s");
    let shown = say(&mut test, "one");
    assert!(shown.contains("can-replace"), "{shown}");
    let seq = shown.split("?write ").nth(1).unwrap();
    let seq = seq.split(' ').next().unwrap();
    test.send(&format!(".write {seq} how=replace text=eins"));
    say(&mut test, "one");
    let typed = test.got("view_commit_text_from_input_method");
    assert_eq!(typed.get("text").text(), "eins");

    // Nobody else gets to know what is in there.
    test.hear(run, "view_state_changed", field(true));
    let shown = test.hear(run, "view_request_context_menu", about("one", true));
    for part in ["ctx-writing-1", "ctx-speak-1", "ctx-look-up-1"] {
        assert!(!shown.contains(part), "{part}: {shown}");
    }
    let shown = test.send("?text-context 7 webview:page-1 seat=c:s");
    assert!(shown.contains(".text-context 7 error=unhandled"), "{shown}");

    let (mut test, run) = Test::with("url=\"https://a.org/\" private");
    test.send(TOOLS);
    let shown = test.hear(run, "view_request_context_menu", about("dogs", false));
    assert!(
        shown.contains("ctx-look-up-1") && !shown.contains("ctx-writing-1"),
        "{shown}"
    );
    // It would be told to the search engine as someone else.
    assert!(!shown.contains("ctx-search-1"), "{shown}");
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
fn a_page_of_an_app_has_a_host_of_its_own() {
    let mut test = Test::new();
    test.send("?expand 0 help:v kind=web-view html=\"<p>Hi</p>\"");
    test.run();
    let hosts = |test: &Test| -> Vec<String> {
        let sent = test.sent();
        let loads = sent.iter().filter(|(n, _)| n == "view_load_navigation");
        loads
            .map(|(_, value)| {
                let page = value.get("navigation");
                assert_eq!(page.get("url").text(), "about:srcdoc");
                assert_eq!(page.get("document_resource").text(), "<p>Hi</p>");
                let from = page.get("initiator_origin_snapshot");
                from.get("host").text()
            })
            .collect()
    };
    let first = hosts(&test);
    assert_eq!(first.len(), 1);
    assert!(first[0].ends_with(".invalid") && first[0].len() > 30);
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
    let (run, ..) = lock(&test.starts).pop().unwrap();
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

mod of_installed_apps {
    use std::io::Write as _;

    use byo_kit::out::val;
    use serde_json::json;

    use super::*;
    use crate::bridge::{Badge, News, Said, What};

    const APP: &str = "url=\"https://a.org/app/\" app-scope=\"https://a.org/app/\" \
                       display=minimal-ui events=\"badge,state\"";

    fn said(url: &str, what: What) -> News {
        News::Said(Said {
            port: 5,
            view: PAGE,
            url: url.into(),
            what,
        })
    }

    fn badge(count: u64) -> What {
        What::Badge(Badge::Count(count))
    }

    #[test]
    fn only_they_have_scripts_of_ours() {
        let role = |props: &str| {
            let mut test = Test::new();
            test.send(&format!("?expand 0 app:v kind=web-view {props}"));
            let (.., role) = lock(&test.starts).pop().unwrap();
            role
        };
        let Role::App { scope, display } = role(APP) else {
            panic!("it is none");
        };
        assert_eq!(scope.to_string(), "https://a.org/app/");
        assert_eq!(display, "minimal-ui");
        assert_eq!(role("url=\"https://a.org/app/\""), Role::Plain);
        assert_eq!(role("html=x app-scope=\"https://a.org/\""), Role::Plain);
        // Anyone on the way could say that they are this website.
        assert_eq!(
            role("url=\"http://a.org/\" app-scope=\"http://a.org/\""),
            Role::Plain
        );
    }

    #[test]
    fn badges() {
        let (mut test, run) = Test::with(APP);
        let mut says = |run: u64, news: News| {
            test.views.script_says(run, news);
            (test.take)()
        };
        let own = "https://a.org/app/x?y#z";
        let out = says(run, said(own, badge(3)));
        assert!(out.contains("!badge 0 app:v count=3"), "{out}");
        let out = says(run, said(own, What::Badge(Badge::Dot)));
        assert!(out.contains("!badge 1 app:v dot"), "{out}");
        let out = says(run, said(own, What::Badge(Badge::None)));
        assert!(out.contains("!badge 2 app:v"), "{out}");
        // Not what else is on the website, another one, or another engine
        for url in ["https://a.org/", "https://b.org/app/", "about:blank", ""] {
            assert_eq!(says(run, said(url, badge(1))), "", "{url}");
        }
        assert_eq!(says(run + 1, said(own, badge(1))), "");
        assert_eq!(says(run, said(own, What::Install)), "");
        let elsewhere = Said {
            port: 5,
            view: PAGE + 1,
            url: own.into(),
            what: badge(1),
        };
        assert_eq!(says(run, News::Said(elsewhere)), "");
    }

    #[test]
    fn others_have_none() {
        for props in [
            "url=\"https://a.org/app/\" events=badge",
            "url=\"https://a.org/app/\" app-scope=\"https://a.org/app/\" private events=badge",
            "html=x app-scope=\"https://a.org/app/\" untrusted events=badge",
        ] {
            let (mut test, run) = Test::with(props);
            (test.take)();
            test.views
                .script_says(run, said("https://a.org/app/", badge(1)));
            assert_eq!((test.take)(), "", "{props}");
        }
    }

    #[test]
    fn pages_below_the_buttons_of_the_window() {
        let bar = |more: &str| format!("{APP} title-bar=\"36 80 0\" {more}");
        let (mut test, run) = Test::with(&bar(""));
        let own = "https://a.org/app/";
        test.views.script_says(run, said(own, What::Opened));
        let told = |test: &Test| -> Vec<_> { lock(&test.told).drain(..).collect() };
        let message = json!({ "kind": "title-bar", "height": 36.0, "left": 80.0, "right": 0.0 });
        assert_eq!(told(&test), [(5, message)]);

        let at = |test: &mut Test, kind: &str, x: u32, y: u32| {
            let out = test.send(&format!("!{kind} 0 page-1 x={x} y={y} button=0 seat=c:s"));
            out.contains(" handled=true")
        };
        // Next to our buttons, and at the upper edge as long as the page says nothing
        assert!(!at(&mut test, "pointerdown", 70, 30));
        assert!(
            !at(&mut test, "pointerup", 300, 200),
            "the window has that one, too"
        );
        assert!(at(&mut test, "pointerup", 300, 200));
        assert!(!at(&mut test, "dblclick", 200, 5));
        assert!(at(&mut test, "pointerdown", 200, 20));
        assert!(at(&mut test, "click", 200, 20));
        let drag = |places: &[(u32, u32)]| said(own, What::Drag(places.to_vec()));
        test.views.script_says(run, drag(&[(80, 20), (180, 60)]));
        test.sent();
        assert!(!at(&mut test, "pointerdown", 200, 20));
        assert!(!at(&mut test, "click", 200, 20));
        assert!(!test.has("view_enqueue_mouse_event"));
        assert!(at(&mut test, "pointerdown", 150, 5));
        // A page can't have more of it than the title bar, nor nothing at all.
        test.views.script_says(run, drag(&[(0, 400)]));
        assert!(at(&mut test, "pointerdown", 200, 36));
        test.views.script_says(run, drag(&[]));
        assert!(!at(&mut test, "pointerdown", 200, 5));

        // Everything in a page that is larger is at another place.
        test.views.script_says(run, drag(&[(100, 50)]));
        let state = record! { displayed_url: own, title: "A", zoom_level: 2.0 };
        let state = record! { view_id: PAGE, state: state };
        test.hear(run, "view_state_changed", state);
        assert_eq!(told(&test)[0].1["height"], 18.0);
        assert!(!at(&mut test, "pointerdown", 250, 20));
        assert!(at(&mut test, "pointerdown", 120, 20));

        // It has a title bar again.
        test.send(&format!("?expand 1 app:v kind=web-view {APP}"));
        assert_eq!(told(&test), [(5, json!({ "kind": "title-bar" }))]);
        assert!(at(&mut test, "pointerdown", 20, 20));
        test.send(&format!(
            "?expand 2 app:v kind=web-view {}",
            bar("fullscreen")
        ));
        assert!(told(&test).is_empty());
    }

    #[test]
    fn title_bars_are_checked() {
        let (mut test, run) = Test::with(&format!("{APP} title-bar=\"900 80 0\""));
        test.views
            .script_says(run, said("https://a.org/app/", What::Opened));
        assert!(lock(&test.told).is_empty(), "nothing is that high");
        // Only for installed apps
        let (mut test, _) = Test::with("url=\"https://a.org/\" title-bar=\"36 80 0\"");
        let out = test.send("!pointerdown 0 page-1 x=5 y=5 button=0");
        assert!(out.contains("handled=true"), "{out}");
    }

    #[test]
    fn files_for_the_next_page() {
        let (mut test, run) = Test::with(APP);
        let mut file = byo::memory::anonymous().unwrap();
        file.write_all(b"abc").unwrap();
        let props = [
            val("url", "https://a.org/app/open"),
            val("path", byo::memory::path_of(&file)),
            val(
                "about",
                json!({ "files": [{ "name": "a.txt", "type": "text/plain", "size": 3 }] })
                    .to_string(),
            ),
        ];
        test.sent();
        assert!(test.views.launch("app:v", &props).is_empty());
        let url = test.got("view_load").get("url").text();
        assert_eq!(url, "https://a.org/app/open");
        // The first page was still on its way.
        for url in ["https://a.org/other", "https://a.org/app/"] {
            test.views.script_says(run, said(url, What::Opened));
            assert!(lock(&test.told).is_empty(), "{url}");
        }
        let opened = || said("https://a.org/app/open", What::Opened);
        test.views.script_says(run, opened());
        let told: Vec<_> = lock(&test.told).drain(..).collect();
        assert!(told.iter().all(|(port, _)| *port == 5));
        assert_eq!(told[0].1["files"][0]["name"], "a.txt");
        assert_eq!(told[1].1["data"], "YWJj");
        // Only once
        test.views.script_says(run, opened());
        assert!(lock(&test.told).is_empty());
        // The page is there now, so it isn't loaded again.
        let page = says("https://a.org/app/open", "A", false);
        test.hear(run, "view_state_changed", page);
        test.sent();
        assert!(test.views.launch("app:v", &props).is_empty());
        assert!(!test.has("view_load") && lock(&test.told).len() == 3);
        let out = test.send("?launch 7 app:v about=x");
        assert!(out.contains(".launch 7 error=invalid"), "{out}");
    }
}

/// What is on top of a page, from what `sight.js` says
mod over_a_page {
    use serde_json::json;

    use super::*;
    use crate::bridge::{News, Seen};
    use crate::sight::{Mark, Marks, Scroll, Sight};

    const PHONE: &str = "url=\"https://a.org/\" device=phone events=scroll";

    struct Page {
        test: Test,
        run: u64,
    }

    impl Page {
        /// One that is 300 high, and has 1000 to scroll
        fn new(props: &str) -> Self {
            let (test, run) = Test::with(props);
            let mut page = Self { test, run };
            page.says(Sight::Opened);
            page.says(scrolled(0.0));
            page.told();
            page.test.sent();
            page
        }

        fn says(&mut self, what: Sight) -> String {
            let seen = Seen {
                port: 7,
                view: PAGE,
                what,
            };
            self.test.views.script_says(self.run, News::Seen(seen));
            (self.test.take)()
        }

        /// What the page was told, without the numbers of questions
        fn told(&self) -> Vec<serde_json::Value> {
            lock(&self.test.told).drain(..).map(|(_, m)| m).collect()
        }

        fn touch(&mut self, kind: &str, at: (f64, f64), button: u8) -> String {
            let (x, y) = at;
            self.test.send(&format!(
                "!{kind} 0 page-1 x={x} y={y} client-x={} client-y={} button={button} pointer-type=touch seat=c:s",
                x + 50.0,
                y + 100.0
            ))
        }

        /// A finger that stays, which selects the word there
        fn hold(&mut self, at: (f64, f64)) -> u64 {
            self.touch("pointerdown", at, 0);
            self.touch("pointerdown", at, 2);
            self.touch("pointerup", at, 2);
            let run = self.run;
            let request = record! { is_editable: false, selected_text: None::<String> };
            self.test.hear(
                run,
                "view_request_context_menu",
                record! { view_id: PAGE, request: request },
            );
            let told = self.told();
            let unit = told.iter().find(|m| m["kind"] == "unit");
            unit.unwrap_or_else(|| panic!("{told:?}"))["n"]
                .as_u64()
                .unwrap()
        }
    }

    fn scrolled(y: f64) -> Sight {
        Sight::Scroll(Scroll {
            at: (0.0, y),
            content: (400.0, 1000.0),
            view: (400.0, 300.0),
            is_bare: true,
        })
    }

    fn marks(from: f64, to: f64, is_held: bool) -> Marks {
        let end = |x| Mark {
            x,
            y: 90.0,
            height: 20.0,
            is_rtl: false,
            is_seen: true,
        };
        Marks {
            ends: [end(from), end(to)],
            has_some: from != to,
            is_back: false,
            can_edit: false,
            is_secret: false,
            is_all: false,
            is_held,
        }
    }

    #[test]
    fn the_bar_is_ours() {
        let (test, run) = Test::with("url=\"https://a.org/\" events=scroll");
        let mut page = Page { test, run };
        page.says(Sight::Opened);
        let out = page.says(scrolled(0.0));
        assert!(out.contains("+scrollbar top-1-down"), "{out}");
        assert!(!out.contains("top-1-across"), "{out}");
        let out = page.says(scrolled(200.0));
        assert!(out.contains(".scrolled top-1-down position=200"), "{out}");
        assert!(
            out.contains("!scroll") && out.contains("scroll-y=200"),
            "{out}"
        );
        page.told();
        // Someone uses it.
        page.test.send("!scroll 0 top-1-down position=350");
        assert_eq!(page.told(), [json!({ "kind": "go", "y": 350.0 })]);

        // If the engine has one, there aren't two.
        let Sight::Scroll(scroll) = scrolled(0.0) else {
            unreachable!();
        };
        let out = page.says(Sight::Scroll(Scroll {
            is_bare: false,
            ..scroll
        }));
        assert!(out.contains("-view top-1-down-place"), "{out}");
    }

    /// A finger on a grip, which is at the left of the page with its corner at (80, 80)
    fn on_grip(page: &mut Page, kind: &str, which: &str, at: (f64, f64), button: u8) -> String {
        page.test.send(&format!(
            "!{kind} 0 top-1-{which} client-x={} client-y={} button={button} pointer-type=touch seat=c:s",
            at.0 + 50.0,
            at.1 + 100.0
        ))
    }

    /// The caret is at 100, in something that one can type into.
    fn with_caret() -> Page {
        let mut page = Page::new(PHONE);
        page.touch("pointerdown", (100.0, 100.0), 0);
        page.touch("pointerup", (100.0, 100.0), 0);
        let caret = Marks {
            can_edit: true,
            ..marks(100.0, 100.0, false)
        };
        let out = page.says(Sight::Marks(0, Some(caret)));
        assert!(out.contains("+view top-1-head"), "{out}");
        // Otherwise, a finger on it would scroll the page.
        assert!(out.contains("touch-action=none"), "{out}");
        // The page shows it itself.
        assert!(
            !out.contains("top-1-head-knob") && !out.contains("top-1-head-line"),
            "{out}"
        );
        page.told();
        page
    }

    #[test]
    fn each_end_has_a_line_and_a_dot() {
        let mut page = Page::new(PHONE);
        let n = page.hold((120.0, 100.0));
        let out = page.says(Sight::Marks(n, Some(marks(100.0, 140.0, true))));
        // The first one is above the line of text, and the second one below.
        for (which, top, line, dot) in [
            ("anchor", "top=57.0", "top=33.0", "top=22.0"),
            ("head", "top=99.0", "top=-9.0", "top=10.0"),
        ] {
            let of = |part: &str| {
                let start = format!("+view top-1-{which}{part} ");
                let found = out
                    .split_once(&start)
                    .unwrap_or_else(|| panic!("{start}: {out}"))
                    .1;
                found.split(['{', '}', '\n']).next().unwrap().to_owned()
            };
            assert!(of("").contains(top), "{out}");
            assert!(
                of("-line").contains(line) && of("-line").contains("height=20.0"),
                "{out}"
            );
            assert!(of("-knob").contains(dot), "{out}");
        }
    }

    #[test]
    fn nothing_is_selected_any_more() {
        let mut page = Page::new(PHONE);
        let n = page.hold((120.0, 100.0));
        page.says(Sight::Marks(n, Some(marks(100.0, 140.0, true))));
        let out = page.touch("pointerup", (120.0, 100.0), 0);
        assert!(out.contains("+view top-1-bar-deselect"), "{out}");
        page.told();
        let out = page.test.send("!click 0 top-1-bar-deselect seat=c:s");
        assert!(out.contains("-view top-1-bar"), "{out}");
        assert_eq!(page.told()[0]["kind"], "deselect");
        let out = page.says(Sight::Marks(0, Some(marks(140.0, 140.0, false))));
        assert!(
            out.contains("-view top-1-anchor") && out.contains("-view top-1-head"),
            "{out}"
        );
    }

    #[test]
    fn a_narrow_screen_has_less_in_the_bar() {
        let mut page = Page::new(PHONE);
        page.test.send("+screen c:one x=0 y=0 width=300 height=700");
        let n = page.hold((120.0, 100.0));
        page.says(Sight::Marks(n, Some(marks(100.0, 140.0, true))));
        let out = page.touch("pointerup", (120.0, 100.0), 0);
        assert!(out.contains("+view top-1-bar-select-all"), "{out}");
        let out = page.test.send("!resize 0 top-1-bar width=310 height=40");
        assert!(out.contains("-view top-1-bar-select-all"), "{out}");
        assert!(out.contains("top-1-bar-deselect"), "{out}");
        let out = page.test.send("!resize 1 top-1-bar width=200 height=40");
        assert!(out.contains("left="), "{out}");
    }

    #[test]
    fn taps_on_the_caret_are_for_the_page() {
        let mut page = with_caret();
        page.test.sent();
        // The second one in a row selects the word.
        on_grip(&mut page, "pointerdown", "head", (102.0, 100.0), 0);
        let told = page.told();
        assert!(
            told.iter().any(|m| m["kind"] == "unit" && m["size"] == 1),
            "{told:?}"
        );

        // A single one is a click, and moving it takes the caret along.
        let mut page = with_caret();
        page.test.sent();
        std::thread::sleep(std::time::Duration::from_millis(450));
        on_grip(&mut page, "pointerdown", "head", (102.0, 100.0), 0);
        on_grip(&mut page, "pointerup", "head", (102.0, 100.0), 0);
        let sent = page.test.sent();
        assert_eq!(
            sent.iter().filter(|s| s.0.contains("mouse")).count(),
            2,
            "{sent:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(450));
        on_grip(&mut page, "pointerdown", "head", (102.0, 100.0), 0);
        on_grip(&mut page, "pointermove", "head", (122.0, 100.0), 0);
        on_grip(&mut page, "pointerup", "head", (122.0, 100.0), 0);
        let told = page.told();
        assert!(
            told.iter()
                .any(|m| m["kind"] == "take" && m["end"] == "caret"),
            "{told:?}"
        );
        assert!(page.test.sent().is_empty());
    }

    #[test]
    fn the_caret_can_be_held() {
        let mut page = with_caret();
        std::thread::sleep(std::time::Duration::from_millis(450));
        on_grip(&mut page, "pointerdown", "head", (102.0, 100.0), 0);
        page.test.send("!fire 0 top-1-hold");
        let told = page.told();
        assert!(
            told.iter().any(|m| m["kind"] == "unit" && m["size"] == 1),
            "{told:?}"
        );
    }

    #[test]
    fn an_app_can_scroll_it() {
        let test = Test::new();
        let out = (test.take)();
        // Without that, nobody would get the message.
        assert!(out.contains("web-view?scroll-to"), "{out}");

        let mut page = Page::new("url=\"https://a.org/\"");
        page.test.send(".scroll-to app:v y=120");
        page.test.send(".scroll-to app:v to=piece-3");
        let told = page.told();
        assert_eq!(told[0]["y"], 120.0);
        assert_eq!(told[1], json!({ "kind": "go", "to": "piece-3" }));
    }

    #[test]
    fn a_place_waits_for_the_page() {
        let (mut test, run) = Test::with("html=\"<p>Hi\"");
        test.send(".scroll-to app:v y=120");
        assert!(lock(&test.told).is_empty());
        let mut page = Page { test, run };
        page.says(Sight::Opened);
        assert_eq!(page.told()[0]["y"], 120.0);
    }

    #[test]
    fn holding_a_word_selects_it() {
        let mut page = Page::new(PHONE);
        let n = page.hold((100.0, 100.0));
        let out = page.says(Sight::Marks(n, Some(marks(80.0, 120.0, true))));
        assert!(
            out.contains("top-1-anchor") && out.contains("top-1-head"),
            "{out}"
        );
        // The bar comes once the finger is gone.
        assert!(!out.contains("top-1-bar"), "{out}");
        let out = page.touch("pointerup", (100.0, 100.0), 0);
        assert!(
            out.contains("top-1-bar-copy") && !out.contains("top-1-bar-paste"),
            "{out}"
        );
        page.test.sent();
        page.test.send("!click 0 top-1-bar-copy seat=c:s");
        assert!(page.test.has("view_copy_selection"));
    }

    #[test]
    fn what_was_scrolled_away_has_no_bar() {
        let mut page = Page::new(PHONE);
        let n = page.hold((100.0, 100.0));
        page.says(Sight::Marks(n, Some(marks(80.0, 120.0, true))));
        page.touch("pointerup", (100.0, 100.0), 0);
        let away = |from: f64, to: f64| {
            let mut marks = marks(80.0, 120.0, false);
            (marks.ends[0].y, marks.ends[1].y) = (from, to);
            marks.ends.iter_mut().for_each(|end| end.is_seen = false);
            Sight::Marks(0, Some(marks))
        };
        page.says(away(-200.0, -200.0));
        let out = page.test.send("!fire 0 top-1-timer");
        assert!(!out.contains("top-1-bar-copy"), "{out}");
        // Unless all that one sees is selected
        page.says(away(-200.0, 900.0));
        let out = page.test.send("!fire 1 top-1-timer");
        assert!(out.contains("top-1-bar-copy"), "{out}");
    }

    #[test]
    fn a_grip_moves_one_end() {
        let mut page = Page::new(PHONE);
        let n = page.hold((100.0, 100.0));
        page.says(Sight::Marks(n, Some(marks(80.0, 120.0, true))));
        page.touch("pointerup", (100.0, 100.0), 0);
        page.told();
        page.test
            .send("!pointerdown 0 top-1-head x=5 y=5 client-x=175 client-y=215 button=0 seat=c:s");
        let told = page.told();
        assert_eq!(
            (&told[0]["kind"], &told[0]["end"]),
            (&json!("take"), &json!("head"))
        );
        // Nobody else can take it away.
        let out = page.test.send(
            "!pointermove 0 top-1-head x=5 y=5 client-x=300 client-y=215 button=0 seat=c:other",
        );
        assert!(out.contains("handled=false"), "{out}");
        let n = told[0]["n"].as_u64().unwrap();
        page.says(Sight::Marks(n, Some(marks(80.0, 120.0, true))));
        page.test
            .send("!pointermove 0 top-1-head x=45 y=5 client-x=215 client-y=215 button=0 seat=c:s");
        let told = page.told();
        assert_eq!(told[0]["kind"], "move", "{told:?}");
    }

    #[test]
    fn without_text_there_is_a_menu() {
        let mut page = Page::new(PHONE);
        let n = page.hold((300.0, 250.0));
        let out = page.says(Sight::Marks(n, None));
        assert!(
            out.contains("+popup context-1") && !out.contains("top-1-head"),
            "{out}"
        );
        // That finger does nothing else, such as a click.
        page.test.sent();
        page.touch("pointerup", (300.0, 250.0), 0);
        assert_eq!(mouse(&page.test), Vec::<String>::new());
    }

    #[test]
    fn a_mouse_has_no_grips() {
        let mut page = Page::new(PHONE);
        let n = page.hold((100.0, 100.0));
        page.says(Sight::Marks(n, Some(marks(80.0, 120.0, true))));
        page.touch("pointerup", (100.0, 100.0), 0);
        let out = page
            .test
            .send("!keydown 0 page-1 key=a code=KeyA text=a seat=c:s");
        assert!(out.contains("-view top-1-bar"), "{out}");
        assert_eq!(page.told().last().unwrap()["on"], false);
    }
}
