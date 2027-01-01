use std::sync::{Arc, Mutex};

use byo_acp::agents;
use byo_kit::out::test_out;

use super::*;
use crate::engines;

struct Test {
    writing: Writing,
    jobs: Arc<Mutex<Vec<Job>>>,
    take: Box<dyn Fn() -> String>,
}

impl Test {
    /// Someone has chosen this provider.
    fn new(provider: &str) -> Self {
        let (out, take) = test_out();
        let jobs = Arc::new(Mutex::new(Vec::new()));
        let started = jobs.clone();
        let start = Box::new(move |job| started.lock().unwrap().push(job));
        let mut writing = Writing::new(out, "assistant".into(), start);
        writing.agents = agents::known();
        writing.begin();
        let mut test = Self {
            writing,
            jobs,
            take: Box::new(take),
        };
        test.set("provider", provider);
        (test.take)();
        test
    }

    fn set(&mut self, key: &str, value: &str) {
        let props = [val("value", value)];
        assert_eq!(
            self.writing.event("change", &format!("set-{key}"), &props),
            Some(true)
        );
    }

    /// Ask for something, and say where the text is.
    fn write(&mut self, action: &str, text: &str) -> String {
        let props = [
            val("action", action),
            val("text", text),
            val("seat", "c:s"),
            val("at", "text:t"),
            byo_kit::out::flag("can-replace"),
            byo_kit::out::flag("can-insert"),
        ];
        self.writing.request("write", 5, &props);
        let number = self.writing.requests.keys().last().copied().unwrap_or(0);
        self.writing
            .measured(number, &[val("x", "10"), val("y", "20")]);
        self.show()
    }

    fn show(&mut self) -> String {
        self.writing.draw();
        (self.take)()
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop]) -> String {
        let number = self.writing.requests.keys().last().unwrap();
        let id = part.replace('#', &number.to_string());
        assert_eq!(
            self.writing.event(kind, &id, props),
            Some(true),
            "{kind} {id}"
        );
        self.show()
    }

    fn hear(&mut self, progress: Progress) -> String {
        let job = self.jobs.lock().unwrap().last().unwrap().number;
        self.writing.hear(job, progress);
        self.show()
    }

    fn task(&self) -> Task {
        self.jobs.lock().unwrap().last().unwrap().task.clone()
    }

    fn count(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }
}

fn is_write(task: &Task) -> bool {
    matches!(task, Task::Write { .. })
}

#[test]
fn it_is_off_until_someone_chooses() {
    let mut t = Test::new("off");
    let out = t.write("rewrite", "abc");
    assert!(out.contains(".write 5 error=off"), "{out}");
    assert_eq!(t.count(), 0);
    t.set("provider", "engine:ollama");
    let out = t.show();
    assert!(
        out.contains("available") && out.contains("provider=Ollama"),
        "{out}"
    );
    assert!(!out.contains("who="), "{out}");
    t.set("provider", "agent:claude");
    assert!(t.show().contains("who=Anthropic"));
}

#[test]
fn on_this_computer() {
    let mut t = Test::new("engine:ollama");
    let out = t.write("proofread", "This are it\n");
    assert!(!out.contains("+alert") && out.contains("Working…"), "{out}");
    assert!(is_write(&t.task()));
    let out = t.hear(Progress::Text("This".into()));
    assert!(
        out.contains("content=This") && !out.contains("do-replace"),
        "{out}"
    );
    let out = t.hear(Progress::Done("This is it".into()));
    assert!(
        out.contains("line-through") && out.contains("do-replace"),
        "{out}"
    );
    // Nothing is said before someone accepts it.
    assert!(!out.contains(".write"));
    let out = t.event("press", "w#-do-replace", &[]);
    assert!(
        out.contains(".write 5 how=replace text=\"This is it\\n\""),
        "{out}"
    );
    assert!(
        out.contains("-floating-panel w") && t.writing.requests.is_empty(),
        "{out}"
    );
}

#[test]
fn nobody_gets_it_without_consent() {
    let mut t = Test::new("agent:claude");
    t.write("rewrite", "secret plan");
    // Only this computer was asked, and without the text.
    assert_eq!((t.count(), t.task()), (1, Task::FindHere));
    let out = t.hear(Progress::Here(engines::find("ollama")));
    assert!(
        out.contains("Send text to Anthropic?") && out.contains("only-people"),
        "{out}"
    );
    assert!(out.contains("Use Ollama on This Computer"), "{out}");
    let out = t.event("press", "consent-#", &[val("button", "cancel")]);
    assert!(
        out.contains(".write 5 error=cancelled") && out.contains("-alert"),
        "{out}"
    );
    assert_eq!(t.count(), 1);

    t.write("rewrite", "secret plan");
    t.hear(Progress::Here(None));
    let out = t.event("press", "consent-#", &[val("button", "send")]);
    assert!(out.contains(".set set-allowed value=agent:claude"), "{out}");
    assert!(out.contains("Claude Code · Anthropic"), "{out}");
    assert!(is_write(&t.task()));
    // That is only for this one.
    t.set("provider", "agent:codex");
    t.write("rewrite", "secret plan");
    assert_eq!(t.task(), Task::FindHere);
}

#[test]
fn it_can_stay_here_instead() {
    let mut t = Test::new("agent:claude");
    t.set("model", "opus");
    t.write("rewrite", "abc");
    t.hear(Progress::Here(engines::find("lmstudio")));
    let out = t.event("press", "consent-#", &[val("button", "here")]);
    assert!(
        out.contains(".set set-provider value=engine:lmstudio"),
        "{out}"
    );
    let Task::Write {
        provider, model, ..
    } = t.task()
    else {
        panic!("it goes on");
    };
    assert_eq!(
        (provider.name().as_str(), model.as_str()),
        ("LM Studio", "")
    );
}

#[test]
fn models_that_only_look_local() {
    let mut t = Test::new("engine:ollama");
    t.write("rewrite", "abc");
    assert!(matches!(
        t.task(),
        Task::Write {
            may_leave: false,
            ..
        }
    ));
    t.hear(Progress::Leaves);
    assert_eq!(t.task(), Task::FindHere);
    let out = t.hear(Progress::Here(None));
    assert!(out.contains("Send text to Ollama?"), "{out}");
    // The panel is gone while someone is asked.
    assert!(out.contains("-floating-panel w"), "{out}");
    t.event("press", "consent-#", &[val("button", "send")]);
    assert!(matches!(
        t.task(),
        Task::Write {
            may_leave: true,
            ..
        }
    ));
    let sent = Progress::Sent {
        model: "x:cloud".into(),
        is_remote: true,
    };
    assert!(t.hear(sent).contains("x:cloud · Ollama Cloud"));
}

#[test]
fn describing_a_change() {
    let mut t = Test::new("engine:ollama");
    let out = t.write("change", "abc");
    assert!(out.contains("+text-field") && t.count() == 0, "{out}");
    // Nothing was written yet.
    t.event("keydown", "w#-panel", &[val("key", "Enter")]);
    assert_eq!(t.count(), 0);
    t.event("input", "w#-wish", &[val("value", "in capitals")]);
    t.event("keydown", "w#-panel", &[val("key", "Enter")]);
    let Task::Write { prompt, .. } = t.task() else {
        panic!("it goes on");
    };
    assert!(prompt.system.contains("in capitals") && prompt.text.contains("\nabc\n"));
}

#[test]
fn stopping_and_trying_again() {
    let mut t = Test::new("engine:ollama");
    t.write("rewrite", "abc");
    let stop = t.jobs.lock().unwrap()[0].stop.clone();
    // Another one takes its place.
    t.write("shorten", "abc");
    assert!(stop.is_stopped() && t.writing.requests.len() == 1);
    let old = t.jobs.lock().unwrap()[0].number;
    t.writing.hear(old, Progress::Done("Old".into()));
    assert!(!t.show().contains("Old"));
    assert!(
        t.hear(Progress::Failed("Ollama isn’t responding.".into()))
            .contains("responding")
    );
    t.event("press", "w#-do-again", &[]);
    assert_eq!(t.count(), 3);
    t.hear(Progress::Done("ABC".into()));
    let out = t.event("press", "w#-do-copy", &[]);
    assert!(
        out.contains("+clipboard copy") && out.contains("error=cancelled"),
        "{out}"
    );
    let id = t.writing.clips["c:s"].0.clone();
    t.writing.paste(1, &format!("assistant:{id}"), "text/plain");
    assert!((t.take)().contains(".paste 1 type=text/plain text=ABC"));

    t.write("rewrite", "abc");
    let out = t.event("keydown", "w#-panel", &[val("key", "Escape")]);
    assert!(out.contains("error=cancelled"), "{out}");
}

#[test]
fn what_is_refused() {
    let mut t = Test::new("engine:ollama");
    assert!(t.write("obey", "abc").contains("error=no-such-action"));
    assert!(t.write("rewrite", " \n").contains("error=empty"));
    assert!(
        t.write("rewrite", &"x".repeat(LONGEST + 1))
            .contains("error=too-long")
    );
    assert_eq!(t.count(), 0);
}

#[test]
fn for_the_settings() {
    let mut t = Test::new("off");
    t.writing
        .request("models", 1, &[val("provider", "agent:claude")]);
    assert!((t.take)().contains(".models 1 error=not-allowed"));
    t.writing
        .request("allow", 2, &[val("provider", "agent:claude")]);
    let out = (t.take)();
    assert!(out.contains("+alert allow-1"), "{out}");
    assert_eq!(
        t.writing
            .event("press", "allow-1", &[val("button", "send")]),
        Some(true)
    );
    assert!((t.take)().contains(".allow 2 allowed"));
    t.writing
        .request("models", 3, &[val("provider", "agent:claude")]);
    let model = Model {
        id: "a".into(),
        name: "A".into(),
        efforts: vec!["low".into(), "high".into()],
        ..Model::default()
    };
    let out = t.hear(Progress::Models(vec![model.clone(), model]));
    assert!(out.contains(".models 3 ids=\"a\\na\""), "{out}");
    assert!(out.contains("efforts=\"low high\\nlow high\""), "{out}");
    t.writing.request("providers", 4, &[]);
    let one = ["engine:ollama", "Ollama", "It runs on this computer."].map(str::to_owned);
    let out = t.hear(Progress::Providers(vec![one]));
    assert!(out.contains(".providers 4 ids=engine:ollama"), "{out}");
}

fn translate(t: &mut Test, seq: u64, more: &[Prop]) -> String {
    let mut props = vec![
        val("text", "Hallo Welt\n"),
        val("language", "English"),
        val("from", "German"),
        val("for", "tr:app"),
        val("seat", "c:s"),
    ];
    props.extend(more.iter().cloned());
    t.writing.request("translate", seq, &props);
    t.show()
}

#[test]
fn an_app_translates() {
    let mut t = Test::new("engine:ollama");
    assert_eq!(translate(&mut t, 7, &[]), "");
    let Task::Write { prompt, .. } = t.task() else {
        panic!("nobody has to be asked");
    };
    assert!(prompt.system.contains("from German into English"));
    let model = "gemma3".to_owned();
    t.hear(Progress::Sent {
        model,
        is_remote: false,
    });
    let out = t.hear(Progress::Text("Hello".into()));
    assert!(
        out.contains("!translating 0 tr:app request=7 text=Hello"),
        "{out}"
    );
    // It is told once.
    assert_eq!(t.show(), "");
    let out = t.hear(Progress::Done("Hello world".into()));
    assert!(
        out.contains(".translate 7 text=\"Hello world\\n\" who=\"gemma3 · Ollama\""),
        "{out}"
    );
    assert!(!out.contains("panel"), "{out}");

    // The next one takes the place of the last.
    translate(&mut t, 8, &[]);
    let old = t.jobs.lock().unwrap().last().unwrap().number;
    let out = translate(&mut t, 9, &[]);
    assert!(out.contains(".translate 8 error=cancelled"), "{out}");
    t.writing.hear(old, Progress::Done("Old".into()));
    assert_eq!(t.show(), "");
    t.writing.stop_translation("tr:app");
    assert!(t.show().contains(".translate 9 error=cancelled"));
    translate(&mut t, 10, &[val("notes", "World = Erde")]);
    let Task::Write { prompt, .. } = t.task() else {
        panic!("nobody has to be asked");
    };
    assert!(prompt.system.ends_with("World = Erde"));
    t.writing.stop_translation("tr:app");
    assert!(t.writing.translations.is_empty());
}

#[test]
fn translations_need_consent() {
    let local = [byo_kit::out::flag("local")];
    let mut t = Test::new("agent:claude");
    // Nobody is asked while they type.
    let out = translate(&mut t, 1, &local);
    assert!(out.contains(".translate 1 error=leaves"), "{out}");
    assert_eq!(t.count(), 0);
    translate(&mut t, 2, &[]);
    assert_eq!(t.task(), Task::FindHere);
    let out = t.hear(Progress::Here(None));
    assert!(
        out.contains("+alert translate-") && out.contains("Send text to Anthropic?"),
        "{out}"
    );
    assert!(out.contains("only-people"), "{out}");
    assert_eq!(t.count(), 1);
    let id = format!(
        "translate-{}",
        t.writing.translations.keys().last().unwrap()
    );
    let props = [val("button", "cancel")];
    assert_eq!(t.writing.event("press", &id, &props), Some(true));
    let out = t.show();
    assert!(
        out.contains("-alert translate-") && out.contains(".translate 2 error=cancelled"),
        "{out}"
    );
    translate(&mut t, 3, &[]);
    t.hear(Progress::Here(None));
    let id = format!(
        "translate-{}",
        t.writing.translations.keys().last().unwrap()
    );
    t.writing.event("press", &id, &[val("button", "send")]);
    assert!(is_write(&t.task()));
    // Even now, it doesn't leave this computer if it says that.
    let out = translate(&mut t, 4, &local);
    assert!(out.contains(".translate 4 error=leaves"), "{out}");

    let mut t = Test::new("engine:ollama");
    t.set("allowed", "ollama-cloud");
    translate(&mut t, 5, &local);
    assert!(matches!(
        t.task(),
        Task::Write {
            may_leave: false,
            ..
        }
    ));
    let out = t.hear(Progress::Leaves);
    assert!(out.contains(".translate 5 error=leaves"), "{out}");
}
