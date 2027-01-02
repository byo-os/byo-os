use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::places::{Open, Places};
use crate::wire::{Schema, Writer};

type Sent = Rc<RefCell<VecDeque<(String, Value)>>>;
/// What scripts in pages were told, with their ports
type Told = Rc<RefCell<Vec<(u64, serde_json::Value)>>>;

/// An engine that takes what the real one would, and does nothing
struct Fake {
    schema: Schema,
    sent: Sent,
    told: Told,
    views: RefCell<u64>,
    /// Where the page is in the history
    step: Rc<Cell<Option<i32>>>,
}

impl hub::Engine for Fake {
    fn send(&self, name: &str, values: Value) {
        let message = self
            .schema
            .server
            .message(name)
            .unwrap_or_else(|| panic!("{name}"));
        if let Err(error) = Writer::message(&self.schema, &self.schema.server, message, &values) {
            panic!("{name}: {error:?}");
        }
        self.sent.borrow_mut().push_back((name.into(), values));
    }

    /// Not a message, but among them for the tests
    fn set_sheet(&self, sheet: &str) -> bool {
        self.sent
            .borrow_mut()
            .push_back(("style.css".into(), sheet.into()));
        true
    }

    fn tell_page(&self, port: u64, message: &serde_json::Value) {
        self.told.borrow_mut().push((port, message.clone()));
    }

    fn ask(&self, name: &str, values: Value) -> Option<Value> {
        if name == "view_history_step_at_delta" {
            // As if there was one before and one after the page
            let step = self
                .step
                .get()
                .map(|s| s + values.get("delta").number() as i32);
            return Some(record! { step: step });
        }
        self.send(name, values);
        *self.views.borrow_mut() += 1;
        Some(record! { view_id: *self.views.borrow() })
    }
}

struct Test {
    browser: Browser,
    take: Box<dyn Fn() -> String>,
    sent: Sent,
    told: Told,
    step: Rc<Cell<Option<i32>>>,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let sent = Sent::default();
        let for_engine = sent.clone();
        let told = Told::default();
        let to_pages = told.clone();
        let step = Rc::new(Cell::new(None));
        let of_engine = step.clone();
        let start = move |_: &Look| {
            let fake = Fake {
                schema: hub::schema(),
                sent: for_engine.clone(),
                told: to_pages.clone(),
                views: RefCell::new(100),
                step: of_engine.clone(),
            };
            Ok(Box::new(fake) as Box<dyn hub::Engine>)
        };
        let mut browser = Browser::new(out, "app".into(), Places::default(), Box::new(start));
        browser.now = || 1000;
        browser.start();
        let n = browser.open_window(false);
        browser.open(n, None, "");
        assert_eq!(n, 1);
        let mut test = Self {
            browser,
            take: Box::new(take),
            sent,
            told,
            step,
        };
        test.send("!resize 0 stage-2 width=800 height=600 scale=2");
        test
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            self.browser.command(command);
        }
        (self.take)()
    }

    fn hear(&mut self, name: &str, value: Value) -> String {
        self.browser.heard(name, &value);
        (self.take)()
    }

    /// All that the engine got, by name
    fn sent(&self) -> Vec<(String, Value)> {
        self.sent.borrow_mut().drain(..).collect()
    }

    fn got(&self, name: &str) -> Value {
        let sent = self.sent();
        let names: Vec<&String> = sent.iter().map(|(n, _)| n).collect();
        let found = sent
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no {name} in {names:?}"));
        found.1.clone()
    }

    /// Types an address and presses Enter. The tab is 2 and its view 102.
    fn go(&mut self, text: &str) -> String {
        let shown = self.send(&format!("!input 1 address-1 value=\"{text}\""));
        shown + &self.send(&format!("!change 1 address-1 value=\"{text}\" entered"))
    }
}

const VIEW: u64 = 102;

fn state(url: &str, title: &str, takes_text: bool, is_secret: bool) -> Value {
    let ime = record! { is_enabled: takes_text, is_sensitive: is_secret, text_before_cursor: "ab", text_after_cursor: "c" };
    record! { displayed_url: url, title: title, zoom_level: 1.0, can_navigate_back: true, input_method_state: ime }
}

fn says(url: &str, title: &str, takes_text: bool, is_secret: bool) -> Value {
    record! { view_id: VIEW, state: state(url, title, takes_text, is_secret) }
}

#[test]
fn an_address_and_words_to_search_for() {
    let mut t = Test::new();
    t.sent();
    let out = t.go("example.org");
    assert!(out.contains("Open website"), "{out}");
    let sent = t.sent();
    let names: Vec<&str> = sent.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.starts_with(&["create_view"]), "{names:?}");
    let viewport = sent.iter().find(|(n, _)| n == "view_set_viewport").unwrap();
    assert_eq!(viewport.1.get("size").get("width").number(), 1600.0);
    let load = sent.iter().find(|(n, _)| n == "view_load").unwrap();
    assert_eq!(
        (
            load.1.get("url").text().as_str(),
            load.1.get("view_id").id()
        ),
        ("https://example.org", VIEW)
    );
    // With arrow keys, one of the others
    t.hear(
        "view_visited_page",
        record! { view_id: VIEW, url: "https://words.org/", title: "Words" },
    );
    let out = t.send("!input 2 address-1 value=words");
    assert!(
        out.contains("Search with DuckDuckGo") && out.contains("content=Words"),
        "{out}"
    );
    assert!(out.contains("?measure"));
    t.send("!keydown 0 body-1 key=ArrowDown");
    t.send("!change 2 address-1 value=words entered");
    assert_eq!(t.got("view_load").get("url").text(), "https://words.org/");
    // What was typed goes away once the page is clicked.
    assert!(
        t.send("!input 3 address-1 value=words")
            .contains("+view guesses-1")
    );
    let out = t.send("!focus 0 page-2 seat=compositor:seat");
    assert!(
        out.contains("-view guesses-1") && out.contains("value=example.org"),
        "{out}"
    );
    t.go("two words");
    assert_eq!(
        t.got("view_load").get("url").text(),
        "https://duckduckgo.com/?q=two%20words"
    );
    // What is typed isn't sent anywhere before that.
    assert!(
        !t.sent()
            .iter()
            .any(|(n, _)| n == "fetch_search_suggestions")
    );
}

#[test]
fn keys_are_for_the_page_first() {
    let mut t = Test::new();
    t.go("a.org");
    t.sent();
    let out = t.send("!keydown 0 page-2 key=f code=KeyF mod-ctrl");
    assert!(out.contains("handled=true") && !out.contains("+text-field find-1"));
    let id = t.got("view_enqueue_key_event").get("input_id").id();
    let event = record! { type: Value::Choice("KeyDown".into(), 0) };
    let out = t.hear(
        "view_finish_handling_key_event",
        record! { view_id: VIEW, input_id: id, event: event },
    );
    assert!(out.contains("+text-field find-1"), "{out}");
    // A page can't keep these.
    let out = t.send("!keydown 1 page-2 key=t code=KeyT mod-ctrl");
    assert!(out.contains("New Tab") && t.sent().iter().all(|(n, _)| n != "view_enqueue_key_event"));
    // ⌘ is Control for it.
    t.send("+key-bindings k:x style=mac");
    t.send("!keydown 2 page-2 key=a code=KeyA mod-meta");
    let event = t.got("view_enqueue_key_event");
    // On a Mac, the engine knows ⌘ itself.
    let (command, line_start) = match platform::HAS_MAC_KEYS {
        true => (8.0, "Key_Left"),
        false => (2.0, "Key_Home"),
    };
    assert_eq!(event.get("event").get("modifiers").number(), command);
    t.send("!keydown 3 page-2 key=ArrowLeft code=ArrowLeft mod-meta");
    t.send("!keyup 0 page-2 key=ArrowLeft code=ArrowLeft");
    let sent = t.sent();
    assert!(
        sent.iter()
            .all(|(_, v)| v.get("event").get("key").text() == line_start),
        "{sent:?}"
    );
    // Text only goes to where it is wanted.
    let out = t.hear(
        "view_state_changed",
        says("https://a.org/", "A", true, true),
    );
    assert!(
        out.contains("textinput,composition") && out.contains("input-purpose=password"),
        "{out}"
    );
    assert!(t.send("?text-context 1 page-2").contains("error"));
    t.hear(
        "view_state_changed",
        says("https://a.org/", "A", true, false),
    );
    assert!(t.send("?text-context 2 page-2").contains("before=ab"));
    t.send("!textinput 0 page-2 text=é delete-before=1");
    let text = t.got("view_commit_text_from_input_method");
    assert_eq!(
        (
            text.get("text").text().as_str(),
            text.get("replacement_start").number()
        ),
        ("é", -1.0)
    );
}

#[test]
fn the_first_letter_stays() {
    let mut t = Test::new();
    t.go("a.org");
    t.hear(
        "view_state_changed",
        says("https://a.org/", "A", false, false),
    );
    // Another `value` would replace what was typed.
    let out = t.send("!input 2 address-1 value=S");
    assert!(!out.contains(" value="), "{out}");
}

#[test]
fn what_is_on_a_page() {
    let mut t = Test::new();
    t.go("a.org");
    let out = t.send("?page-contents 4 page-9");
    assert!(out.contains(".page-contents 4 error=unhandled"), "{out}");
    t.sent();
    t.send("?page-contents 5 page-2 node=7 reveal");
    let what = t.got("view_perform_accessibility_action");
    assert_eq!(what.get("node_id").id(), 7);
    let out = t.hear(
        "view_accessibility_tree_received",
        record! { view_id: VIEW, sequence: 1u64 },
    );
    assert!(out.contains(".page-contents 5 error=failed"), "{out}");
    // It is told only once.
    let out = t.hear(
        "view_accessibility_tree_received",
        record! { view_id: VIEW, sequence: 2u64 },
    );
    assert!(!out.contains("page-contents"), "{out}");
}

#[test]
fn tabs_and_windows_come_and_go() {
    let mut t = Test::new();
    t.go("a.org");
    let first = t.hear(
        "view_state_changed",
        says("https://a.org/", "A", false, false),
    );
    let out = t.hear("app_open_url_in_new_tab", record! { url: "https://b.org/", activate_tab: Value::Choice("No".into(), 1), source_view_id: Some(VIEW) });
    assert!(first.contains("label=A"), "{first}");
    assert!(out.contains("label=b.org"), "{out}");
    let new = *t.browser.tabs.keys().max().unwrap();
    assert_eq!(t.browser.front(1), Some(2));
    let out = t.send("!keydown 0 page-2 key=2 code=Digit2 mod-meta");
    assert_eq!(t.browser.front(1), Some(new));
    assert!(
        out.contains(&format!("active=tab-1-{new}")) && out.contains(&format!(".focus page-{new}")),
        "{out}"
    );
    // It is asked first.
    t.sent();
    t.send(&format!("!close 0 tab-1-{new}"));
    assert_eq!(t.got("view_request_close").get("view_id").id(), 103);
    let out = t.hear(
        "view_request_before_unload",
        record! { view_id: 103u64, answer_id: 5u64 },
    );
    assert!(out.contains("Leave this page?"));
    t.send(&format!("!press 0 say-yes-{new}"));
    assert!(t.got("view_answer").get("answer").flag());
    let out = t.hear("view_close", record! { view_id: 103u64 });
    assert!(
        out.contains(&format!("-tab tab-1-{new}")) && out.contains(".focus page-2"),
        "{out}"
    );
    t.got("destroy_view");
    t.send("!activate 0 menu-reopen-1");
    assert_eq!(t.got("view_load").get("url").text(), "https://b.org/");
    // Private ones aren't in the history, and nothing is left of them.
    let out = t.send("!activate 0 menu-private-1");
    assert!(out.contains("history and cookies aren’t kept"), "{out}");
    let n = t.browser.windows.last().unwrap().0;
    let before = t.browser.places.search("").len();
    t.send(&format!("!change 0 address-{n} value=secret.org entered"));
    assert!(t.got("create_view").get("request").get("is_private").text() == "Yes");
    t.hear(
        "view_visited_page",
        record! { view_id: 105u64, url: "https://secret.org/", title: "S" },
    );
    assert_eq!(t.browser.places.search("").len(), before);
    t.hear("view_close", record! { view_id: 105u64 });
    t.got("reset_private_browsing_session");
    // Links from elsewhere
    t.send("!open 0 main url='https://c.org/'");
    assert_eq!(t.got("view_load").get("url").text(), "https://c.org/");
    t.send("!open 0 main url='javascript:alert(1)'");
    assert!(t.sent().is_empty());
    // Quitting closes one window after the other.
    t.send("!quit 0 main");
    for view in 100..110u64 {
        t.hear("view_close", record! { view_id: view });
    }
    assert!(!t.browser.is_needed());
}

#[test]
fn pages_ask_and_show_menus() {
    let mut t = Test::new();
    t.go("a.org");
    t.sent();
    let out = t.hear(
        "view_request_prompt",
        record! { view_id: VIEW, message: "Your\nname?", default_value: "x" },
    );
    assert!(
        out.contains("a.org says") && out.contains(".focus field-0-2"),
        "{out}"
    );
    t.send("!input 0 field-0-2 value=Ada");
    t.send("!keydown 0 card-2 key=Enter");
    assert_eq!(t.got("view_prompt_closed").get("response").text(), "Ada");
    let option = |id: u32, label: &str, selected: bool| {
        Value::Variant(
            0,
            Box::new(record! { id: id, label: label, selected: selected }),
        )
    };
    let group = Value::Variant(
        1,
        Box::new(record! { label: "More", items: vec![record! { id: 8u32, label: "Eight" }] }),
    );
    let rect = record! { x: 20, y: 40, width: 200, height: 30 };
    let items = vec![option(4, "Four", true), option(5, "Five", false), group];
    let out = t.hear(
        "view_request_select_dropdown",
        record! { view_id: VIEW, request_id: 9u64, select_rect: rect, items: items },
    );
    assert!(
        out.contains("left=10.0")
            && out.contains("+popup pick-2 at=spot-2")
            && out.contains("+menu-item option-8-2"),
        "{out}"
    );
    let out = t.send("!activate 0 option-5-2 !close 0 pick-2 reason=done");
    let closed = t.got("view_select_dropdown_closed");
    assert_eq!(
        (
            closed.get("request_id").id(),
            closed.get("selected_item_id").id()
        ),
        (9, 5)
    );
    assert!(out.contains("-popup pick-2"));
    let link = record! { url: "https://b.org/", navigation_id: "n" };
    let request = record! { kind: Value::Choice("Link".into(), 1), widget_position: record! { x: 2, y: 4 }, link_navigation: Some(link) };
    let out = t.hear(
        "view_request_context_menu",
        record! { view_id: VIEW, request: request },
    );
    assert!(
        out.contains("Open Link in New Tab") && !out.contains("label=Paste"),
        "{out}"
    );
    let out = t.send("!activate 0 ctx-link-share-2 seat=c:s");
    assert!(
        out.contains("+share share-1 parent=w-1 url=https://b.org/"),
        "{out}"
    );
    let out = t.send("!activate 0 ctx-link-copy-2 seat=compositor:seat !close 0 context-2");
    assert!(
        out.contains("+clipboard copied-") && out.contains("-popup context-2"),
        "{out}"
    );
    assert_eq!(
        t.got("release_held_source_of_navigation")
            .get("navigation_id")
            .text(),
        "n"
    );
    let id = out
        .split("+clipboard ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    assert!(
        t.send(&format!("?paste 4 {id} type=text/plain"))
            .contains("https://b.org/")
    );
    // Someone else has copied something, which a page may then read.
    let out = t.send("+clipboard notes:c seat=compositor:seat types='text/plain,image/png'");
    assert!(out.contains(&format!("-clipboard {id}")));
    let out = t.hear(
        "app_read_clipboard_text",
        record! { request_id: 3u64, type: "Text" },
    );
    let seq = out
        .split("?paste ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    t.send(&format!(".paste {seq} type=text/plain text=Hi"));
    let answer = t.got("answer_clipboard_text");
    assert_eq!(
        (
            answer.get("request_id").id(),
            answer.get("text").text().as_str()
        ),
        (3, "Hi")
    );
}

#[test]
fn passwords_only_go_where_they_belong() {
    let mut t = Test::new();
    t.go("login.bank.org");
    t.hear(
        "view_state_changed",
        says("https://login.bank.org/", "Bank", true, false),
    );
    let answer = |t: &mut Test, out: &str, kind: &str, text: &str| {
        let seq = out
            .split(&format!("?{kind} "))
            .nth(1)
            .expect(out)
            .split(' ')
            .next()
            .unwrap()
            .to_owned();
        t.send(&format!(".{kind} {seq} {text}"))
    };
    let out = t.send("!activate 0 menu-fill-1");
    assert!(out.contains("parent=app:w-1"), "{out}");
    let out = answer(&mut t, &out, "unlock", "vault=v");
    assert!(
        out.contains("text=bank.org") && out.contains("with=password"),
        "{out}"
    );
    t.sent();
    let all = "count=2 ids=\"a\\nb\" titles=\"Bank\\nOther\" usernames=\"ada\\nbob\" urls=\"https://bank.org\\nhttps://bank.org.evil.com\"";
    answer(&mut t, &out, "entries", all);
    assert_eq!(
        t.got("view_commit_text_from_input_method")
            .get("text")
            .text(),
        "ada"
    );
    // The field for the password has the focus now.
    let out = t.hear(
        "view_state_changed",
        says("https://login.bank.org/", "Bank", true, true),
    );
    assert!(out.contains("id=a field=password"), "{out}");
    // But the page is gone when the answer comes.
    t.hear(
        "view_state_changed",
        says("https://evil.com/", "Bank", true, true),
    );
    answer(&mut t, &out, "secret", "text=geheim");
    assert!(
        !t.sent()
            .iter()
            .any(|(n, _)| n == "view_commit_text_from_input_method")
    );
    t.hear(
        "view_state_changed",
        says("https://login.bank.org/", "Bank", true, true),
    );
    let out = t.send("!activate 0 menu-fill-1");
    let out = answer(&mut t, &out, "unlock", "vault=v");
    let out = answer(&mut t, &out, "entries", all);
    answer(&mut t, &out, "secret", "text=geheim");
    assert_eq!(
        t.got("view_commit_text_from_input_method")
            .get("text")
            .text(),
        "geheim"
    );
}

#[test]
fn downloads_are_tasks() {
    let mut t = Test::new();
    let status = |name: &str, done: u64| {
        let state = Value::Choice(name.into(), 0);
        record! { download: record! { id: 3u64, url: "https://a.org/f.zip", destination: "/tmp/f.zip", status: state, downloaded_size: done, total_size: Some(100u64), can_resume: true } }
    };
    assert_eq!(t.hear("download_added", status("InProgress", 0)), "");
    let out = t.hear("download_updated", status("Paused", 10));
    assert!(
        out.contains("+task load-3") && out.contains("done=10 state=paused total=100"),
        "{out}"
    );
    t.sent();
    t.send("!resume 0 load-3");
    assert_eq!(t.got("resume_download").get("id").id(), 3);
    let out = t.hear("download_updated", status("Completed", 100));
    assert!(
        out.contains("-task load-3") && out.contains("Show in Files"),
        "{out}"
    );
    t.send("+opener apps:opener");
    let out = t.send("!activate 0 view-3");
    assert!(
        out.contains("?open ")
            && out.contains("paths=\"/tmp/f.zip\"")
            && out.contains("-notification done-3"),
        "{out}"
    );
    let out = t.hear(
        "app_ask_user_for_download_path",
        record! { request_id: 8u64, file: "/x/a b.pdf" },
    );
    assert!(
        out.contains("+file-dialog save-") && out.contains("name=\"a b.pdf\""),
        "{out}"
    );
    let id = out
        .split("save-")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    t.send(&format!("!select 0 save-{id} paths=/y/b.pdf"));
    assert_eq!(t.got("answer_download_path").get("path").text(), "/y/b.pdf");
}

#[test]
fn the_engine_may_crash_or_not_be_there() {
    let mut t = Test::new();
    t.go("a.org");
    t.hear(
        "view_state_changed",
        says("https://a.org/", "A", false, false),
    );
    t.sent();
    t.browser.lost();
    assert_eq!(t.got("view_load").get("url").text(), "https://a.org/");
    t.browser.lost();
    t.browser.lost();
    assert!((t.take)().contains("crashed several times"));
    t.send("!press 0 do-again-1");
    assert_eq!(t.got("view_load").get("url").text(), "https://a.org/");
    let (out, take) = test_out();
    let mut browser = Browser::new(
        out,
        "app".into(),
        Places::default(),
        Box::new(|_| Err(String::new())),
    );
    browser.places.before = vec![vec![Open {
        url: "https://a.org/".into(),
        title: "A".into(),
        is_pinned: false,
    }]];
    browser.start();
    let n = browser.open_window(false);
    browser.open(n, None, "");
    assert!(take().contains("Install Ladybird to browse the web"));
    let script = hub::COMPONENT.download.as_ref().unwrap();
    browser.installer.way = component::Way::Download(script);
    for command in parse(&format!("!press 0 do-get-component-{n}")).unwrap() {
        browser.command(command);
    }
    assert!(take().contains("+task component-task"));
    browser.component_says(component::News {
        run: 1,
        what: component::What::Ended(Err("No network".into())),
    });
    assert!(take().contains("No network"));
}

/// Two objects with the same ID would replace each other.
#[test]
fn everything_has_its_own_id() {
    let mut t = Test::new();
    t.browser.places.toggle("https://m.org/", "M");
    t.browser.places.visit("https://o.org/", "O", 1);
    let mut kinds = std::collections::HashMap::new();
    let mut check = |out: &str| {
        for line in out.split(['\n', '{', '}']) {
            let mut words = line.trim().split(' ');
            if let (Some(kind), Some(id)) =
                (words.next().and_then(|w| w.strip_prefix('+')), words.next())
            {
                let old = kinds
                    .insert(id.to_owned(), kind.to_owned())
                    .unwrap_or_else(|| kind.to_owned());
                assert_eq!(old, kind, "{id}");
            }
        }
    };
    check(&t.send("!press 0 do-new-tab-1"));
    check(&t.send("!activate 1 menu-history-1 !range 0 past-1 first=0 last=9"));
    check(&t.send("!activate 1 menu-new-window-1"));
    check(&t.go("a.org"));
    check(&t.hear(
        "view_request_prompt",
        record! { view_id: VIEW, message: "x" },
    ));
    let page = |id: u64| record! { view_id: id, state: state("https://a.org/", "A", false, false) };
    for id in 101..106u64 {
        check(&t.hear("view_state_changed", page(id)));
        check(&t.hear(
            "view_link_hover",
            record! { view_id: id, url: "https://b.org/" },
        ));
        let request = record! { is_editable: true, media: Some(record! { is_video: true }) };
        check(&t.hear(
            "view_request_context_menu",
            record! { view_id: id, request: request },
        ));
    }
    check(&t.send("!activate 2 menu-find-1 !input 0 address-1 value=o"));
    assert!(kinds.len() > 150, "{}", kinds.len());
}

#[test]
fn what_is_selected() {
    let mut t = Test::new();
    t.send(
        "+writing-tools a:writing available languages=German +dictionary d:all +speech s:main \
         +dictation l:main",
    );
    t.go("a.org");
    let out = t.hear(
        "view_state_changed",
        says("https://a.org/", "A", true, false),
    );
    for part in [
        "menu-look-up-1 label=\"Look Up Selection\"",
        "menu-write-proofread-1",
        "menu-speak-1 label=\"Start Speaking\" standard=speak",
        "menu-dictate-1",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let request = |is_editable: bool| {
        let request = record! {
            kind: "Page", is_editable: is_editable, selected_text: Some("dogs"),
            widget_position: record! { x: 2, y: 4 },
        };
        record! { view_id: VIEW, request: request }
    };
    let out = t.hear("view_request_context_menu", request(false));
    assert!(
        out.contains("Look Up “dogs”") && out.contains("Search the Web for “dogs”"),
        "{out}"
    );
    let out = t.hear("view_request_context_menu", request(true));
    assert!(out.contains("ctx-write-proofread-2"), "{out}");
    t.sent();
    let out = t.send("!activate 0 menu-write-summarize-1 seat=c:s");
    // The page doesn't hear what for.
    assert!(!out.contains("?write"), "{out}");
    let number = t.got("view_request_selected_text").get("request_id").id();
    let text = Some(b"dogs".to_vec());
    let value = record! { view_id: VIEW, request_id: number, text: text };
    let out = t.hear("view_selected_text", value);
    assert!(
        out.contains("a:writing action=summarize text=dogs seat=c:s can-replace at=app:spot-2"),
        "{out}"
    );

    // Nothing of a password is for anyone.
    let out = t.hear(
        "view_state_changed",
        says("https://a.org/", "A", true, true),
    );
    assert!(!out.contains("+menu-item menu-writing-1"), "{out}");
    let out = t.hear("view_request_context_menu", request(true));
    assert!(
        !out.contains("ctx-writing-2") && !out.contains("ctx-speak-2"),
        "{out}"
    );
    t.sent();
    t.send("!activate 1 menu-write-summarize-1 seat=c:s");
    assert!(t.sent().is_empty());
}

#[test]
fn a_website_becomes_an_app() {
    use byo_web_app::{fetch, manifest, store::Store};
    use byo_webview::url::Url;

    let folder = std::env::temp_dir().join(format!("byo-browser-app-{}", std::process::id()));
    let mut t = Test::new();
    t.browser.store = Store::new(folder.clone());
    t.go("a.org");
    let page = says("https://a.org/", "A", false, false);
    t.hear("view_state_changed", page);
    let out = t.send("!activate 0 menu-install-1");
    assert!(
        out.contains("Checking a.org") && !out.contains("+button add-app-2"),
        "{out}"
    );
    let number = t.browser.tabs[&2].installing.as_ref().unwrap().number;
    let url = Url::parse("https://a.org/").unwrap();
    let text = br#"{"name": "Notes", "start_url": "/"}"#;
    let found = || fetch::Found {
        manifest: manifest::Manifest::parse(text, &url, &url).unwrap(),
        is_app: true,
        icon: None,
    };
    // An answer to an older question
    t.browser.examined(number + 100, Ok(found()));
    assert_eq!((t.take)(), "");
    t.browser.examined(number, Ok(found()));
    let out = (t.take)();
    assert!(
        out.contains("+button add-app-2") && out.contains("default-value=Notes"),
        "{out}"
    );
    t.send("!input 0 app-name-2 value=\"My notes\"");
    let out = t.send("!press 0 add-app-2");
    assert!(
        out.contains("+notification installed-2") && out.contains("-view veil-app-2"),
        "{out}"
    );
    let app = t.browser.store.of(&found().manifest).unwrap();
    assert_eq!(app.name, "My notes");
    // The next time, it is known.
    t.send("!activate 1 menu-install-1");
    let number = t.browser.tabs[&2].installing.as_ref().unwrap().number;
    t.browser.examined(number, Ok(found()));
    let out = (t.take)();
    assert!(
        out.contains("This app is already installed") && out.contains("My notes"),
        "{out}"
    );
    t.send("!keydown 0 install-2 key=Escape");
    assert!(t.browser.tabs[&2].installing.is_none());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_website_can_ask_to_be_installed() {
    use byo_web_app::{fetch, store::Store};
    use byo_webview::bridge::{News, Said, What};
    use byo_webview::url::Url;

    let folder = std::env::temp_dir().join(format!("byo-browser-offer-{}", std::process::id()));
    let mut t = Test::new();
    t.browser.store = Store::new(folder.clone());
    t.go("a.org");
    t.hear(
        "view_state_changed",
        says("https://a.org/x", "A", false, false),
    );
    let install = |port: u64, view: u64, url: &str| {
        News::Said(Said {
            port,
            view,
            url: url.into(),
            what: What::Install,
        })
    };
    let choice = |t: &Test| {
        let mut told = t.told.borrow_mut();
        let told = told
            .drain(..)
            .map(|(port, m)| (port, m["accepted"].as_bool()));
        told.collect::<Vec<_>>()
    };
    let press = "!pointerdown 0 page-2 x=1 y=1 button=0 !pointerup 0 page-2 x=1 y=1 button=0";
    let is_asked = |t: &Test| t.browser.tabs[&2].installing.is_some();

    // Nobody has pressed anything, or somewhere else, or it says that it is another website.
    t.browser.tabs.get_mut(&2).unwrap().touched = None;
    t.browser.script_says(install(1, VIEW, "https://a.org/"));
    assert_eq!(choice(&t), [(1, Some(false))]);
    for (view, url) in [(VIEW + 7, "https://a.org/"), (VIEW, "https://b.org/")] {
        t.send(press);
        t.browser.script_says(install(2, view, url));
        assert_eq!(choice(&t), [(2, Some(false))]);
        assert!(!is_asked(&t));
    }

    t.send(press);
    t.browser.script_says(install(3, VIEW, "https://a.org/"));
    assert!(is_asked(&t) && choice(&t).is_empty());
    // One is enough.
    t.browser.script_says(install(4, VIEW, "https://a.org/"));
    assert_eq!(choice(&t), [(4, Some(false))]);
    t.send("!press 0 no-app-2");
    assert_eq!(choice(&t), [(3, Some(false))]);

    t.send(press);
    t.browser.script_says(install(5, VIEW, "https://a.org/"));
    let number = t.browser.tabs[&2].installing.as_ref().unwrap().number;
    let manifest = fetch::plain(&Url::parse("https://a.org/").unwrap(), "A");
    let found = fetch::Found {
        manifest: manifest.clone(),
        is_app: true,
        icon: None,
    };
    t.browser.examined(number, Ok(found));
    // Someone has clicked at the page twice, and not at what has just appeared there.
    t.send("!press 0 add-app-2");
    assert!(is_asked(&t) && t.browser.store.of(&manifest).is_none());
    let installing = t.browser.tabs.get_mut(&2).unwrap().installing.as_mut();
    installing.unwrap().since = None;
    t.send("!press 1 add-app-2");
    assert_eq!(choice(&t), [(5, Some(true))]);
    assert!(t.browser.store.of(&manifest).is_some());

    // Not in private windows
    t.browser.window(1).unwrap().is_private = true;
    t.send(press);
    t.browser.script_says(install(6, VIEW, "https://a.org/"));
    assert_eq!(choice(&t), [(6, Some(false))]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn sharing() {
    let mut t = Test::new();
    // There is nothing to share yet.
    assert!(!t.send("!activate 0 menu-share-1").contains("+share"));
    t.go("a.org");
    t.hear(
        "view_state_changed",
        says("https://a.org/", "A", false, false),
    );
    let out = t.send("!activate 1 menu-share-1 seat=c:s");
    assert!(
        out.contains("+share share-1 parent=w-1 url=\"https://a.org/\" title=A")
            || out.contains("+share share-1 parent=w-1 url=https://a.org/ title=A"),
        "{out}"
    );
    assert!(t.send("!done 0 share-1").contains("-share share-1"));
    assert!(t.send("!press 0 do-share-1").contains("+share share-1"));
}

/// Three tabs in the window 1, of which the first is 2 and shown. Returns the others.
fn three(t: &mut Test) -> (u64, u64) {
    t.go("a.org");
    let mut open = |url: &str| {
        let url = url.to_owned();
        t.hear("app_open_url_in_new_tab", record! { url: url, activate_tab: Value::Choice("No".into(), 1), source_view_id: Some(VIEW) });
        *t.browser.tabs.keys().max().unwrap()
    };
    // Each is next to the one it comes from.
    let last = open("https://c.org/");
    (open("https://b.org/"), last)
}

#[test]
fn tabs_have_an_order() {
    let mut t = Test::new();
    let (b, c) = three(&mut t);
    let order = |t: &Test| t.browser.at(1).unwrap().tabs.clone();
    assert_eq!(order(&t), [2, b, c]);
    let out = t.send(&format!("!move 0 tab-1-{c} index=0"));
    assert!(
        out.contains(&format!("order=\"tab-1-{c} tab-1-2 tab-1-{b}\"")),
        "{out}"
    );
    // The pinned ones are the first, and stay there.
    let out = t.send(&format!("!pin 0 tab-1-{b} pinned=true"));
    assert!(out.contains(" pinned"), "{out}");
    assert_eq!(order(&t), [b, c, 2]);
    t.send("!move 1 tab-1-2 index=0");
    assert_eq!(order(&t), [b, 2, c]);
    // They aren't closed by accident.
    t.send(&format!("!select 0 tab-1-{b} seat=c:s"));
    t.sent();
    t.send("!activate 0 menu-close-tab-1");
    assert_eq!(t.browser.front(1), Some(2));
    assert!(t.sent().iter().all(|(n, _)| n != "view_request_close"));
    t.send(&format!("!pin 1 tab-1-{b} pinned=false"));
    assert_eq!(order(&t), [b, 2, c]);
    let out = t.send("!change 0 preference-tabs-at-the-side value=true");
    assert!(out.contains("orientation=vertical"), "{out}");
}

#[test]
fn tabs_go_to_other_windows() {
    let mut t = Test::new();
    let (b, c) = three(&mut t);
    t.sent();
    let out = t.send(&format!("!detach 0 tab-1-{b} x=300 y=200 seat=c:s"));
    let n = t.browser.windows.last().unwrap().0;
    assert!(out.contains(" x=200 y=180"), "{out}");
    // What is in it goes there before the place where it was goes.
    let at = |text: &str| {
        out.find(text)
            .unwrap_or_else(|| panic!("no {text} in {out}"))
    };
    assert!(at(&format!("+tab tab-{n}-{b} ")) < at(&format!("-tab tab-1-{b}")));
    assert!(out.contains(&format!("+view hold-{b}")));
    assert!(!out.contains(&format!("+view page-{b}")), "{out}");
    // The page stays as it is.
    let sent = t.sent();
    let names: Vec<&str> = sent.iter().map(|(n, _)| n.as_str()).collect();
    let is_new = |n: &&str| matches!(*n, "destroy_view" | "create_view" | "view_load");
    assert!(!names.iter().any(is_new), "{names:?}");
    assert_eq!(t.browser.front(n), Some(b));

    // The shown one goes there, too, and what the window has only once stays.
    let out = t.send(&format!("!attach 0 tabs-{n} tab=tab-1-2 index=1 seat=c:s"));
    let hold = format!("@view hold-{c} {{");
    assert!(
        out.find(&hold).unwrap() < out.find("-tab tab-1-2").unwrap(),
        "{out}"
    );
    assert_eq!(t.browser.at(n).unwrap().tabs, [b, 2]);
    // Without any, the window goes.
    let out = t.send(&format!("!attach 1 tabs-{n} tab=tab-1-{c} index=2"));
    assert!(
        out.contains("-app-window w-1") && t.browser.windows.len() == 1,
        "{out}"
    );
    assert_eq!(t.browser.at(n).unwrap().tabs, [b, 2, c]);

    // Private windows have nothing to do with it.
    t.send(&format!("!activate 0 menu-private-{n}"));
    let private = t.browser.windows.last().unwrap().0;
    t.send(&format!("!attach 2 tabs-{private} tab=tab-{n}-{b} index=0"));
    assert_eq!(t.browser.at(n).unwrap().tabs.len(), 3);
}

#[test]
fn pages_draw_for_the_overview() {
    let mut t = Test::new();
    three(&mut t);
    t.sent();
    let visible = |t: &Test| {
        let sent = t.sent();
        let all = sent
            .iter()
            .filter(|(n, _)| n == "view_set_system_visibility_state");
        all.filter(|(_, v)| v.get("visibility_state").text() == "visible")
            .count()
    };
    t.send("!overview 0 tabs-1 open seat=c:s");
    assert_eq!(visible(&t), 3);
    t.send("!overview 1 tabs-1 seat=c:s");
    assert_eq!(visible(&t), 1);
    // Something that has to be seen closes it.
    t.send("!overview 2 tabs-1 open");
    t.sent();
    let out = t.send("!press 0 do-new-tab-1");
    assert!(out.contains(".overview tabs-1"), "{out}");
}

#[test]
fn settings() {
    let mut t = Test::new();
    let out = t.send("!activate 0 menu-settings-1 seat=c:s");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(!out.contains("sheet"), "{out}");
    t.sent();
    let out = t.send("!change 0 preference-in-scripts checked=false");
    assert!(out.contains(".set preference-scripts value=false"), "{out}");
    assert!(!t.browser.has_scripts);
    t.got("set_scripting_enabled");
    let out = t.send("!change 1 preference-in-block-pop-ups checked=false");
    assert!(
        out.contains(".set preference-block-pop-ups value=false"),
        "{out}"
    );

    t.send("!change 1 preference-in-start value=page");
    t.send("!change 2 preference-in-start-page value=example.org");
    t.sent();
    t.send("!activate 2 menu-private-1");
    assert!(t.sent().iter().all(|(n, _)| n != "view_load"));
    t.send("!activate 3 menu-new-window-1");
    assert_eq!(t.got("view_load").get("url").text(), "https://example.org");
}

#[test]
fn what_was_open_last() {
    let mut t = Test::new();
    t.send("!change 0 preference-start value=before");
    t.browser.places.before = vec![vec![Open {
        url: "https://a.org/".into(),
        title: "A".into(),
        is_pinned: false,
    }]];
    t.browser.open_first(false);
    let (_, window) = t.browser.windows.last().unwrap();
    assert_eq!(window.tabs.len(), 1);
    assert_eq!(t.browser.tabs[&window.tabs[0]].url, "https://a.org/");
}

#[test]
fn pages_look_like_the_desktop_except_private_ones() {
    let mut t = Test::new();
    t.go("example.org");
    t.browser.tick();
    t.sent();
    t.send(
        "+theme compositor:theme-light fg=\"#111111\" control=\"#dddddd\" accent=\"#ff0000\" \
                 +theme compositor:theme-dark fg=\"#eeeeee\" control=\"#444444\" accent=\"#ff0000\"",
    );
    t.browser.tick();
    let sent = t.sent();
    let of = |name: &str| sent.iter().find(|(n, _)| n == name).unwrap().1.clone();
    assert!(
        of("style.css")
            .text()
            .contains("light-dark(#dddddd,#444444)")
    );
    // It goes to the page that isn't private.
    let signal = of("extension_command_activated");
    assert_eq!(signal.get("view_id").id(), VIEW);
    assert_eq!(signal.get("shortcut").text(), extension::SIGNAL);
}

#[test]
fn private_pages_are_never_told_of_the_theme() {
    let mut t = Test::new();
    let n = t.browser.open_window(true);
    t.browser.open(n, Some("https://example.org"), "");
    t.send(&format!("!resize 0 stage-{n} width=800 height=600 scale=2"));
    assert!(t.sent().iter().any(|(name, _)| name == "create_view"));
    t.send("+theme compositor:theme-light fg=\"#111111\"");
    t.browser.tick();
    // The only page that there is
    let sent = t.sent();
    let is_told = |(name, _): &(String, Value)| name == "extension_command_activated";
    assert!(!sent.iter().any(is_told));
}

#[test]
fn on_a_phone() {
    let mut t = Test::new();
    let out = t.send("!configure 0 w-1 width=390 height=844 mode=maximized device=phone");
    assert!(out.contains("-toolbar-item where-to-1"), "{out}");
    assert!(out.contains("+view foot-1"), "{out}");
    assert!(out.contains("+button do-all-tabs-1"), "{out}");
    // The keyboard isn't there until someone wants to type.
    assert!(out.contains(".blur address-1"), "{out}");
    t.go("example.org");
    t.hear(
        "view_state_changed",
        says("https://example.org/", "E", false, false),
    );
    t.sent();
    // It gets smaller while someone reads, and comes back.
    let out = t.send("!scroll 0 page-2 delta-x=0 delta-y=-50 phase=move x=5 y=5");
    assert!(out.contains("@view foot-top-1 class=hidden"), "{out}");
    let out = t.send("!pointerdown 0 foot-small-1");
    assert!(out.contains("@view foot-small-1 class=hidden"), "{out}");
    // What is typed has its suggestions above it.
    let out = t.send("!input 2 address-1 value=rust");
    assert!(out.contains("@view foot-over-1"), "{out}");
    // It is an ordinary window again.
    let out = t.send("!configure 1 w-1 width=900 height=600 mode=floating");
    assert!(out.contains("-view foot-1"), "{out}");
    assert!(out.contains("+toolbar-item where-to-1"), "{out}");
}

/// The page draws, which is 4 × 4 pixels in the tests.
fn paint(t: &mut Test, bitmap: i32) -> String {
    let file = Value::File(std::sync::Arc::new(platform::memory(&[200; 64]).unwrap()));
    let size = record! { width: 4, height: 4 };
    let data = record! { file: file, size: size.clone(), format: 1u32, alpha_type: 0u32 };
    let store = record! { data: Some(data) };
    t.hear(
        "view_install_backing_stores",
        record! { view_id: VIEW, page_id: 1u64, bitmap_ids: vec![Value::from(bitmap)], backing_stores: vec![store] },
    );
    t.hear(
        "view_present_backing_store",
        record! { view_id: VIEW, page_id: 1u64, bitmap_id: bitmap, size: size, device_pixel_ratio: 1.0 },
    );
    t.hear(
        "view_accept_presented_backing_store",
        record! { view_id: VIEW, damage_rect: record! { x: 0, y: 0, width: 4, height: 4 } },
    )
}

fn finds(url: &str, can_back: bool, can_forward: bool) -> Value {
    let state = record! { displayed_url: url, title: "T", zoom_level: 1.0, can_navigate_back: can_back, can_navigate_forward: can_forward };
    record! { view_id: VIEW, state: state }
}

/// The answer to the last step that a page got
fn nothing_to_scroll(t: &mut Test) -> String {
    let id = t.got("view_enqueue_mouse_event").get("input_id").id();
    t.hear(
        "view_finish_handling_mouse_event",
        record! { view_id: VIEW, input_id: id, result: Value::Choice("NothingToScroll".into(), 4) },
    )
}

/// Two pages, of which the second is shown
fn two_pages() -> Test {
    let mut t = Test::new();
    t.go("a.org");
    t.step.set(Some(0));
    paint(&mut t, 1);
    t.hear("view_state_changed", finds("https://a.org/", false, false));
    t.step.set(Some(1));
    t.hear(
        "view_top_level_navigation_commit",
        record! { view_id: VIEW, commits_load: true },
    );
    paint(&mut t, 2);
    t.hear("view_state_changed", finds("https://b.org/", true, false));
    t.sent();
    t
}

fn traverses(t: &Test) -> Vec<f64> {
    let sent = t.sent();
    let all = sent.iter();
    all.filter(|(n, _)| n == "view_traverse_the_history_by_delta")
        .map(|(_, v)| v.get("delta").number())
        .collect()
}

#[test]
fn two_fingers_go_back() {
    let mut t = two_pages();
    // It isn't clear yet where they go.
    let out = t.send("!scroll 0 page-2 delta-x=2 delta-y=0 phase=move x=50 y=90");
    assert!(!out.contains("swipe") && t.sent().is_empty());
    t.send("!scroll 1 page-2 delta-x=6 delta-y=1 phase=move x=50 y=90");
    let sent = t.sent();
    let event = sent.last().unwrap().1.get("event").clone();
    assert_eq!(event.get("wheel_delta_x").number(), -8.0);
    assert_eq!(event.get("scroll_gesture_phase").text(), "Ongoing");
    // The page may need a moment for the answer.
    t.send("!scroll 2 page-2 delta-x=100 delta-y=0 phase=move x=50 y=90");
    t.sent();
    // That is the answer to something else.
    let id = sent.last().unwrap().1.get("input_id").id();
    let answer = |id: u64| record! { view_id: VIEW, input_id: id, result: Value::Choice("NothingToScroll".into(), 4) };
    assert_eq!(
        t.hear("view_finish_handling_mouse_event", answer(id + 1)),
        ""
    );
    let out = t.hear("view_finish_handling_mouse_event", answer(id));
    assert!(
        out.contains("+buffer swipe-pixels-2") && out.contains("$buf(swipe-pixels-2)"),
        "{out}"
    );
    // The page is above the other one, and has moved by 100 of 800.
    assert!(out.contains("translate-x-[12.50%]"), "{out}");
    assert!(
        out.find("+view swipe-other-2").unwrap() < out.find("@view picture-2").unwrap(),
        "{out}"
    );
    // The engine has nothing to do with it any more.
    let end = t.got("view_enqueue_mouse_event");
    assert_eq!(end.get("event").get("scroll_gesture_phase").text(), "Ended");
    t.send("!scroll 3 page-2 delta-x=200 delta-y=0 phase=move x=50 y=90");
    assert!(t.sent().is_empty());
    let out = t.send("!scroll 4 page-2 delta-x=0 delta-y=0 phase=end x=50 y=90");
    assert!(out.contains("translate-x-[100.00%]"), "{out}");
    assert_eq!(traverses(&t), [-1.0]);
    t.send("!scroll 5 page-2 delta-x=9 delta-y=0 phase=momentum x=50 y=90");
    assert!(t.sent().is_empty());

    // The other page is there, but one still sees how the old one moves away.
    t.step.set(Some(0));
    t.hear(
        "view_top_level_navigation_commit",
        record! { view_id: VIEW, commits_load: true },
    );
    let out = paint(&mut t, 3);
    assert!(!out.contains("pixels-2"), "{out}");
    let later = Instant::now() + Duration::from_secs(1);
    t.browser.go_on_swiping(later);
    let out = (t.take)();
    assert!(
        out.contains("@buffer pixels-2") && out.contains("-view swipe-other-2"),
        "{out}"
    );
    assert!(out.contains("-buffer swipe-pixels-2") && out.contains("~transition"));
}

#[test]
fn what_scrolls_to_the_side_comes_first() {
    let mut t = two_pages();
    t.send("!scroll 0 page-2 delta-x=9 delta-y=0 phase=move x=50 y=90");
    let id = t.got("view_enqueue_mouse_event").get("input_id").id();
    let out = t.hear(
        "view_finish_handling_mouse_event",
        record! { view_id: VIEW, input_id: id, result: Value::Choice("Handled".into(), 1) },
    );
    assert!(!out.contains("swipe"), "{out}");
    let out = t.send("!scroll 1 page-2 delta-x=300 delta-y=0 phase=move x=50 y=90");
    assert!(!out.contains("swipe"), "{out}");
    t.got("view_enqueue_mouse_event");
    t.send("!scroll 2 page-2 delta-x=0 delta-y=0 phase=end x=50 y=90");
    assert!(traverses(&t).is_empty());
}

#[test]
fn nowhere_to_go() {
    let mut t = two_pages();
    t.send("!scroll 0 page-2 delta-x=-300 delta-y=0 phase=move x=50 y=90");
    let out = nothing_to_scroll(&mut t);
    // It gives way a bit.
    assert!(
        out.contains("@view picture-2") && !out.contains("swipe-other"),
        "{out}"
    );
    let out = t.send("!scroll 1 page-2 delta-x=0 delta-y=0 phase=end x=50 y=90");
    assert!(out.contains("translate-x-[0.0]"), "{out}");
    assert!(traverses(&t).is_empty());
}

#[test]
fn an_arrow_instead_of_the_page() {
    let mut t = two_pages();
    t.send("!change 0 preference-in-swipe value=arrow");
    t.sent();
    t.send("!scroll 0 page-2 delta-x=60 delta-y=0 phase=move x=50 y=90");
    let out = nothing_to_scroll(&mut t);
    assert!(
        out.contains("+view swipe-arrow-2") && out.contains("bg-raised"),
        "{out}"
    );
    let out = t.send("!scroll 1 page-2 delta-x=150 delta-y=0 phase=move x=50 y=90");
    assert!(
        out.contains("bg-accent") && !out.contains("picture-2"),
        "{out}"
    );
    t.sent();
    t.send("!scroll 2 page-2 delta-x=0 delta-y=0 phase=end x=50 y=90");
    assert_eq!(traverses(&t), [-1.0]);
    t.browser
        .go_on_swiping(Instant::now() + Duration::from_secs(1));
    assert!((t.take)().contains("-view swipe-arrow-2"));
}

#[test]
fn a_page_that_asks_first_comes_back() {
    let mut t = two_pages();
    t.send("!scroll 0 page-2 delta-x=400 delta-y=0 phase=move x=50 y=90");
    nothing_to_scroll(&mut t);
    t.send("!scroll 1 page-2 delta-x=0 delta-y=0 phase=end x=50 y=90");
    assert_eq!(traverses(&t), [-1.0]);
    let out = t.hear(
        "view_request_before_unload",
        record! { view_id: VIEW, answer_id: 5u64 },
    );
    assert!(
        out.contains("translate-x-[0.00%]") && out.contains("Leave this page?"),
        "{out}"
    );
}

#[test]
fn fingers_at_the_edges_of_a_phone() {
    let mut t = two_pages();
    let out = t.send("!configure 0 w-1 width=390 height=844 mode=maximized device=phone");
    assert!(
        out.contains("+view edge-1") && !out.contains("+view edge-end-1"),
        "{out}"
    );
    t.sent();
    // Elsewhere, a finger is for the page.
    t.send("!scroll 0 page-2 delta-x=300 delta-y=0 phase=move x=50 y=90 pointer-type=touch");
    let event = t.got("view_enqueue_mouse_event");
    let out = t.hear(
        "view_finish_handling_mouse_event",
        record! { view_id: VIEW, input_id: event.get("input_id").id(), result: Value::Choice("NothingToScroll".into(), 4) },
    );
    assert!(!out.contains("swipe"), "{out}");
    let out = t.send("!pointerdown 0 edge-1 x=5 y=100 button=0");
    assert!(out.contains("capture"), "{out}");
    let out = t.send("!pointermove 0 edge-1 x=305 y=110");
    assert!(out.contains("+view swipe-other-2"), "{out}");
    t.sent();
    t.send("!pointerup 0 edge-1 x=505 y=110 button=0");
    assert_eq!(traverses(&t), [-1.0]);
    // One that was only put there presses what is below.
    t.hear("view_state_changed", finds("https://a.org/", false, true));
    t.sent();
    t.send("!pointerdown 1 edge-end-1 x=4 y=100 button=0 seat=c:s");
    t.send("!pointerup 1 edge-end-1 x=4 y=100 button=0 seat=c:s");
    let event = t.got("view_enqueue_mouse_event");
    // 800 - 24 + 4, with 2 pixels for each
    assert_eq!(event.get("event").get("position").get("x").number(), 1560.0);
}

#[test]
fn pages_on_a_phone_hear_of_a_press_once_it_is_over() {
    let mut t = Test::new();
    t.go("example.org");
    t.send("!configure 0 w-1 width=390 height=844 mode=maximized device=phone");
    t.sent();
    let is_mouse = |(name, _): &(String, Value)| name == "view_enqueue_mouse_event";
    let out = t.send("!pointerdown 0 page-2 x=5 y=5 button=0 seat=c:s");
    assert!(!out.contains("capture"), "{out}");
    t.send("!pointercancel 0 page-2 x=5 y=5");
    assert!(!t.sent().iter().any(is_mouse));
    t.send("!pointerdown 1 page-2 x=5 y=5 button=0 seat=c:s");
    t.send("!pointerup 0 page-2 x=6 y=5 button=0 seat=c:s");
    assert_eq!(t.sent().iter().filter(|s| is_mouse(s)).count(), 2);
}

#[test]
fn a_finger_that_is_away_clicks_nothing() {
    let mut t = Test::new();
    t.go("example.org");
    t.sent();
    t.send("!pointercancel 0 page-2 x=5 y=5 button=0");
    let event = t.got("view_enqueue_mouse_event");
    assert_eq!(event.get("event").get("type").text(), "MouseUp");
}
