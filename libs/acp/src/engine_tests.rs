use byo_kit::out::test_out;
use serde_json::json;

use super::*;
use crate::asks::About;
use crate::paths::testing::Folder;
use crate::tools::{Access, Act, Asked, Deed, Level, Scope};

struct Test {
    engine: Engine,
    take: Box<dyn Fn() -> String>,
    folder: Folder,
}

impl Test {
    fn new() -> Self {
        Self::with(Folder::new())
    }

    /// Nothing here starts an agent: there is none that is installed.
    fn with(folder: Folder) -> Self {
        let (out, take) = test_out();
        let tell: Tell = Arc::new(|_| true);
        let mut engine = Engine::new(out, tell, folder.to_path_buf(), true);
        engine.agents = vec![Agent {
            id: "a".into(),
            name: "Ada".into(),
            ways: vec![vec!["surely-not-there".into()]],
            ..Agent::default()
        }];
        Self {
            engine,
            take: Box::new(take),
            folder,
        }
    }

    fn make(&mut self, key: u64) -> &mut Chat {
        self.engine.wish(Wish::Make {
            key,
            agent: "a".into(),
            folder: "/surely/not/there".into(),
            session: Some(format!("s{key}")),
        });
        let chat = self.engine.chats.get_mut(&key).unwrap();
        chat.title = "Fix it".into();
        chat
    }
}

#[test]
fn only_what_is_new() {
    let mut t = Test::new();
    t.make(5).talk.ask("Hi".into(), vec![]);
    let first = t.engine.news(0);
    assert!(first.is_all && first.has_login && first.asks.is_some());
    assert_eq!((first.chats.len(), first.chats[0].items.len()), (1, 1));
    let same = t.engine.news(first.number);
    assert!(same.is_empty() && same.number == first.number);

    t.make(5).talk.note("Oh", true);
    let more = t.engine.news(same.number);
    assert!(more.chats[0].head.is_none() && !more.chats[0].is_all);
    assert_eq!(more.chats[0].items.len(), 1);
    // Whoever has missed something gets all of it.
    let all = t.engine.news(first.number);
    assert!(all.is_all && all.chats[0].items.len() == 2);

    t.engine.wish(Wish::Forget(5));
    assert_eq!(t.engine.news(all.number).gone, [5]);
}

#[test]
fn wishes() {
    let mut t = Test::new();
    t.make(5);
    t.engine.wish(Wish::Draft(5, "later".into()));
    assert_eq!(
        t.engine.news(0).chats[0].head.as_ref().unwrap().draft,
        "later"
    );
    let message = Message {
        text: "do it".into(),
        with: vec![],
    };
    // The folder is gone, so it doesn't begin, and nothing is lost.
    t.engine.wish(Wish::Send(5, message.clone()));
    let chat = &t.engine.chats[&5];
    assert!(matches!(&chat.state, State::Broken(why) if why.contains("doesn’t exist")));
    assert_eq!(chat.queue, [message.clone()]);
    t.engine.wish(Wish::Stop(5));
    let news = t.engine.news(0);
    assert_eq!(news.notices, [Notice::Returned(5, vec![message])]);
    // They are only told once.
    assert!(t.engine.news(0).notices.is_empty());
}

#[test]
fn nobody_looks() {
    let mut t = Test::new();
    let chat = t.make(5);
    chat.state = State::Working;
    chat.since = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    t.engine.tick();
    let out = (t.take)();
    assert!(out.contains("+task task-5 title=\"Ada: Fix it\""), "{out}");
    t.engine
        .announce("done", 5, |a| format!("{a} is done"), "All of it");
    let out = (t.take)();
    assert!(out.contains("+notification done-5"), "{out}");
    assert!(!out.contains("+action"), "{out}");

    // A click only leads to the app.
    assert_eq!(t.engine.event("activate", "done-5"), Some(true));
    let out = (t.take)();
    assert!(out.contains("?launch 1 apps:byo-agents"), "{out}");
    assert!(out.contains("-notification done-5"), "{out}");
    assert_eq!(t.engine.news(0).notices, [Notice::Show(5)]);
    assert_eq!(t.engine.event("activate", "other-5"), None);

    // Whoever looks at it needs no notification.
    t.engine.wish(Wish::Look(Some(5), true));
    (t.take)();
    t.engine.announce("done", 5, |a| format!("{a} is done"), "");
    t.engine.set_watched(false);
    t.engine.set_notifies(false);
    t.engine.announce("done", 5, |a| format!("{a} is done"), "");
    assert_eq!((t.take)(), "");
}

#[test]
fn after_a_crash() {
    let mut t = Test::new();
    t.make(5).state = State::Working;
    t.make(6);
    t.engine.save();
    let folder = t.folder;
    let mut t = Test::with(folder);
    assert!(matches!(t.engine.chats[&5].state, State::Broken(_)));
    assert_eq!(t.engine.chats[&6].state, State::Asleep);
    assert!((t.take)().contains("was interrupted"));
    // It isn't said again the next time.
    t.engine.save();
    let t = Test::with(t.folder);
    assert_eq!(t.engine.chats[&5].state, State::Asleep);
}

#[test]
fn options_that_stay() {
    let mut t = Test::new();
    let options = json!({"configOptions": [
        {"id": "m", "name": "Model", "category": "model", "currentValue": "big",
         "options": [{"value": "big", "name": "Big"}, {"value": "small", "name": "Small"}]},
        {"id": "p", "name": "Mode", "category": "mode", "currentValue": "ask",
         "options": [{"value": "ask", "name": "Ask"}, {"value": "all", "name": "All"}]},
    ]});
    let one = |value: &str| Setting::One {
        value: value.into(),
        choices: vec![],
    };
    t.make(5).talk.begin(&options);
    t.engine.keep_choice(5, "m", &one("small"));
    // What an agent may do is never chosen by itself.
    t.engine.keep_choice(5, "p", &one("all"));
    let mut t = Test::with(t.folder);
    t.make(6).talk.begin(&options);
    let mut done = BTreeSet::new();
    let next = t.engine.next_choice(6, &done);
    assert_eq!(next, Some(("m".into(), one("small"))));
    done.insert("m".into());
    assert_eq!(t.engine.next_choice(6, &done), None);
    // One that there isn't any more
    t.engine
        .chosen
        .get_mut("a")
        .unwrap()
        .insert("m".into(), json!("old"));
    assert_eq!(t.engine.next_choice(6, &BTreeSet::new()), None);
}

#[test]
fn numbers_are_never_the_same() {
    let mut t = Test::new();
    let (a, b) = (t.engine.number(), t.engine.number());
    let mut later = Test::new();
    assert!(b > a && later.engine.number() >= a);
}

fn use_app(level: Level) -> Access {
    let (id, name) = ("org.x.Notes".into(), "Notes".into());
    Access::new(Scope::App { id, name }, level)
}

#[test]
fn what_tools_may_do() {
    let mut t = Test::new();
    t.make(5);
    let see = use_app(Level::See);
    // Nobody waits for the agent.
    assert!(t.engine.ask_access(5, see.clone(), "").is_err());
    t.make(5).state = State::Working;
    let Ok(Asked::Waits(ask)) = t.engine.ask_access(5, see.clone(), "To\u{202e} look") else {
        panic!("nobody was asked");
    };
    assert!((t.take)().contains("+notification asks-5"));
    let asks = t.engine.news(0).asks.unwrap();
    assert!(matches!(&asks[0].about, About::Access { why, .. } if why == "To look"));

    // Another one wants the same, so one answer is enough.
    let Ok(Asked::Waits(other)) = t.engine.ask_access(5, see.clone(), "") else {
        panic!("nobody was asked");
    };
    t.engine.wish(Wish::Answer(ask, 0, vec![]));
    let orders = t.engine.take_orders();
    assert_eq!(
        orders,
        [Order::Decided(ask, true), Order::Decided(other, true)]
    );
    assert!(t.engine.has_access(5, &see) && t.engine.asks.is_empty());
    assert_eq!(t.engine.ask_access(5, see.clone(), ""), Ok(Asked::Allowed));
    let control = use_app(Level::Control);
    assert!(!t.engine.has_access(5, &control));

    // It stays when the agent is done, until someone takes it back.
    t.engine.finished(5, Ok(json!({"stopReason": "end_turn"})));
    assert!(t.engine.has_access(5, &see));
    t.engine.wish(Wish::Revoke(5, see.clone()));
    assert!(!t.engine.has_access(5, &see));
    t.make(5).state = State::Working;
    let Ok(Asked::Waits(ask)) = t.engine.ask_access(5, control.clone(), "") else {
        panic!("nobody was asked");
    };
    // The whole desktop, so that nobody asks for each app
    t.engine.wish(Wish::Answer(ask, 1, vec![]));
    assert!(t.engine.has_access(5, &control) && t.engine.has_access(5, &see));
    let desktop = Access::new(Scope::Desktop, Level::Control);
    assert!(t.engine.grants(5).eq([&desktop]));
    t.engine.wish(Wish::Revoke(5, desktop.clone()));
    assert!(!t.engine.has_access(5, &see));

    // There is nothing wider than that.
    let Ok(Asked::Waits(ask)) = t.engine.ask_access(5, desktop.clone(), "") else {
        panic!("nobody was asked");
    };
    t.engine.wish(Wish::Answer(ask, 1, vec![]));
    assert!(!t.engine.has_access(5, &desktop));
    assert!(t.engine.take_orders().contains(&Order::Decided(ask, false)));
}

#[test]
fn changes_of_tools() {
    let mut t = Test::new();
    t.make(5).state = State::Working;
    let window = |act| Deed::Window {
        window: "Notes".into(),
        act,
    };
    let ask = |t: &mut Test, deed: Deed| match t.engine.ask_change(5, deed, "") {
        Ok(Asked::Waits(ask)) => ask,
        other => panic!("{other:?}"),
    };
    let close = ask(&mut t, window(Act::Close));
    // There is no "always" for it, so the second button says no.
    t.engine.wish(Wish::Answer(close, 1, vec![]));
    assert_eq!(t.engine.take_orders(), [Order::Decided(close, false)]);
    let first = ask(&mut t, window(Act::Maximize));
    t.engine.wish(Wish::Answer(first, 0, vec![]));
    let second = ask(&mut t, window(Act::Minimize));
    t.engine.wish(Wish::Answer(second, 1, vec![]));
    assert_eq!(t.engine.take_orders().len(), 2);
    let third = t.engine.ask_change(5, window(Act::Maximize), "");
    assert_eq!(third, Ok(Asked::Allowed));
    let close = ask(&mut t, window(Act::Close));

    // Whoever stops the agent doesn't have to answer any more.
    t.engine.wish(Wish::Stop(5));
    assert_eq!(t.engine.take_orders(), [Order::Decided(close, false)]);
    assert!(t.engine.ask_change(5, window(Act::Maximize), "").is_err());

    let change = t.engine.add_change(5, window(Act::Maximize), true);
    t.engine.wish(Wish::Undo(5, change));
    assert_eq!(t.engine.take_orders(), [Order::Undo(5, change)]);
    t.engine.set_undone(5, change);
    let head = t.engine.news(0).chats[0].head.clone().unwrap();
    assert!(head.changes[0].is_undone && head.grants.len() == 1);
}

#[test]
fn secrets_of_sessions() {
    let mut t = Test::new();
    t.make(5);
    assert_eq!(t.engine.servers_for(5), json!([]));
    assert_eq!(t.engine.session_of(""), None);
    t.engine.set_servers(Some(Servers {
        program: "/bin/x".into(),
        words: vec![],
        socket: "/s".into(),
        names: vec!["byo-ui"],
    }));
    let token = |all: &Value| all[0]["env"][1]["value"].as_str().unwrap().to_owned();
    let tool = |all: &Value| format!("mcp__{}__show_ui", all[0]["name"].as_str().unwrap());
    let all = t.engine.servers_for(5);
    let (first, old) = (token(&all), tool(&all));
    assert!(t.engine.is_own_tool(5, &old) && !t.engine.is_own_tool(6, &old));
    assert!(!t.engine.is_own_tool(5, "mcp__byo-ui__show_ui"));
    // The model sees the name.
    assert!(!first.contains(&old["mcp__byo-ui-".len()..][..16]));
    assert_eq!(t.engine.session_of(&first), Some(5));
    // Opening it again makes the old one worthless.
    let all = t.engine.servers_for(5);
    let second = token(&all);
    assert!(t.engine.is_own_tool(5, &tool(&all)) && !t.engine.is_own_tool(5, &old));
    assert!(first != second && t.engine.session_of(&first).is_none());
    t.engine.wish(Wish::Forget(5));
    assert_eq!(t.engine.session_of(&second), None);
}
