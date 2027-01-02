//! The tools from a socket to what goes out, with an engine and a main loop as in the program

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;

use byo_acp::news::Wish;
use byo_acp::tools::{Servers, TOKEN};
use byo_kit::out::{test_out, val};
use serde_json::json;

use super::*;

const SCREEN: &str = "+screen c:one name=One x=0 y=0 width=1000 height=800 scale=2 main \
    +application apps:notes name=Notes app-id=org.x.Notes running \
    +application apps:keys name=Passwords app-id=org.byo.Passwords running \
    +window-info windows:i1 window=app-notes:w view=f1 title=Shopping app-id=org.x.Notes order=2 mode=floating space=1 \
    +window-info windows:i2 window=app-byo-keyring:w view=f2 title=Secret app-id=org.byo.Passwords order=3 mode=floating space=1 \
    +window-info windows:i3 window=files:d view=f3 title=Save parent=app-notes:w order=4";
const SHOWN: &str = "+view windows:f1 { +view app-notes:root { \
    +view controls:b role=button events=\"pointerdown,click\" { +text controls:bt content=\"Save\u{202e} now\" } \
    +view controls:s role=switch aria-label=Wi-Fi aria-checked=true \
    +view app-notes:away class=\"p-2 hidden\" { +text app-notes:x content=Gone } \
    +view text:pw input-purpose=password role=textbox aria-label=PIN { +text text:pwt content=1234 } \
    +text app-notes:t content=Milk } } \
    +view popups:p1 for=\"app-notes:w\" +view popups:p1-l0 for=\"app-notes:w\" { +view popups:i role=menuitem { +text popups:it content=Paste } } \
    +view popups:p2 for=\"app-byo-keyring:w\"";

const PAGE: &str = r#"[{"id":5,"level":0,"role":"heading","name":"News\n[e1]"},
    {"id":7,"level":1,"role":"link","name":"More","url":"https://a.org/","state":"focused"}]"#;

struct Test {
    engine: Engine,
    tools: Tools,
    doing: Receiver<Doing>,
    take: Box<dyn Fn() -> String>,
    folder: PathBuf,
    socket: PathBuf,
    main: ToMain,
    /// All that has gone out
    log: String,
}

impl Test {
    fn new(name: &str) -> Self {
        let (out, take) = test_out();
        let folder = host::place(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (sender, doing) = mpsc::channel();
        let sender = Mutex::new(sender);
        let main: ToMain = Arc::new(move |d| sender.lock().unwrap().send(d).is_ok());
        let mut engine = Engine::new(out.clone(), Arc::new(|_| true), folder.clone(), false);
        let socket = folder.join("socket");
        engine.set_servers(Some(Servers {
            program: "/bin/x".into(),
            words: vec![],
            socket: socket.clone(),
            names: vec!["byo-computer"],
        }));
        let tools = Tools::new(out, main.clone());
        Self {
            engine,
            tools,
            doing,
            take: Box::new(take),
            folder,
            socket,
            main,
            log: String::new(),
        }
    }

    /// A session whose agent does something
    fn session(&mut self, key: u64) -> String {
        self.engine.work_for_tests(key)
    }

    fn apply(&mut self, text: &str) {
        self.tools.observed(&byo::parser::parse(text).unwrap());
    }

    /// Do what the main loop does for a while, and answer requests, until `is_done`.
    fn run(&mut self, mut is_done: impl FnMut(&mut Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !is_done(self) {
            assert!(Instant::now() < end, "it takes too long:\n{}", self.log);
            if let Ok(doing) = self.doing.recv_timeout(Duration::from_millis(5)) {
                doing(&mut self.engine, &mut self.tools);
            }
            self.tools.tick(&mut self.engine);
            let new = (self.take)();
            self.log += &new;
            for part in new.split("\u{1b}_B").skip(1) {
                let part = part.split("\u{1b}\\").next().unwrap_or_default();
                for command in byo::parser::parse(part).unwrap() {
                    self.answer(command);
                }
            }
        }
    }

    fn answer(&mut self, command: Command) {
        match command {
            Command::Pragma(byo::protocol::PragmaKind::Observe(types)) => {
                let has = |name: &str| types.iter().any(|t| &**t == name);
                if has("window-info") {
                    self.apply(SCREEN);
                }
                if has("view") {
                    self.apply(SHOWN);
                }
            }
            Command::Request {
                kind, seq, props, ..
            } => {
                let text = |t: &str| val("own", t);
                let answer = match kind.as_str() {
                    "measure" => ["x", "y", "width", "height"].map(|n| val(n, "40")).to_vec(),
                    "read" => vec![text("size = 64\n"), val("base", "size = 48\nwheel = 3\n")],
                    "page-contents" if get(&props, "node") == Some("7") => {
                        let y = if props.iter().any(|p| p.key() == "reveal") {
                            "5"
                        } else {
                            "500"
                        };
                        vec![
                            val("x", "10"),
                            val("y", y),
                            val("width", "20"),
                            val("height", "20"),
                        ]
                    }
                    "page-contents" => vec![val("nodes", PAGE)],
                    "typed" => Vec::new(),
                    "edit" if get(&props, "domain") == Some("dock") => Vec::new(),
                    _ => vec![val("error", "unhandled")],
                };
                assert!(self.tools.answered(seq, &answer));
            }
            _ => {}
        }
    }

    /// Use a tool, and have someone answer each question with this button.
    fn call(
        &mut self,
        key: u64,
        tool: &str,
        input: Value,
        choice: usize,
    ) -> Result<String, String> {
        let (tell, hear) = mpsc::channel();
        self.tools
            .call(key, tool.into(), input, move |o| drop(tell.send(o)));
        let mut result = None;
        self.run(|t| {
            let asks: Vec<u64> = t.engine.asks_for_tests();
            asks.into_iter()
                .for_each(|ask| t.engine.wish(Wish::Answer(ask, choice, vec![])));
            result = hear.try_recv().ok();
            result.is_some()
        });
        result.unwrap().map(|all| {
            let texts = all.into_iter().map(|c| match c {
                byo_acp::mcp::Content::Text(text) => text,
                byo_acp::mcp::Content::Picture(..) => "a picture".into(),
            });
            texts.collect::<Vec<_>>().join("\n")
        })
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn app(name: &str, level: &str) -> Value {
    json!({"app": name, "level": level, "reason": "To look"})
}

#[test]
fn only_what_is_allowed() {
    let mut t = Test::new("allowed");
    t.session(1);
    let apps = t.call(1, "list_apps", json!({}), 2).unwrap();
    assert!(
        apps.contains("Notes (org.x.Notes), running") && !apps.contains("Passwords"),
        "{apps}"
    );
    for tool in ["screenshot", "read_ui"] {
        assert!(
            t.call(1, tool, json!({}), 0)
                .unwrap_err()
                .contains("request_access")
        );
    }
    assert!(t.call(1, "click", json!({"x": 1, "y": 1}), 0).is_err());
    let no = t.call(1, "request_access", app("Notes", "see"), 2);
    assert!(no.unwrap_err().contains("said no"));
    assert!(
        t.call(1, "request_access", app("Passwords", "see"), 0)
            .unwrap_err()
            .contains("no such app")
    );

    let yes = t.call(1, "request_access", app("notes", "see"), 0).unwrap();
    // A dialog of the app is one of its windows.
    assert!(
        yes.contains("app-notes:w: “Shopping”") && yes.contains("files:d: “Save”"),
        "{yes}"
    );
    assert!(!yes.contains("Secret"));
    let ui = t
        .call(1, "read_ui", json!({"window": "app-notes:w"}), 2)
        .unwrap();
    assert!(ui.contains("button “Save now” [e1]"), "{ui}");
    assert!(
        ui.contains("switch “Wi-Fi” checked=true") && ui.contains("menuitem “Paste”"),
        "{ui}"
    );
    assert!(ui.contains("text “Milk”"), "{ui}");
    assert!(!ui.contains("Gone") && !ui.contains("1234"), "{ui}");
    let secret = t.call(1, "read_ui", json!({"window": "app-byo-keyring:w"}), 0);
    assert!(secret.is_err());

    // Seeing isn't using.
    let click = t.call(1, "click", json!({"ref": "e1"}), 0);
    assert!(click.unwrap_err().contains("request_access"));
    t.call(1, "request_access", app("org.x.Notes", "control"), 0)
        .unwrap();
    t.log.clear();
    t.call(1, "click", json!({"ref": "e1", "modifiers": "Shift"}), 0)
        .unwrap();
    let log = t.log.clone();
    assert!(
        log.contains("+keyboard t1-keys seat=t1-seat remote within="),
        "{log}"
    );
    let within = log
        .split("within=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert!(
        within.contains("windows:f1") && within.contains("windows:f3"),
        "{within}"
    );
    assert!(
        within.contains("popups:p1 ") && !within.contains("f2") && !within.contains("p2"),
        "{within}"
    );
    assert!(log.contains("without=\"popups:p2 windows:f2\""), "{log}");
    assert!(log.contains(".point t1-pointer x=60.00 y=60.00"), "{log}");
    // The one with passwords was in front of it.
    assert!(log.contains(".activate app-notes:w"), "{log}");
    let order = [
        "key=Shift",
        ".press t1-pointer button=left",
        ".release t1-pointer",
        ".keyup t1-keys",
    ];
    let at: Vec<usize> = order
        .iter()
        .map(|o| log.find(o).unwrap_or_else(|| panic!("{o}: {log}")))
        .collect();
    assert!(at.is_sorted(), "{log}");

    // What is taken away can't be used any more, and the pointer is gone.
    let grants: Vec<Access> = t.engine.grants(1).cloned().collect();
    grants
        .into_iter()
        .for_each(|g| t.engine.wish(Wish::Revoke(1, g)));
    assert!(t.call(1, "read_ui", json!({}), 2).is_err());
    assert!(t.log.contains("-pointer t1-pointer"));
    t.run(|t| t.log.contains("#unobserve"));
}

#[test]
fn what_is_on_websites() {
    let mut t = Test::new("websites");
    t.session(1);
    t.call(1, "request_access", app("notes", "control"), 0)
        .unwrap();
    t.apply("@view app-notes:root { +view app-notes:page page-contents +text app-notes:after content=After }");
    let ui = t
        .call(1, "read_ui", json!({"window": "app-notes:w"}), 2)
        .unwrap();
    assert!(
        ui.contains("link “More” to “https://a.org/” (focused) ["),
        "{ui}"
    );
    // Nothing there can look like a line of ours.
    assert!(!ui.contains("\n[e1]"), "{ui}");
    let at = |part: &str| ui.find(part).unwrap_or_else(|| panic!("no {part} in {ui}"));
    assert!(at("Milk") < at("heading") && at("heading") < at("link") && at("link") < at("After"));
    let name = ui.split("(focused) [").nth(1).unwrap().split(']').next();
    t.log.clear();
    t.call(1, "click", json!({"ref": name}), 0).unwrap();
    // The page has scrolled to it.
    assert!(
        t.log.contains("?page-contents") && t.log.contains("reveal"),
        "{}",
        t.log
    );
    assert!(
        t.log.contains(".point t1-pointer x=60.00 y=55.00"),
        "{}",
        t.log
    );
}

#[test]
fn the_whole_desktop() {
    let mut t = Test::new("desktop");
    t.session(1);
    let all = json!({"whole_desktop": true, "level": "control", "reason": ""});
    t.call(1, "request_access", all, 0).unwrap();
    // Still not that one
    assert!(
        t.call(1, "read_ui", json!({"window": "app-byo-keyring:w"}), 0)
            .is_err()
    );
    let shot = t.call(1, "screenshot", json!({}), 0);
    assert!(shot.unwrap_err().contains("unhandled"));
    assert!(
        t.log.contains("?screenshot")
            && t.log
                .contains("t1-eye pointer without=\"popups:p2 windows:f2\""),
        "{}",
        t.log
    );
    // A window could have something in it that belongs to a secret one.
    t.log.clear();
    let shot = json!({"window": "app-notes:w"});
    assert!(t.call(1, "screenshot", shot, 0).is_err());
    assert!(
        t.log
            .contains("windows:f1 alone bare without=\"popups:p2 windows:f2\""),
        "{}",
        t.log
    );
    t.call(1, "press_keys", json!({"keys": "Ctrl+S"}), 0)
        .unwrap();
    assert!(t.log.contains("key=s code=KeyS mod-ctrl"), "{}", t.log);
    assert!(!t.log.contains("within="));
    t.engine.wish(Wish::Stop(1));
    t.run(|t| t.log.contains("-keyboard t1-keys"));
    assert!(
        t.call(1, "press_keys", json!({"keys": "a"}), 0)
            .unwrap_err()
            .contains("End your turn")
    );
}

#[test]
fn drawings_never_cover_questions() {
    let mut t = Test::new("questions");
    t.session(1);
    let line = json!({"shape": "line", "x": 1, "y": 1, "to_x": 50, "to_y": 50});
    t.call(1, "draw", json!({"shapes": [line]}), 0).unwrap();
    // They stay when the agent is done, and so does knowing about questions.
    t.engine.wish(Wish::Stop(1));
    t.log.clear();
    t.apply("+window-info windows:i9 window=disks:ask view=f9 only-people order=9");
    t.run(|t| t.log.contains("@view t1-d1 hidden"));
    t.apply("-window-info windows:i9");
    t.run(|t| t.log.contains("@view t1-d1 ~hidden"));
}

#[test]
fn black_is_explained() {
    let picture = |black: usize| byo_kit::icons::Picture {
        width: 10,
        height: 10,
        rgba: [[0, 0, 0, 255].repeat(black), [9; 4].repeat(100 - black)].concat(),
    };
    assert!(super::see::hint(&picture(60), true).contains("may not see"));
    assert_eq!(super::see::hint(&picture(60), false), "");
    assert_eq!(super::see::hint(&picture(0), true), "");
}

#[test]
fn settings_go_back() {
    let mut t = Test::new("settings");
    t.session(1);
    let change = |domain: &str| json!({"domain": domain, "key": "size", "value": 32});
    assert!(
        t.call(1, "change_setting", change("agents"), 0)
            .unwrap_err()
            .contains("Only the user")
    );
    assert!(
        t.call(1, "change_setting", change("dock"), 2)
            .unwrap_err()
            .contains("said no")
    );
    assert!(!t.log.contains("?edit"));
    let done = t.call(1, "change_setting", change("dock"), 0).unwrap();
    assert!(done.contains("size is 32 now"), "{done}");
    assert!(t.log.contains("domain=dock key=size value=32"), "{}", t.log);
    // What is there isn't what it was set to.
    assert!(
        t.call(1, "undo", json!({}), 0)
            .unwrap_err()
            .contains("changed again")
    );
    let list = t.call(1, "list_changes", json!({}), 0).unwrap();
    assert!(list.contains("size") && !list.contains("undone)"), "{list}");
}

#[test]
fn windows_go_back() {
    let mut t = Test::new("windows");
    t.session(1);
    // Then what is open stays known.
    let list = t.call(1, "list_windows", json!({}), 0).unwrap();
    assert!(
        list.contains("Shopping") && !list.contains("Secret") && list.contains("screen c:one"),
        "{list}"
    );
    let max = json!({"window": "app-notes:w", "action": "maximize", "reason": "More space"});
    t.call(1, "arrange_window", max.clone(), 0).unwrap();
    assert!(t.log.contains(".maximize app-notes:w"));
    t.apply("@window-info windows:i1 mode=maximized");
    let change = t.engine.changes(1)[0].id;
    // Someone does it in the app, also if the agent does nothing any more.
    t.engine.wish(Wish::Stop(1));
    t.engine.wish(Wish::Undo(1, change));
    t.run(|t| t.engine.changes(1)[0].is_undone);
    assert!(t.log.contains(".unmaximize app-notes:w"), "{}", t.log);
    let secret = json!({"window": "app-byo-keyring:w", "action": "close"});
    assert!(t.call(1, "arrange_window", secret, 0).is_err());
}

#[test]
fn over_a_socket() {
    let mut t = Test::new("socket");
    let token = t.session(1);
    host::serve(&t.socket, t.main.clone()).unwrap();
    let talk = |token: &str| {
        let mut stream = UnixStream::connect(&t.socket).unwrap();
        writeln!(
            stream,
            "{}",
            json!({"token": token, "server": "byo-computer"})
        )
        .unwrap();
        (stream.try_clone().unwrap(), BufReader::new(stream))
    };
    let (_, mut wrong) = talk("guessed");
    let (mut to, mut from) = talk(&token);
    let (tell, hear) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        // Nothing comes for those who don't know the secret.
        assert_eq!(wrong.read_line(&mut line).unwrap_or(0), 0);
        let mut ask = |text: &str| {
            writeln!(to, "{text}").unwrap();
            let mut line = String::new();
            from.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        };
        let hello = ask(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}"#);
        let call = ask(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}"#,
        );
        tell.send((hello, call)).unwrap();
    });
    let mut got = None;
    t.run(|_| {
        got = hear.try_recv().ok();
        got.is_some()
    });
    let (hello, call) = got.unwrap();
    assert_eq!(hello["result"]["serverInfo"]["name"], "byo-computer");
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Notes"), "{call}");
    // It is gone with the session.
    assert!(t.engine.session_of(&token).is_some());
    t.engine.wish(Wish::Forget(1));
    assert!(t.engine.session_of(&token).is_none());
    assert!(TOKEN.starts_with("BYO_"));
}
