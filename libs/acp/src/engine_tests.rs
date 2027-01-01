use byo_kit::out::test_out;
use serde_json::json;

use super::*;
use crate::paths::testing::Folder;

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
