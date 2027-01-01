//! What people see of LocalSend: who is nearby, questions, how far something is, and what has arrived.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::text;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use byo_kit::{formats, opening};

use super::receive::{self, Phase as Taking};
use super::send::{self, Phase};
use super::{Local, Near};
use crate::names::line;
use crate::send::LONGEST_TEXT;
use crate::service::{After, DOMAIN, Extra, MAIN, id_of};
use crate::words::{What, left_out, quoted};

/// What the names of devices begin with
const DEVICE: &str = "localsend-";
const SETTING: &str = "set-localsend";
const MOST_PATHS: usize = 1000;

/// What does the work. Nothing of it waits.
pub trait Work {
    fn tick(&self);
    fn look(&self);
    fn set_receiving(&self, is_receiving: bool);
    fn set_name(&self, name: &str);
    fn near(&self) -> Vec<Near>;
    fn send(&self, to: &str, paths: Vec<PathBuf>, text: Option<String>) -> Option<String>;
    fn unlock(&self, id: &str, pin: &str);
    fn cancel(&self, id: &str);
    fn accept(&self, id: &str);
    fn refuse(&self, id: &str);
    fn sending(&self) -> Vec<send::View>;
    fn receiving(&self) -> Vec<receive::View>;
}

impl Work for Arc<Local> {
    fn tick(&self) {
        Local::tick(self);
    }

    fn look(&self) {
        Local::look(self);
    }

    fn set_receiving(&self, is_receiving: bool) {
        Local::set_receiving(self, is_receiving);
    }

    fn set_name(&self, name: &str) {
        Local::set_name(self, name);
    }

    fn near(&self) -> Vec<Near> {
        Local::near(self)
    }

    fn send(&self, to: &str, paths: Vec<PathBuf>, text: Option<String>) -> Option<String> {
        Local::send(self, to, paths, text)
    }

    fn unlock(&self, id: &str, pin: &str) {
        Local::unlock(self, id, pin);
    }

    fn cancel(&self, id: &str) {
        Local::cancel(self, id);
    }

    fn accept(&self, id: &str) {
        self.inbox.accept(id);
    }

    fn refuse(&self, id: &str) {
        self.inbox.refuse(id);
    }

    fn sending(&self) -> Vec<send::View> {
        Local::sending(self)
    }

    fn receiving(&self) -> Vec<receive::View> {
        self.inbox.views()
    }
}

/// Something that is sent once someone has agreed that others could read it
struct Plain {
    to: String,
    paths: Vec<PathBuf>,
    text: Option<String>,
}

pub struct Desk<W: Work> {
    out: SharedOut,
    work: W,
    name: String,
    near: Vec<Near>,
    sending: BTreeMap<String, send::View>,
    receiving: BTreeMap<String, receive::View>,
    plain: BTreeMap<String, Plain>,
    next: u64,
    /// Alerts and tasks that are there
    alerts: BTreeSet<String>,
    tasks: BTreeSet<String>,
}

type Refusal = (&'static str, &'static str);

/// What it is, such as `“Plan.pdf”` or `3 items`
fn what(names: &[String], items: usize, is_text: bool) -> What {
    match names {
        _ if is_text => What::Text,
        [one] => What::One(line(one, 60)),
        _ => What::Many(items as u64),
    }
}

impl<W: Work> Desk<W> {
    pub fn new(out: SharedOut, work: W) -> Self {
        let props = [
            val("domain", DOMAIN),
            val("key", "localsend"),
            val("default", "false"),
        ];
        out.batch(|em| em.upsert("setting", SETTING, &props));
        Self {
            out,
            work,
            name: String::new(),
            near: Vec::new(),
            sending: BTreeMap::new(),
            receiving: BTreeMap::new(),
            plain: BTreeMap::new(),
            next: 0,
            alerts: BTreeSet::new(),
            tasks: BTreeSet::new(),
        }
    }

    fn put(&mut self, id: &str, alert: Alert) {
        self.out.page(|page| alert.put(id, page));
        self.alerts.insert(id.to_owned());
    }

    fn close(&mut self, id: &str) {
        if self.alerts.remove(id) {
            self.out.batch(|em| em.destroy("alert", id));
        }
    }

    // -- Sending ----------------------------------------------------------------------------------------

    /// `None` if it isn't for a device with LocalSend
    fn wanted(&mut self, props: &[Prop]) -> Option<Result<(), Refusal>> {
        let to = get(props, "to").filter(|t| !t.contains('\n'))?;
        let to = id_of(to).strip_prefix(DEVICE)?.to_owned();
        let some = |name: &str| {
            get(props, name)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
        };
        let paths = get(props, "paths").unwrap_or_default().split('\n');
        let paths: Vec<PathBuf> = paths.filter(|p| !p.is_empty()).map(PathBuf::from).collect();
        let text = some("url")
            .or_else(|| some("text"))
            .filter(|_| paths.is_empty());
        let Some(near) = self.near.iter().find(|n| n.id == to) else {
            return Some(Err((
                "unknown-device",
                tr!("This device isn’t nearby any more."),
            )));
        };
        Some(if paths.iter().any(|p| !p.is_absolute()) {
            Err(("files", tr!("These files aren’t on this computer.")))
        } else if paths.len() > MOST_PATHS {
            Err((
                "files",
                tr!("These are too many files. Put them in a folder first."),
            ))
        } else if paths.is_empty() && text.is_none() {
            Err(("nothing", tr!("There is nothing to send.")))
        } else if text.as_ref().is_some_and(|t| t.len() > LONGEST_TEXT) {
            Err((
                "too-long",
                tr!("The text is too long. Save it as a file first."),
            ))
        } else if near.is_encrypted {
            self.send(&to, paths, text);
            Ok(())
        } else if !self.plain.is_empty() {
            Err(("busy", tr!("Answer the other question first.")))
        } else {
            let alert = Alert::new(&tr!("Send to “{device}” without encryption?", device = &*near.name))
                .text(tr!("Encryption is turned off in LocalSend on that device. Others in this network could read what you send."))
                .button("send", tr!("Send Anyway"))
                .cancel()
                .with("only-people", "true");
            self.next += 1;
            let id = self.next.to_string();
            self.put(&format!("lsplain-{id}"), alert);
            self.plain.insert(id, Plain { to, paths, text });
            Ok(())
        })
    }

    fn send(&mut self, to: &str, paths: Vec<PathBuf>, text: Option<String>) {
        if self.work.send(to, paths, text).is_none() {
            self.fail(tr!("This device isn’t nearby any more."));
        }
    }

    fn fail(&mut self, why: &str) {
        self.put("lsfail", Alert::new(tr!("Nothing was sent")).text(why));
    }

    // -- How it is --------------------------------------------------------------------------------------

    fn show(&mut self) {
        let near = self.work.near();
        if near != self.near {
            let gone = self
                .near
                .iter()
                .filter(|n| !near.iter().any(|o| o.id == n.id));
            self.out.batch(|em| {
                for one in gone {
                    em.destroy("localsend-device", &format!("{DEVICE}{}", one.id))?;
                }
                for one in near.iter().filter(|n| !self.near.contains(n)) {
                    let kind = match &*one.kind {
                        "mobile" => "phone",
                        "server" | "headless" => "server",
                        _ => "computer",
                    };
                    let mut props = vec![val("name", &*one.name), val("kind", kind)];
                    if !one.is_encrypted {
                        props.push(flag("unencrypted"));
                    }
                    em.upsert("localsend-device", &format!("{DEVICE}{}", one.id), &props)?;
                }
                Ok(())
            });
            self.near = near;
        }
        let (sending, receiving) = (self.work.sending(), self.work.receiving());
        self.sending
            .retain(|id, _| sending.iter().any(|v| v.id == *id));
        self.receiving
            .retain(|id, _| receiving.iter().any(|v| v.id == *id));
        for view in sending {
            if self.sending.get(&view.id) != Some(&view) {
                self.show_sending(&view);
                self.sending.insert(view.id.clone(), view);
            }
        }
        for view in receiving {
            let before = self.receiving.get(&view.id);
            if before != Some(&view) {
                let was_over = before.is_some_and(|b| b.phase.is_over());
                self.show_receiving(&view, was_over);
                self.receiving.insert(view.id.clone(), view);
            }
        }
    }

    /// A `task`, or none if `state` is empty
    fn task(
        &mut self,
        id: &str,
        state: &str,
        title: &str,
        status: &str,
        (done, total): (u64, u64),
    ) {
        let id = format!("task-{id}");
        if state.is_empty() {
            if self.tasks.remove(&id) {
                self.out.batch(|em| em.destroy("task", &id));
            }
            return;
        }
        let icon = match id.starts_with("task-ls-out-") {
            true => "sf:arrow.up.circle fd:document-send",
            false => "sf:arrow.down.circle fd:document-save",
        };
        let mut props = vec![
            val("title", title),
            val("status", status),
            val("state", state),
            val("icon", icon),
        ];
        if state == "running" && total > 0 {
            props.push(val("done", done.to_string()));
            props.push(val("total", total.to_string()));
            props.push(val("unit", "bytes"));
        }
        if matches!(state, "running" | "waiting") {
            props.push(val("can", "cancel"));
        }
        self.out.batch(|em| em.upsert("task", &id, &props));
        self.tasks.insert(id);
    }

    fn show_sending(&mut self, view: &send::View) {
        let who = &view.to;
        let what = what(&view.names, view.items, view.names.is_empty());
        let (state, status) = match view.phase {
            Phase::Preparing => ("running", tr!("To “{device}”", device = &**who)),
            Phase::Sending => (
                "running",
                tr!("To “{device}” with LocalSend", device = &**who),
            ),
            Phase::Waiting => (
                "waiting",
                tr!("Waiting for “{device}” to accept", device = &**who),
            ),
            Phase::Pin => ("waiting", tr!("“{device}” wants a PIN", device = &**who)),
            Phase::Done if view.left_out > 0 => ("done", left_out(view.left_out as u64)),
            Phase::Done => ("done", tr!("To “{device}”", device = &**who)),
            Phase::Refused => ("failed", tr!("“{device}” declined.", device = &**who)),
            Phase::Failed => ("failed", view.problem.clone()),
            Phase::Cancelled => ("", String::new()),
        };
        let title = match state {
            "done" => what.sent(),
            "failed" => what.not_sent(),
            _ => what.sending(),
        };
        self.task(
            &format!("ls-out-{}", view.id),
            state,
            &title,
            &status,
            (view.done, view.total),
        );
        let alert = format!("lspin-{}", view.id);
        let is_asked = self.alerts.contains(&alert);
        if view.phase == Phase::Pin && !is_asked {
            let question = Alert::new(&tr!("Enter the PIN of “{device}”", device = &**who))
                .text(tr!("LocalSend on that device only takes files with a PIN."))
                .field("", tr!("PIN"))
                .button("send", tr!("Send"))
                .cancel();
            self.put(&alert, question);
        } else if view.phase != Phase::Pin {
            self.close(&alert);
        }
    }

    fn show_receiving(&mut self, view: &receive::View, was_over: bool) {
        let who = &view.from;
        let what = what(&view.names, view.items, view.text.is_some());
        let alert = format!("lsask-{}", view.id);
        if view.phase == Taking::Asking {
            let mut lines = Vec::new();
            match &view.text {
                Some(text) => lines.push(line(text, 200)),
                None => {
                    if view.names.len() > 1 {
                        let names: Vec<String> = view.names.iter().map(|n| line(n, 40)).collect();
                        lines.push(formats::names(&names, 5));
                    }
                    lines.push(formats::bytes(view.total));
                }
            }
            lines.push(
                tr!("It comes from LocalSend on a device in this network, which can use any name. Only accept it if you expect it.")
                    .into(),
            );
            let question = Alert::new(&what.accept(&quoted(who)))
                .text(&lines.join("\n\n"))
                .button("accept", tr!("Accept"))
                .button("cancel", tr!("Decline"))
                .with("only-people", "true");
            return self.put(&alert, question);
        }
        self.close(&alert);
        let (state, status) = match view.phase {
            Taking::Taking => (
                "running",
                tr!("From “{device}” with LocalSend", device = &**who),
            ),
            Taking::Failed => ("failed", view.problem.clone()),
            _ => ("", String::new()),
        };
        let title = match state {
            "failed" => what.not_received(),
            _ => what.receiving(),
        };
        self.task(
            &format!("ls-in-{}", view.id),
            state,
            &title,
            &status,
            (view.done, view.total),
        );
        if view.phase == Taking::Done && !was_over {
            self.arrived(view, &what);
        }
    }

    fn arrived(&self, view: &receive::View, what: &What) {
        let id = format!("lsnote-{}", view.id);
        let is_text = view.text.is_some();
        let body = match &view.text {
            Some(text) => line(text, 300),
            None => {
                let place = view
                    .got
                    .first()
                    .and_then(|p| p.parent())
                    .and_then(|p| p.file_name());
                let place = place.unwrap_or_default().to_string_lossy();
                what.is_in(&line(&place, 60))
            }
        };
        let mut props = vec![
            val("app", tr!("File Transfer")),
            val("icon", "sf:arrow.down.circle fd:document-save"),
            val(
                "summary",
                match is_text {
                    true => tr!("Text from {name}", name = &*view.from),
                    false => tr!("Files from {name}", name = &*view.from),
                },
            ),
            val("body", body),
            val("category", "transfer.complete"),
        ];
        if !is_text {
            props.push(flag("default"));
        }
        let label = if is_text {
            tr!("Copy")
        } else {
            tr!("Show in Files")
        };
        let action = format!("lsuse-{}", view.id);
        self.out.batch(|em| {
            em.upsert_with("notification", &id, &props, |em| {
                em.upsert("action", &action, &[val("label", label)])
            })
        });
    }

    // -- Events ------------------------------------------------------------------------------------------

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<After> {
        if id == SETTING {
            if kind == "change" {
                self.work.set_receiving(get(props, "value") == Some("true"));
            }
            return Some(After::Nothing);
        }
        if id == "lsfail" {
            self.close(id);
            return Some(After::Nothing);
        }
        if let Some(name) = id.strip_prefix("task-ls-") {
            let (way, name) = name.split_once('-')?;
            match (kind, way) {
                ("cancel", "out") => self.work.cancel(name),
                ("cancel", _) => self.work.refuse(name),
                ("close", _) => self.task(&format!("ls-{way}-{name}"), "", "", "", (0, 0)),
                _ => {}
            }
            return Some(After::Nothing);
        }
        let (what, name) = id.split_once('-')?;
        if !matches!(what, "lsplain" | "lspin" | "lsask" | "lsnote" | "lsuse") {
            return None;
        }
        let answer = if kind == "press" {
            Answer::of(props)
        } else {
            Answer::of(&[])
        };
        match (what, kind) {
            ("lsplain", "press" | "close") => {
                self.close(id);
                if let Some(plain) = self.plain.remove(name).filter(|_| answer.button == "send") {
                    self.send(&plain.to, plain.paths, plain.text);
                }
            }
            ("lspin", "press" | "close") => {
                self.close(id);
                match answer.button {
                    "send" => self.work.unlock(name, answer.text.trim()),
                    _ => self.work.cancel(name),
                }
            }
            ("lsask", "press" | "close") => {
                self.close(id);
                match answer.button {
                    "accept" => self.work.accept(name),
                    _ => self.work.refuse(name),
                }
            }
            ("lsnote" | "lsuse", "activate" | "close") => {
                self.out
                    .batch(|em| em.destroy("notification", &format!("lsnote-{name}")));
                return Some(match kind {
                    "activate" => self.use_received(name, props),
                    _ => After::Nothing,
                });
            }
            _ => {}
        }
        Some(After::Nothing)
    }

    fn use_received(&self, id: &str, props: &[Prop]) -> After {
        let Some(view) = self.receiving.get(id) else {
            return After::Nothing;
        };
        if let Some(text) = &view.text {
            let seat = get(props, "seat").unwrap_or_default();
            return After::Copy(text.clone(), seat.to_owned());
        }
        let mut asked = opening::asked_by(props);
        let paths: Vec<_> = view
            .got
            .iter()
            .take(100)
            .map(|p| p.to_string_lossy())
            .collect();
        asked.push(val("paths", paths.join("\n")));
        After::Ask("launch", "apps:byo-explorer", asked)
    }
}

impl<W: Work> Extra for Desk<W> {
    fn hear(&mut self, command: &Command, _: &ObjectTree) -> Option<After> {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let after = self.event(kind.as_str(), id_of(id), props)?;
                self.out
                    .batch(|em| em.ack(kind.as_str(), *seq, &[val("handled", "true")]));
                Some(after)
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "send" && targets.first().is_some_and(|t| id_of(t) == MAIN) => {
                let answer = match self.wanted(props)? {
                    Ok(()) => Vec::new(),
                    Err((word, text)) => vec![val("error", word), val("text", text)],
                };
                self.out.batch(|em| em.response("send", *seq, &answer));
                Some(After::Nothing)
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if id_of(target) == MAIN => {
                match kind.as_str() {
                    "send" => {
                        if let Err((_, why)) = self.wanted(props)? {
                            self.fail(why);
                        }
                    }
                    "find-nearby" => {
                        self.work.look();
                        self.show();
                    }
                    _ => return None,
                }
                Some(After::Nothing)
            }
            _ => None,
        }
    }

    fn speak(&mut self) {
        for view in self.sending.values().cloned().collect::<Vec<_>>() {
            self.show_sending(&view);
        }
        for view in self.receiving.values().cloned().collect::<Vec<_>>() {
            self.show_receiving(&view, true);
        }
    }

    fn look(&mut self, tree: &ObjectTree, _: Instant) {
        let own = tree.objects_of_type("link-account").into_iter().next();
        let name = own.map(|o| line(text(o, "name"), 60)).unwrap_or_default();
        if name != self.name {
            self.work.set_name(&name);
            self.name = name;
        }
        self.work.tick();
        self.show();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use byo::parser::parse;

    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        near: Rc<RefCell<Vec<Near>>>,
        /// What was done, in words
        did: Rc<RefCell<Vec<String>>>,
        sending: Rc<RefCell<Vec<send::View>>>,
        receiving: Rc<RefCell<Vec<receive::View>>>,
    }

    impl Fake {
        fn note(&self, text: String) {
            self.did.borrow_mut().push(text);
        }
    }

    impl Work for Fake {
        fn tick(&self) {}

        fn look(&self) {
            self.note("look".into());
        }

        fn set_receiving(&self, is_receiving: bool) {
            self.note(format!("receiving {is_receiving}"));
        }

        fn set_name(&self, name: &str) {
            self.note(format!("name {name}"));
        }

        fn near(&self) -> Vec<Near> {
            self.near.borrow().clone()
        }

        fn send(&self, to: &str, paths: Vec<PathBuf>, text: Option<String>) -> Option<String> {
            self.note(format!("send {to} {} {text:?}", paths.len()));
            Some("s1".into())
        }

        fn unlock(&self, id: &str, pin: &str) {
            self.note(format!("unlock {id} {pin}"));
        }

        fn cancel(&self, id: &str) {
            self.note(format!("cancel {id}"));
        }

        fn accept(&self, id: &str) {
            self.note(format!("accept {id}"));
        }

        fn refuse(&self, id: &str) {
            self.note(format!("refuse {id}"));
        }

        fn sending(&self) -> Vec<send::View> {
            self.sending.borrow().clone()
        }

        fn receiving(&self) -> Vec<receive::View> {
            self.receiving.borrow().clone()
        }
    }

    fn near(id: &str, is_encrypted: bool) -> Near {
        Near {
            id: id.into(),
            name: "Nice Orange".into(),
            kind: "mobile".into(),
            is_encrypted,
        }
    }

    #[test]
    fn sending() {
        let (out, take) = byo_kit::out::test_out();
        let work = Fake::default();
        let mut desk = Desk::new(out, work.clone());
        let tree = ObjectTree::new();
        let say = |desk: &mut Desk<Fake>, text: &str| {
            let mut last = None;
            for command in parse(text).unwrap() {
                last = desk.hear(&command, &tree);
            }
            (take(), last)
        };
        work.near.replace(vec![near("a", true), near("b", false)]);
        let (out, _) = say(&mut desk, ".find-nearby transfer:files");
        assert!(
            out.contains("+localsend-device localsend-a") && out.contains("kind=phone"),
            "{out}"
        );
        assert_eq!(out.matches("unencrypted").count(), 1, "{out}");
        let (_, after) = say(&mut desk, "?send 1 transfer:files to=device:x text=a");
        assert!(after.is_none());
        say(
            &mut desk,
            "?send 2 transfer:files to=transfer:localsend-a text=Hi",
        );
        // Others could read that, so someone has to know.
        let (out, _) = say(
            &mut desk,
            "?send 3 transfer:files to=transfer:localsend-b paths=\"/a\n/b\"",
        );
        assert!(out.contains("+alert lsplain-1"), "{out}");
        assert_eq!(*work.did.borrow(), ["look", "send a 0 Some(\"Hi\")"]);
        say(&mut desk, "!press 1 transfer:lsplain-1 button=send");
        assert_eq!(work.did.borrow()[2], "send b 2 None");
        for (to, word) in [
            ("localsend-z", "unknown-device"),
            ("localsend-a", "nothing"),
        ] {
            let (out, _) = say(
                &mut desk,
                &format!("?send 4 transfer:files to=transfer:{to}"),
            );
            assert!(out.contains(word), "{out}");
        }
        let mut view = send::View {
            id: "s1".into(),
            to: "Nice Orange".into(),
            names: vec!["a".into()],
            items: 1,
            phase: Phase::Pin,
            problem: String::new(),
            done: 0,
            total: 5,
            left_out: 0,
        };
        work.sending.replace(vec![view.clone()]);
        desk.look(&tree, Instant::now());
        let (out, _) = say(
            &mut desk,
            "!press 2 transfer:lspin-s1 button=send text=1234",
        );
        assert!(
            out.contains("+alert lspin-s1") && out.contains("+task task-ls-out-s1"),
            "{out}"
        );
        assert_eq!(work.did.borrow().last().unwrap(), "unlock s1 1234");
        view.phase = Phase::Cancelled;
        work.sending.replace(vec![view]);
        desk.look(&tree, Instant::now());
        let (out, _) = say(&mut desk, "!cancel 1 transfer:task-ls-out-s1");
        assert!(out.contains("-task task-ls-out-s1"), "{out}");
    }

    #[test]
    fn receiving() {
        let (out, take) = byo_kit::out::test_out();
        let work = Fake::default();
        let mut desk = Desk::new(out, work.clone());
        let tree = ObjectTree::new();
        let say = |desk: &mut Desk<Fake>, text: &str| {
            let mut last = None;
            for command in parse(text).unwrap() {
                last = desk.hear(&command, &tree);
            }
            (take(), last)
        };
        say(&mut desk, "!change 1 transfer:set-localsend value=true");
        assert_eq!(*work.did.borrow(), ["receiving true"]);
        let mut view = receive::View {
            id: "r1".into(),
            from: "Nice Orange".into(),
            names: vec!["x.txt".into()],
            items: 1,
            text: Some("Hi".into()),
            phase: Taking::Asking,
            problem: String::new(),
            done: 0,
            total: 2,
            got: Vec::new(),
        };
        work.receiving.replace(vec![view.clone()]);
        desk.look(&tree, Instant::now());
        let (out, _) = say(&mut desk, "!press 1 transfer:lsask-r1 button=accept");
        assert!(
            out.contains("+alert lsask-r1") && out.contains("only-people"),
            "{out}"
        );
        assert_eq!(work.did.borrow().last().unwrap(), "accept r1");
        view.phase = Taking::Done;
        work.receiving.replace(vec![view]);
        desk.look(&tree, Instant::now());
        let (out, after) = say(&mut desk, "!activate 1 transfer:lsuse-r1");
        assert!(out.contains("+notification lsnote-r1"), "{out}");
        assert_eq!(after, Some(After::Copy("Hi".into(), String::new())));
        // All else is for others.
        assert!(
            say(&mut desk, "!press 2 transfer:ask-a1 button=accept")
                .1
                .is_none()
        );
        assert!(say(&mut desk, "!cancel 1 transfer:task-out-a1").1.is_none());
    }
}
