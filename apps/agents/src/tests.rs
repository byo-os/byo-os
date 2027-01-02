use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_acp::engine::{Engine, Tell};
use byo_acp::paths::testing::Folder;
use byo_kit::out::test_out;

use super::*;

/// It tells this program that it is the agent. The value is what it should do.
const FAKE: &str = "BYO_AGENTS_FAKE";

/// An agent for the tests: this program, started again with only this test.
#[test]
fn fake_agent() {
    let Ok(way) = std::env::var(FAKE) else {
        return;
    };
    fake::run(&way);
    std::process::exit(0);
}

mod fake {
    use std::io::{BufRead, Write};
    use std::sync::OnceLock;

    use serde_json::{Value, json};

    /// What the first MCP server that it was given is called
    static SERVER: OnceLock<String> = OnceLock::new();

    /// `print!` would be caught by the tests.
    fn write(value: &Value) {
        let mut out = std::io::stdout();
        writeln!(out, "{value}").unwrap();
        out.flush().unwrap();
    }

    fn answer(id: &Value, result: Value) {
        write(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn update(update: Value) {
        update_of("s1", update);
    }

    fn update_of(session: &str, update: Value) {
        let params = json!({"sessionId": session, "update": update});
        write(&json!({"jsonrpc": "2.0", "method": "session/update", "params": params}));
    }

    fn say(text: &str) {
        let content = json!({"type": "text", "text": text});
        update(json!({"sessionUpdate": "agent_message_chunk", "content": content}));
    }

    /// Ask for something, and wait for the answer.
    fn ask(lines: &mut impl Iterator<Item = Value>, method: &str, mut params: Value) -> Value {
        params["sessionId"] = json!("s1");
        write(&json!({"jsonrpc": "2.0", "id": method, "method": method, "params": params}));
        lines.find(|v| v["id"] == method).unwrap()
    }

    fn prompt(text: &str, id: &Value, lines: &mut impl Iterator<Item = Value>) {
        match text.split_once(' ').unwrap_or((text, "")) {
            ("hello", _) => {
                say("Hello, **wo");
                say("rld**");
            }
            ("die", _) => {
                say("Half a sen");
                eprintln!("out of memory");
                std::process::exit(3);
            }
            ("fail", _) => {
                let error = json!({"code": -32603, "message": "The network is down"});
                return write(&json!({"jsonrpc": "2.0", "id": id, "error": error}));
            }
            ("wait" | "plan", _) => {
                if text == "plan" {
                    let step = |text: &str, status: &str| json!({"content": text, "priority": "medium", "status": status});
                    let entries = [step("Read", "completed"), step("Fix", "in_progress")];
                    update(json!({"sessionUpdate": "plan", "entries": entries}));
                }
                say("Thinking");
                lines.find(|v| v["method"] == "session/cancel").unwrap();
                return answer(id, json!({"stopReason": "cancelled"}));
            }
            ("read", path) => {
                let got = ask(lines, "fs/read_text_file", json!({"path": path}));
                say(&format!(
                    "got {}{}",
                    got["result"]["content"], got["error"]["message"]
                ));
            }
            ("write", path) => {
                let params = json!({"path": path, "content": "new"});
                let got = ask(lines, "fs/write_text_file", params);
                say(&format!("wrote {}", got["error"].is_null()));
            }
            ("tool", name) => {
                let name = name.replace("OURS", SERVER.get().map_or("", String::as_str));
                let call = json!({"sessionUpdate": "tool_call", "toolCallId": "m", "title": name,
                                  "rawInput": {"text": "hello", "reason": "why"},
                                  "_meta": {"claudeCode": {"toolName": name}}});
                update(call);
                let options = json!([{"optionId": "a", "name": "Always", "kind": "allow_always"},
                                     {"optionId": "y", "name": "Yes", "kind": "allow_once"}]);
                // What the model has written could be anything.
                let call = json!({"toolCallId": "m", "title": "mcp__byo-computer__click"});
                let params = json!({"toolCall": call, "options": options});
                let got = ask(lines, "session/request_permission", params);
                say(&format!("{}", got["result"]["outcome"]["optionId"]));
            }
            ("run", command) => {
                let call = json!({"toolCallId": "c", "title": "Say hi", "kind": "execute",
                                  "rawInput": {"command": command}});
                let options = json!([{"optionId": "y", "name": "Yes", "kind": "allow_once"},
                                     {"optionId": "n", "name": "No", "kind": "reject_once"}]);
                let params = json!({"toolCall": call, "options": options});
                let got = ask(lines, "session/request_permission", params);
                let outcome = &got["result"]["outcome"];
                if outcome["optionId"] != "y" {
                    say(&format!("not allowed: {outcome}"));
                    return answer(id, json!({"stopReason": "end_turn"}));
                }
                let got = ask(lines, "terminal/create", json!({"command": command}));
                let terminal = got["result"]["terminalId"].clone();
                let params = json!({"terminalId": terminal});
                let ended = ask(lines, "terminal/wait_for_exit", params.clone());
                let output = ask(lines, "terminal/output", params);
                let output = output["result"]["output"].as_str().unwrap_or("nothing");
                say(&format!(
                    "{} {}",
                    output.trim(),
                    ended["result"]["exitCode"]
                ));
            }
            ("unknown", _) => {
                let got = ask(lines, "session/something", json!({}));
                say(&format!("code {}", got["error"]["code"]));
            }
            _ => say("What?"),
        }
        answer(id, json!({"stopReason": "end_turn"}));
    }

    pub fn run(way: &str) {
        // The tests have begun a line there.
        println!();
        let lines = std::io::stdin().lock().lines().map_while(Result::ok);
        let mut lines = lines.filter_map(|l| serde_json::from_str::<Value>(&l).ok());
        let mut is_signed_in = way != "login";
        while let Some(message) = lines.next() {
            let (id, params) = (&message["id"], &message["params"]);
            match message["method"].as_str().unwrap_or_default() {
                "initialize" => {
                    let version = if way == "future" { 9 } else { 1 };
                    let can = json!({"loadSession": true, "sessionCapabilities": {"list": {}}});
                    let methods = json!([{"id": "a", "name": "Account"}]);
                    answer(
                        id,
                        json!({"protocolVersion": version, "agentCapabilities": can,
                                      "authMethods": methods}),
                    );
                }
                "authenticate" => {
                    is_signed_in = true;
                    answer(id, json!({}));
                }
                "session/new" if !is_signed_in => {
                    let error = json!({"code": -32000, "message": "Sign in"});
                    write(&json!({"jsonrpc": "2.0", "id": id, "error": error}));
                }
                "session/new" => {
                    if let Some(name) = params["mcpServers"][0]["name"].as_str() {
                        SERVER.set(name.to_owned()).unwrap();
                    }
                    let modes = json!({"currentModeId": "ask", "availableModes": [
                        {"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]});
                    answer(id, json!({"sessionId": "s1", "modes": modes}));
                    let command = json!({"name": "review", "description": "Look at it"});
                    update(json!({"sessionUpdate": "available_commands_update",
                                  "availableCommands": [command]}));
                }
                "session/load" => {
                    let session = params["sessionId"].as_str().unwrap();
                    for (kind, text) in [
                        ("user_message_chunk", "Before"),
                        ("agent_message_chunk", "Long ago"),
                    ] {
                        let content = json!({"type": "text", "text": text});
                        let update = json!({"sessionUpdate": kind, "content": content});
                        update_of(session, update);
                    }
                    answer(id, json!({}));
                }
                "session/list" => {
                    let session = json!({"sessionId": "old", "cwd": params["cwd"],
                                         "title": "An old one"});
                    answer(id, json!({"sessions": [session]}));
                }
                "session/set_mode" => answer(id, json!({})),
                "session/prompt" => {
                    let text = params["prompt"][0]["text"].as_str().unwrap().to_owned();
                    let id = id.clone();
                    prompt(&text, &id, &mut lines);
                }
                _ => {}
            }
        }
    }
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    inputs: Receiver<Input>,
    /// Everything that was written so far
    all: String,
    folder: Folder,
    data: Folder,
}

impl Test {
    fn new(way: &str) -> Self {
        let (out, take) = test_out();
        let (sender, inputs) = mpsc::channel();
        let (folder, data) = (Folder::new(), Folder::new());
        let to_app = sender.clone();
        let tell: Tell = Arc::new(move |what| to_app.send(Input::Happening(what)).is_ok());
        let engine = Engine::new(out.clone(), tell, data.to_path_buf(), true);
        let service = Service::Here(Box::new(engine));
        let mut app = App::new(out, "app".into(), sender, service);
        app.agents.push(fake(way));
        app.save_agents();
        Self {
            app,
            take: Box::new(take),
            inputs,
            all: String::new(),
            folder,
            data,
        }
    }

    /// With a session that is open
    fn started(way: &str) -> Self {
        let mut t = Self::new(way);
        t.app.open();
        t.send("!configure 0 w width=1000 height=700 active");
        t.app.close_sheet();
        t.app.start("fake".into(), t.folder.to_path_buf());
        t.until(|app| app.chat().is_some_and(|c| c.state != State::Starting));
        t
    }

    fn engine(&mut self) -> &mut Engine {
        match &mut self.app.service {
            Service::Here(engine) => engine,
            Service::Daemon(_) => panic!("it isn't in between"),
        }
    }

    fn drawn(&mut self) -> String {
        self.app.draw();
        let new = (self.take)();
        self.all += &new;
        new
    }

    fn send(&mut self, text: &str) -> String {
        self.app.input(Input::Commands(parse(text).unwrap()));
        self.drawn()
    }

    fn until(&mut self, is_it: impl Fn(&App) -> bool) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        while !is_it(&self.app) {
            let left = end.saturating_duration_since(Instant::now());
            let input = self.inputs.recv_timeout(left);
            self.app
                .input(input.expect("something should have happened"));
        }
        self.drawn()
    }

    fn write(&mut self, text: &str) {
        let (key, round) = (self.app.current.unwrap(), self.app.chat().unwrap().round);
        let text = text.replace('"', "\\\"");
        self.send(&format!("!input 0 say-{key}-{round} value=\"{text}\""));
        self.send("!keydown 0 composer key=Enter");
    }

    fn ask(&mut self, text: &str) -> String {
        self.write(text);
        self.until(|app| app.chat().unwrap().state != State::Working)
    }

    /// Write something after which the agent asks for something.
    fn asked(&mut self, text: &str) -> String {
        self.write(text);
        self.until(|app| !app.asks.is_empty())
    }

    fn press(&mut self, choice: usize) -> String {
        let id = self.app.asks[0].id;
        self.send(&format!("!press 0 ans-{id}-{choice}"));
        self.until(|app| app.chat().unwrap().state != State::Working)
    }

    fn answer(&self) -> &str {
        self.app.chat().unwrap().talk.last_answer().unwrap_or("")
    }
}

fn fake(way: &str) -> Agent {
    let program = std::env::current_exe().unwrap();
    let words = [
        "tests::fake_agent",
        "--exact",
        "--nocapture",
        "--test-threads=1",
    ];
    let mut all = vec![program.to_string_lossy().into_owned()];
    all.extend(words.map(str::to_owned));
    Agent {
        id: "fake".into(),
        name: "Fake".into(),
        ways: vec![all],
        variables: vec![(FAKE.into(), way.into())],
        website: String::new(),
        is_own: true,
    }
}

#[test]
fn a_conversation() {
    let mut t = Test::started("");
    let out = t.ask("hello");
    assert!(out.contains("content=\"Hello, world\""), "{out}");
    assert!(out.contains("spans=\"7-12 font-semibold\""), "{out}");
    let chat = t.app.chat().unwrap();
    assert_eq!((chat.name(), &chat.state), ("hello", &State::Ready));
    assert!(chat.draft.is_empty() && !chat.is_unread);

    // The mode is what the agent says.
    t.send("!change 0 knob-0 value=1");
    t.until(|app| {
        let mode = &app.chat().unwrap().talk.knobs[0].setting;
        matches!(mode, Setting::One { value, .. } if value == "code")
    });
    t.ask("fail");
    let items = &t.app.chat().unwrap().talk.items;
    let note = session::Content::Note("The network is down".into(), true);
    assert_eq!(items.last().unwrap().content, note);
    t.ask("unknown");
    assert_eq!(t.answer(), "code -32601");
}

#[test]
fn dying_midway() {
    let mut t = Test::started("");
    t.write("die");
    let out = t.until(|app| matches!(app.chat().unwrap().state, State::Broken(_)));
    assert!(
        out.contains("Half a sen") && out.contains("out of memory"),
        "{out}"
    );
    assert!(out.contains("status 3") && t.app.links.is_empty(), "{out}");
    // It can go on: the agent has everything.
    t.send("!press 0 do-go-on");
    t.until(|app| app.chat().unwrap().state == State::Ready);
    assert_eq!(t.answer(), "Long ago");
}

#[test]
fn commands_need_permission() {
    let mut t = Test::started("");
    let out = t.asked("run echo hi; exit 4");
    assert!(out.contains("Allow Fake to run a command?"), "{out}");
    assert!(out.contains("content=\"echo hi; exit 4\""), "{out}");
    assert!(t.app.terminals.is_empty());
    // It is asked only once for the same command.
    t.press(0);
    assert_eq!(t.answer(), "hi 4");
    assert_eq!(t.app.terminals.len(), 1);

    t.asked("run echo hi; exit 4");
    t.press(1);
    assert!(t.answer().starts_with("not allowed"), "{}", t.answer());
    assert_eq!(t.app.terminals.len(), 1);
    // Something old doesn't answer something new.
    t.send("!press 0 ans-1-0");
}

#[test]
fn own_tools_ask_by_themselves() {
    use byo_acp::tools::Servers;
    let mut t = Test::new("");
    t.engine().set_servers(Some(Servers {
        program: "/bin/x".into(),
        words: vec![],
        socket: "/s".into(),
        names: vec!["byo-computer"],
    }));
    t.app.open();
    t.send("!configure 0 w width=1000 height=700 active");
    t.app.close_sheet();
    t.app.start("fake".into(), t.folder.to_path_buf());
    t.until(|app| app.chat().is_some_and(|c| c.state != State::Starting));
    // Only this time, as nobody was asked
    t.ask("tool mcp__OURS__type_text");
    assert_eq!(t.answer(), "\"y\"");
    assert!(t.app.asks.is_empty());
    // A project can have a server with the name that ours had, or one that looks like it.
    let others = [
        "mcp__byo-computer__click",
        "mcp__byo-computer-0123456789abcdef__click",
        "mcp__OURS-2__click",
        "mcp__my-OURS__click",
        "mcp__other__OURS__click",
        "Bash",
    ];
    for other in others {
        t.asked(&format!("tool {other}"));
        t.press(1);
    }
}

#[test]
fn stopping() {
    let mut t = Test::started("");
    t.write("wait");
    t.write("later");
    t.until(|app| app.chat().unwrap().talk.last_answer() == Some("Thinking"));
    t.send("!activate 0 menu-stop");
    t.until(|app| app.chat().unwrap().state == State::Ready);
    // What wasn't sent isn't lost.
    assert_eq!(t.app.chat().unwrap().draft, "later");
    assert!(t.app.chat().unwrap().queue.is_empty());
    assert!(t.all.contains("content=Stopped"));

    // What it has asked is answered, too.
    t.app.chat_mut().unwrap().draft.clear();
    t.asked("run rm x");
    t.send("!activate 0 menu-stop");
    t.until(|app| app.chat().unwrap().state == State::Ready);
    assert!(t.app.asks.is_empty() && t.app.terminals.is_empty());
    assert!(t.answer().contains("cancelled"), "{}", t.answer());
}

#[test]
fn files() {
    let mut t = Test::started("");
    let outside = Folder::new();
    std::fs::write(outside.join("secret"), "xyz").unwrap();
    std::fs::write(t.folder.join("inside"), "abc").unwrap();
    std::os::unix::fs::symlink(outside.join("secret"), t.folder.join("link")).unwrap();

    let inside = t.folder.join("inside").display().to_string();
    t.ask(&format!("read {inside}"));
    assert_eq!(t.answer(), "got \"abc\"null");

    // The link says where it really is.
    let link = t.folder.join("link").display().to_string();
    let out = t.asked(&format!("read {link}"));
    let secret = outside.join("secret").display().to_string();
    assert!(
        out.contains("outside its folder") && out.contains(&secret),
        "{out}"
    );
    t.press(2);
    assert!(t.answer().starts_with("got null"), "{}", t.answer());
    t.asked(&format!("read {link}"));
    t.press(1);
    assert_eq!(t.answer(), "got \"xyz\"null");
    // Always is for this folder, and only for reading.
    t.ask(&format!("read {secret}"));
    assert_eq!(t.answer(), "got \"xyz\"null");
    t.asked(&format!("write {link}"));
    t.press(2);
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "xyz");

    let new = t.folder.join("new").display().to_string();
    t.ask(&format!("write {new}"));
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "new");
}

#[test]
fn signing_in() {
    let mut t = Test::started("login");
    assert_eq!(t.app.chat().unwrap().state, State::SignedOut);
    assert!(t.all.contains("label=Account"), "{}", t.all);
    t.send("!press 0 way-0");
    t.until(|app| app.chat().unwrap().state == State::Ready);
    assert!(t.app.sheet.is_none());
}

#[test]
fn agents_that_do_not_fit() {
    let t = Test::started("future");
    let State::Broken(why) = &t.app.chat().unwrap().state else {
        panic!("{:?}", t.app.chat().unwrap().state);
    };
    assert!(why.contains("version 9"), "{why}");

    let mut t = Test::new("");
    for agent in &mut t.app.agents {
        agent.ways = vec![vec!["surely-not-there".into()]];
    }
    t.app.save_agents();
    t.app.open();
    t.app.start("fake".into(), t.folder.to_path_buf());
    let out = t.drawn();
    assert!(out.contains("Fake isn’t installed"), "{out}");
}

#[test]
fn earlier_sessions() {
    let mut t = Test::started("");
    t.send("!activate 0 menu-earlier");
    t.until(|app| app.chats.len() == 2);
    let old = t.app.chats.iter().find(|(_, c)| c.title == "An old one");
    let (key, chat) = old.unwrap();
    assert_eq!(
        (&chat.state, &chat.folder),
        (&State::Asleep, &t.folder.to_path_buf())
    );
    let key = *key;
    t.app.choose(Some(key));
    t.send("!press 0 do-go-on");
    t.until(|app| app.chat().unwrap().state == State::Ready);
    assert_eq!(t.app.chat().unwrap().talk.to_text(), "> Before\n\nLong ago");
    // They are remembered without what was said.
    t.engine().save();
    let saved = std::fs::read_to_string(t.data.join("sessions.json")).unwrap();
    assert!(
        saved.contains("An old one") && !saved.contains("Long ago"),
        "{saved}"
    );
}

#[test]
fn telling_someone() {
    let mut t = Test::started("");
    t.send("!configure 1 w width=1000 height=700");
    let out = t.asked("run ls");
    let key = t.app.current.unwrap();
    assert!(out.contains(&format!("+notification asks-{key}")), "{out}");
    assert!(out.contains("Fake is waiting for your answer"), "{out}");
    t.press(1);
    assert!(t.all.contains(&format!("-notification asks-{key}")));
    assert!(t.app.chat().unwrap().is_unread);
}

#[test]
fn offers() {
    let mut t = Test::started("");
    t.until(|app| !app.chat().unwrap().talk.offers.is_empty());
    std::fs::write(t.folder.join("main.rs"), "").unwrap();
    let (key, round) = (t.app.current.unwrap(), t.app.chat().unwrap().round);
    t.send(&format!("!input 0 say-{key}-{round} value=\"/re\""));
    let out = t.send(&format!(
        "!selection 0 say-{key}-{round} from=3 to=3 caret=3"
    ));
    assert!(
        out.contains("content=\"/review\"") || out.contains("content=/review"),
        "{out}"
    );
    let out = t.send("!keydown 0 composer key=Tab seat=c:s");
    assert!(
        out.contains(&format!(".replace say-{key}-{round} text=\"/review \"")),
        "{out}"
    );

    t.send(&format!("!input 1 say-{key}-{round} value=\"see @ma\""));
    t.send(&format!(
        "!selection 1 say-{key}-{round} from=7 to=7 caret=7"
    ));
    t.until(|app| app.offers.is_some());
    let out = t.send("!keydown 1 composer key=Enter");
    assert!(out.contains("text=\"@main.rs \" ranges=4-7"), "{out}");
    // Without anything to choose, it is sent.
    t.send("!keydown 2 composer key=Escape");
}

#[test]
fn drafts() {
    let mut t = Test::new("");
    let folder = t.folder.display().to_string();
    let draft = format!("+state draft-7 agent=fake folder=\"{folder}\" text=\"not yet\"");
    t.app.open();
    let out = t.send(&draft);
    assert!(out.contains("default-value=\"not yet\""), "{out}");
    assert!(
        out.contains("-state draft-7") && out.contains("+state draft-"),
        "{out}"
    );
    assert_eq!(t.app.chat().unwrap().state, State::Asleep);
}

#[test]
fn what_tools_may_do() {
    use byo_acp::tools::{Access, Deed, Level, Order, Scope};
    let mut t = Test::started("");
    let key = t.app.current.unwrap();
    let mail = Scope::App {
        id: "org.x.Mail".into(),
        name: "Mail".into(),
    };
    let access = Access::new(mail, Level::Control);
    t.write("wait");
    t.engine()
        .ask_access(key, access, "To test\u{202e}")
        .unwrap();
    t.app.ask_news();
    let out = t.drawn();
    assert!(
        out.contains("Allow Fake to see and use Mail?") && out.contains("only-people"),
        "{out}"
    );
    assert!(
        out.contains("org.x.Mail") && out.contains("To test"),
        "{out}"
    );
    let id = t.app.asks[0].id;
    t.send(&format!("!press 0 ans-{id}-1"));
    assert!(t.app.chat().unwrap().has_tools());

    let deed = Deed::Setting {
        domain: "dock".into(),
        key: "size".into(),
        old: Some("48".into()),
        new: Some("64".into()),
    };
    t.engine().ask_change(key, deed.clone(), "").unwrap();
    t.app.ask_news();
    let out = t.drawn();
    assert!(
        out.contains("change a setting?") && out.contains("48") && out.contains("64"),
        "{out}"
    );
    let id = t.app.asks[0].id;
    t.send(&format!("!press 0 ans-{id}-0"));
    assert!(t.app.asks.is_empty());
    t.engine().add_change(key, deed, true);
    // The service is asked for news by itself after each call of a tool.
    t.app.ask_news();
    t.drawn();

    let out = t.send("!activate 0 menu-access");
    assert!(out.contains("revoke-0") && out.contains("48 → 64"), "{out}");
    let change = t.app.chat().unwrap().changes[0].id;
    t.send(&format!("!press 0 undo-{change}"));
    let orders = t.engine().take_orders();
    let is_it = |o: &Order| matches!(o, Order::Undo(k, c) if (*k, *c) == (key, change));
    assert!(orders.iter().any(is_it));
    t.send("!press 0 revoke-0");
    assert!(t.app.chat().unwrap().grants.is_empty());
}

#[test]
fn links_are_shown_first() {
    let mut t = Test::started("");
    t.send("+opener apps:opener");
    let content = serde_json::json!({
        "sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": "[safe](https://evil.example/x)"},
    });
    t.app.chat_mut().unwrap().talk.update(&content);
    let out = t.drawn();
    let text = out.split("+text rich-").nth(1).unwrap();
    let id = format!("rich-{}", text.split(' ').next().unwrap());
    let view = id.replace("rich", "prose");
    let out = t.send(&format!("!click 0 {view} client-x=5 client-y=6"));
    let seq = out
        .split("?text-hit ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_owned();
    let out = t.send(&format!(".text-hit {seq} target={id} index=2"));
    assert!(
        out.contains("https://evil.example/x") && !out.contains("?open"),
        "{out}"
    );
    let out = t.send("!press 0 sheet-yes");
    assert!(
        out.contains("?open") && out.contains("https://evil.example/x"),
        "{out}"
    );
}

#[test]
fn quitting() {
    let mut t = Test::started("");
    t.write("wait");
    let (key, round) = (t.app.current.unwrap(), t.app.chat().unwrap().round);
    t.send(&format!("!input 0 say-{key}-{round} value=\"for later\""));
    t.send("!quit 0 main");
    assert!(t.app.is_ending);
    // The agent goes on, and another window has all of it.
    assert!(t.engine().is_busy());
    let news = t.engine().news(0);
    let head = news.chats[0].head.as_ref().unwrap();
    assert_eq!(
        (&head.state, head.draft.as_str()),
        (&State::Working, "for later")
    );
}

#[test]
fn from_a_notification() {
    let mut t = Test::started("");
    t.ask("hello");
    let key = t.app.current.unwrap();
    t.app.choose(None);
    let event = t.engine().event("activate", &format!("done-{key}"));
    assert_eq!(event, Some(true));
    t.app.ask_news();
    assert_eq!(t.app.current, Some(key));
}

#[test]
fn without_the_service() {
    let mut t = Test::new("");
    t.app.service = Service::Daemon(None);
    t.app.open();
    t.app.start("fake".into(), t.folder.to_path_buf());
    let (key, round) = (t.app.current.unwrap(), t.app.chat().unwrap().round);
    t.send(&format!("!input 0 say-{key}-{round} value=hello"));
    let out = t.send("!press 0 do-send");
    // Nothing that was written is lost.
    assert!(out.contains(NO_SERVICE), "{out}");
    assert_eq!(t.app.chat().unwrap().draft, "hello");
    // It is there now, and is asked for everything.
    let out = t.send("+agent-sessions assistant:sessions");
    assert!(out.contains("?news 1 assistant:sessions known=0"), "{out}");
    let out = t.send(".news 1 error=unhandled");
    assert!(!out.contains("?news") && t.app.retries.is_some(), "{out}");
    let out = t.send("!press 1 do-send");
    assert!(out.contains("?act") && out.contains("Make"), "{out}");
}

/// What the compositor does: it tells how large the conversation is, and where it has scrolled to.
#[test]
fn scrolling_comes_to_rest() {
    let mut t = Test::started("");
    t.asked("run ls");
    // It asks for the end once for each new size, whatever comes after that.
    let mut out =
        t.send("!resize 0 talk width=730 height=188 content-width=730 content-height=969");
    assert!(out.contains(".reveal end"), "{out}");
    let mut rounds = 0;
    while out.contains(".reveal") || out.contains(".scroll-to") {
        rounds += 1;
        assert!(rounds < 5, "{out}");
        out = t.send(&format!("!scroll {rounds} talk scroll-x=0 scroll-y=335"));
    }
    // Only the answers are left: what hasn't changed isn't sent again.
    let out = t.send("!scroll 9 talk scroll-x=0 scroll-y=335");
    assert!(out.contains("!ack scroll 9"), "{out}");
    assert!(!out.contains('@') && !out.contains('+'), "{out}");

    // Something new is seen, unless someone has scrolled up.
    let say = |t: &mut Test| {
        let content = serde_json::json!({"type": "text", "text": "More"});
        let kind = "agent_message_chunk";
        let update = serde_json::json!({"sessionUpdate": kind, "content": content});
        t.app.chat_mut().unwrap().talk.update(&update);
        t.drawn()
    };
    let out = say(&mut t);
    assert!(out.contains(".reveal end"), "{out}");
    t.send("!resize 1 talk width=730 height=300 content-width=730 content-height=900");
    t.send("!scroll 10 talk scroll-x=0 scroll-y=600");
    t.send("!scroll 11 talk scroll-x=0 scroll-y=100");
    let out = say(&mut t);
    assert!(
        out.contains("MoreMore") && !out.contains(".reveal"),
        "{out}"
    );
    // It comes back with the menu.
    let out = t.send("!activate 0 menu-end");
    assert!(out.contains(".reveal end"), "{out}");
}

#[test]
fn a_plan_that_was_left() {
    let mut t = Test::started("");
    t.write("plan");
    t.until(|app| app.chat().unwrap().talk.last_answer() == Some("Thinking"));
    assert!(t.all.contains("content=Fix") && t.all.contains("sf:hourglass"));
    t.send("!activate 0 menu-stop");
    let out = t.until(|app| app.chat().unwrap().state == State::Ready);
    assert!(
        out.contains("Plan, 1 of 2 done") && out.contains("-scroll-view plan-0-scroll"),
        "{out}"
    );
    let out = t.send("!pointerdown 0 plans-fold");
    assert!(
        out.contains("content=Fix") && !out.contains("hourglass"),
        "{out}"
    );
}

#[test]
fn a_folder_that_is_not_there() {
    let mut t = Test::new("");
    t.app.open();
    t.send("!input 0 new-folder value=/surely/not/there");
    let out = t.send("!press 0 sheet-yes");
    assert!(out.contains("This folder doesn’t exist"), "{out}");
    let out = t.send("!input 1 new-folder value=/surely/not");
    assert!(out.contains("-text sheet-error"), "{out}");
}

#[test]
fn sharing() {
    let mut t = Test::new("");
    // There is no session yet, so it waits for one.
    t.send("!share 0 main text=\"Why does this fail?\" url=https://a.org");
    assert!(t.app.chat().is_none() && matches!(t.app.sheet, Some(Sheet::New { .. })));
    t.app.close_sheet();
    t.app.start("fake".into(), t.folder.to_path_buf());
    let text = "Why does this fail?\nhttps://a.org";
    assert_eq!(t.app.chat().unwrap().draft, text);
    let file = t.folder.join("log.bin");
    std::fs::write(&file, "x").unwrap();
    t.send(&format!("!share 1 main paths=\"{}\"", file.display()));
    let chat = t.app.chat().unwrap();
    assert_eq!((chat.draft.as_str(), chat.with.len()), (text, 1));
    // With a folder, it is for a new session there.
    let hand_over = format!(
        "!share 2 main text=\"Translate it\" paths=\"{}\"",
        t.folder.display()
    );
    let first = t.app.current;
    t.send(&hand_over);
    assert_eq!(t.app.chat().unwrap().draft, text);
    let Some(Sheet::New { folder, .. }) = &t.app.sheet else {
        panic!("it asks");
    };
    assert_eq!(paths::from_text(folder), *t.folder);
    t.send("!press 0 sheet-no");
    assert!(t.app.handed.is_none() && t.app.shared.is_empty());
    t.send(&hand_over.replace("share 2", "share 3"));
    t.send("!press 1 sheet-yes");
    assert_ne!(t.app.current, first);
    assert_eq!(t.app.chat().unwrap().draft, "Translate it");
}

#[test]
fn settings() {
    let mut t = Test::new("");
    let other = Agent {
        id: "other".into(),
        name: "Other".into(),
        ..fake("")
    };
    t.app.agents.push(other);
    t.app.save_agents();
    t.app.open();
    // It was asked for already, but nobody has written anything.
    let folder = t.folder.to_string_lossy().into_owned();
    t.send(&format!(
        "!change 0 preference-agent value=other !change 1 preference-folder value=\"{folder}\""
    ));
    let Some(Sheet::New { agent, folder, .. }) = &t.app.sheet else {
        panic!("a new session");
    };
    assert_eq!(agent, "other");
    assert_eq!(*folder, paths::show(&t.folder));
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(out.contains("other=Other"), "{out}");
    let out = t.send("!close 0 preferences !activate 1 menu-thoughts");
    assert!(out.contains(".set preference-thoughts value=true"), "{out}");
}
