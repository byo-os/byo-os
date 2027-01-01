//! What people see of links: a question before one is made, one with the link in it, and a notification when someone has
//! sent something.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::text;
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use byo_kit::{tr, trn};

use crate::links::{Got, Links, MOST_DAYS, MOST_USES, Phase, View, Wanted};
use crate::names::line;
use crate::outside::is_metered;
use crate::send::{LONGEST_TEXT, LONGEST_URL};
use crate::service::{After, DOMAIN, Extra, MAIN, id_of};
use crate::words::What;

const DAYS: u64 = 7;
const USES: u32 = 20;
/// So many questions can be open. Programs could ask for any number.
const QUESTIONS: usize = 3;
/// More than that over a network that may cost something is said before.
const LARGE: u64 = 100_000_000;

/// What makes links. Nothing of it waits.
pub trait Work {
    fn create(&self, wanted: Wanted) -> Option<String>;
    fn stop(&self, id: &str);
    fn views(&self) -> Vec<View>;
}

impl Work for Arc<Links> {
    fn create(&self, wanted: Wanted) -> Option<String> {
        Links::create(self, wanted)
    }

    fn stop(&self, id: &str) {
        Links::stop(self, id);
    }

    fn views(&self) -> Vec<View> {
        Links::views(self)
    }
}

struct Known {
    view: View,
    /// Someone waits for it since they have made it.
    is_new: bool,
    has_task: bool,
}

pub struct Desk<W: Work> {
    out: SharedOut,
    work: W,
    days: u64,
    uses: u32,
    next: u64,
    /// Those that someone has to agree to
    asked: BTreeMap<String, Wanted>,
    known: BTreeMap<String, Known>,
    /// What notifications show, by their names
    notes: BTreeMap<String, Vec<PathBuf>>,
    /// Links that were made since we run
    made: BTreeSet<String>,
    /// The alerts that are on the screen
    open: BTreeSet<String>,
}

/// What a link is about, such as `“Plan.pdf”`
fn what(view: &View) -> What {
    match &view.names[..] {
        [] => What::Text,
        names => What::of(names, view.files as u64),
    }
}

impl<W: Work> Desk<W> {
    pub fn new(out: SharedOut, work: W) -> Self {
        out.batch(|em| {
            for (id, key, default) in [
                ("set-days", "link-days", DAYS),
                ("set-uses", "link-uses", USES.into()),
            ] {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", default.to_string()),
                ];
                em.upsert("setting", id, &props)?;
            }
            Ok(())
        });
        Self {
            out,
            work,
            days: DAYS,
            uses: USES,
            next: 0,
            asked: BTreeMap::new(),
            known: BTreeMap::new(),
            notes: BTreeMap::new(),
            made: BTreeSet::new(),
            open: BTreeSet::new(),
        }
    }

    fn put(&mut self, id: &str, alert: Alert) {
        self.out.page(|page| alert.put(id, page));
        self.open.insert(id.to_owned());
    }

    fn close(&mut self, id: &str) {
        if self.open.remove(id) {
            self.out.batch(|em| em.destroy("alert", id));
        }
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    // -- Making one -----------------------------------------------------------------------------------------

    /// Someone has to agree to it, as whoever has the link gets everything.
    fn wanted(
        &mut self,
        props: &[Prop],
        tree: &ObjectTree,
    ) -> Result<(), (&'static str, &'static str)> {
        let some = |name: &str| {
            get(props, name)
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned)
        };
        let paths = get(props, "paths").unwrap_or_default().split('\n');
        let paths: Vec<PathBuf> = paths.filter(|p| !p.is_empty()).map(PathBuf::from).collect();
        let mut wanted = Wanted {
            ask: has(props, "ask"),
            note: line(&some("note").unwrap_or_default(), 500),
            text: some("text"),
            url: some("url"),
            is_near: has(props, "near"),
            days: self.days,
            uses: self.uses,
            paths,
            ..Wanted::default()
        };
        if wanted.ask {
            (wanted.paths, wanted.text, wanted.url) = (Vec::new(), None, None);
        } else if wanted.paths.is_empty() && wanted.text.is_none() && wanted.url.is_none() {
            return Err(("nothing", tr!("There is nothing to send.")));
        }
        if wanted.paths.iter().any(|p| !p.is_absolute()) {
            return Err(("files", tr!("These files aren’t on this computer.")));
        }
        let is_long = |text: &Option<String>, most| text.as_ref().is_some_and(|t| t.len() > most);
        if is_long(&wanted.text, LONGEST_TEXT) || is_long(&wanted.url, LONGEST_URL) {
            return Err((
                "too-long",
                tr!("The text is too long. Save it as a file first."),
            ));
        }
        if self.asked.len() >= QUESTIONS {
            return Err(("busy", tr!("Answer the other question first.")));
        }
        self.next += 1;
        let alert = if wanted.ask {
            let text = trn!(
                "Anyone with the link can send you files for {count} day. They go to your folder for received files.",
                "Anyone with the link can send you files for {count} days. They go to your folder for received files.",
                self.days
            );
            Alert::new(tr!("Create a link for sending you files?"))
                .text(&text)
                .with("field", &wanted.note)
                .with("placeholder", tr!("What do you need?"))
        } else {
            let name = |p: &PathBuf| line(&p.file_name().unwrap_or_default().to_string_lossy(), 60);
            let what = match &wanted.paths[..] {
                [] => What::Text,
                [one] => What::One(name(one)),
                some => What::Many(some.len() as u64),
            };
            let times = trn!("up to {count} time", "up to {count} times", self.uses);
            // Translators: {times} is such as “up to 3 times”.
            let mut text = trn!(
                "Anyone with the link can get it for {count} day, {times}.",
                "Anyone with the link can get it for {count} days, {times}.",
                self.days,
                times
            );
            let size = |p: &PathBuf| {
                std::fs::metadata(p).map_or(0, |m| if m.is_dir() { LARGE } else { m.len() })
            };
            if is_metered(tree) && wanted.paths.iter().map(size).sum::<u64>() >= LARGE {
                text = format!("{text} {}", tr!("You’re using mobile data."));
            }
            Alert::new(&what.link()).text(&text)
        };
        let id = self.next.to_string();
        let alert = alert
            .check(tr!("Only in this network"))
            .button("create", tr!("Create Link"))
            .cancel()
            .with("only-people", "true");
        self.put(&format!("make-{id}"), alert);
        self.asked.insert(id, wanted);
        Ok(())
    }

    fn make(&mut self, id: &str, answer: Answer, tree: &ObjectTree) {
        let Some(mut wanted) = self.asked.remove(id) else {
            return;
        };
        self.close(&format!("make-{id}"));
        if answer.button != "create" {
            return;
        }
        wanted.is_near |= answer.is_checked;
        if wanted.ask {
            wanted.note = line(answer.text.trim(), 500);
        }
        let own = tree.objects_of_type("link-account").into_iter().next();
        wanted.from = own.map(|o| line(text(o, "name"), 60)).unwrap_or_default();
        match self.work.create(wanted) {
            Some(id) => drop(self.made.insert(id)),
            None => {
                let alert = Alert::new(tr!("The link couldn’t be created")).text(tr!(
                    "There are too many links. Stop sharing one of them first."
                ));
                self.put("full", alert);
            }
        }
    }

    // -- How they are ---------------------------------------------------------------------------------------

    fn show(&mut self) {
        let views = self.work.views();
        let gone = self
            .known
            .keys()
            .filter(|id| !views.iter().any(|v| v.id == **id));
        for id in gone.cloned().collect::<Vec<_>>() {
            let has_task = self.known.remove(&id).is_some_and(|k| k.has_task);
            self.made.remove(&id);
            self.out.batch(|em| {
                if has_task {
                    em.destroy("task", &format!("task-link-{id}"))?;
                }
                em.destroy("web-link", &format!("link-{id}"))
            });
            self.close(&format!("link-{id}"));
        }
        for view in views {
            let before = self
                .known
                .get(&view.id)
                .map(|k| (k.view.clone(), k.is_new, k.has_task));
            if before.as_ref().is_some_and(|(b, ..)| *b == view) {
                continue;
            }
            let (before, was_new, had_task) = match before {
                Some((view, is_new, has_task)) => (Some(view), is_new, has_task),
                None => (None, self.made.contains(&view.id), false),
            };
            self.show_one(&view);
            let has_task = self.show_task(&view, had_task);
            let is_new = was_new && view.phase == Phase::Preparing;
            if was_new && !is_new {
                self.show_link(&view);
            }
            // What had arrived before a restart isn't new.
            let known = before.map_or(view.got.len(), |b| b.got.len());
            for got in view.got.iter().skip(known) {
                self.arrived(got);
            }
            self.known.insert(
                view.id.clone(),
                Known {
                    view,
                    is_new,
                    has_task,
                },
            );
        }
    }

    /// The link itself isn't in there, as others may see the object who shouldn't have what is behind it.
    fn show_one(&self, view: &View) {
        let state = match view.phase {
            Phase::Preparing if !view.waits.is_empty() => "waiting",
            Phase::Preparing => "preparing",
            Phase::Ready => "ready",
            Phase::Failed => "failed",
        };
        let problem = if view.problem.is_empty() {
            &view.waits
        } else {
            &view.problem
        };
        let mut props = vec![
            val(
                "name",
                match &view.names[..] {
                    _ if view.ask => tr!("Files for you").to_owned(),
                    [] => tr!("Text").to_owned(),
                    _ => what(view).name(),
                },
            ),
            val("kind", if view.ask { "ask" } else { "send" }),
            val("state", state),
            val("until", view.until.to_string()),
            val("got", view.got.len().to_string()),
        ];
        if view.is_near {
            props.push(flag("near"));
        }
        if !problem.is_empty() {
            props.push(val("text", &**problem));
        }
        self.out
            .batch(|em| em.upsert("web-link", &format!("link-{}", view.id), &props));
    }

    /// Returns whether there is one now.
    fn show_task(&self, view: &View, had_task: bool) -> bool {
        let id = format!("task-link-{}", view.id);
        if view.phase != Phase::Preparing || view.ask || (view.total == 0 && view.waits.is_empty())
        {
            if had_task {
                self.out.batch(|em| em.destroy("task", &id));
            }
            return false;
        }
        let is_waiting = !view.waits.is_empty();
        let status = if is_waiting {
            &*view.waits
        } else {
            tr!("Uploading for a link")
        };
        let props = [
            val("title", what(view).sending()),
            val("status", status),
            val("state", if is_waiting { "waiting" } else { "running" }),
            val("icon", "sf:link fd:insert-link"),
            val("done", view.done.to_string()),
            val("total", view.total.to_string()),
            val("unit", "bytes"),
            val("can", "cancel"),
        ];
        self.out.batch(|em| em.upsert("task", &id, &props));
        true
    }

    fn show_link(&mut self, view: &View) {
        let id = format!("link-{}", view.id);
        if view.link.is_none() {
            let why = if view.problem.is_empty() {
                tr!("The link isn’t ready yet.")
            } else {
                &view.problem
            };
            let title = match view.phase {
                Phase::Failed => tr!("The link couldn’t be created"),
                _ => tr!("The link can’t be used right now"),
            };
            return self.put(&id, Alert::new(title).text(why));
        }
        let title = match view.ask {
            true => tr!("The link for sending you files is ready").to_owned(),
            false => what(view).link_is_ready(),
        };
        let mut text = match view.ask {
            true => tr!("Whoever has it can send you files with a browser."),
            false => tr!("Whoever has it can open it with a browser."),
        }
        .to_owned();
        if view.is_near {
            let more = tr!("It only works in this network, while this computer is on.");
            text = format!("{text} {more}");
        }
        let alert = Alert::new(&title)
            .text(&text)
            .button("copy", tr!("Copy Link"))
            .danger("stop", tr!("Stop Sharing"))
            .button("cancel", tr!("Close"));
        self.put(&id, alert);
    }

    fn arrived(&mut self, got: &Got) {
        let who = if got.from.is_empty() {
            tr!("Someone")
        } else {
            &got.from
        };
        let id = format!("webnote-{}", got.id);
        let mut props = vec![
            val("app", tr!("File Transfer")),
            val("icon", "sf:arrow.down.circle fd:document-save"),
            val("summary", tr!("Files from your link")),
            val("category", "transfer.complete"),
        ];
        if got.paths.is_empty() {
            props.push(val(
                "body",
                tr!("{name} sent something that couldn’t be read.", name = who),
            ));
        } else {
            let place = got.paths[0]
                .parent()
                .and_then(|p| p.file_name())
                .unwrap_or_default();
            let what = match &got.paths[..] {
                [one] => What::One(line(
                    &one.file_name().unwrap_or_default().to_string_lossy(),
                    60,
                )),
                some => What::Many(some.len() as u64),
            };
            props.push(val("body", what.came(who, &place.to_string_lossy())));
            props.push(flag("default"));
        }
        self.out.batch(|em| em.upsert("notification", &id, &props));
        self.notes.insert(got.id.clone(), got.paths.clone());
    }

    // -- Events ------------------------------------------------------------------------------------------------

    fn copy(&self, id: &str, seat: &str) -> After {
        match self.known.get(id).and_then(|k| k.view.link.clone()) {
            Some(link) => After::Copy(link, seat.to_owned()),
            None => After::Nothing,
        }
    }

    fn stop(&mut self, id: &str) {
        self.work.stop(id);
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop], tree: &ObjectTree) -> Option<After> {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("change", "set-days") => {
                self.days = value.parse().unwrap_or(DAYS).clamp(1, MOST_DAYS);
                return Some(After::Nothing);
            }
            ("change", "set-uses") => {
                self.uses = value.parse().unwrap_or(USES).clamp(1, MOST_USES);
                return Some(After::Nothing);
            }
            ("press" | "close", "full") => {
                self.close("full");
                return Some(After::Nothing);
            }
            _ => {}
        }
        if let Some(name) = id.strip_prefix("make-") {
            if matches!(kind, "press" | "close") {
                let answer = if kind == "press" {
                    Answer::of(props)
                } else {
                    Answer::of(&[])
                };
                self.make(name, answer, tree);
            }
            return Some(After::Nothing);
        }
        if let Some(name) = id.strip_prefix("link-") {
            if !matches!(kind, "press" | "close") {
                return Some(After::Nothing);
            }
            self.close(id);
            let button = if kind == "press" {
                Answer::of(props).button
            } else {
                "cancel"
            };
            let is_over = self
                .known
                .get(name)
                .is_some_and(|k| k.view.phase == Phase::Failed);
            if button == "stop" || is_over {
                self.stop(name);
            }
            let seat = get(props, "seat").unwrap_or_default();
            return Some(if button == "copy" {
                self.copy(name, seat)
            } else {
                After::Nothing
            });
        }
        if let Some(name) = id.strip_prefix("task-link-") {
            if kind == "cancel" {
                self.stop(name);
            }
            return Some(After::Nothing);
        }
        let name = id.strip_prefix("webnote-")?;
        self.out.batch(|em| em.destroy("notification", id));
        let paths = self.notes.remove(name).unwrap_or_default();
        if kind == "activate" && !paths.is_empty() {
            let mut asked = opening::asked_by(props);
            let paths: Vec<_> = paths
                .iter()
                .take(100)
                .map(|p| p.to_string_lossy())
                .collect();
            asked.push(val("paths", paths.join("\n")));
            return Some(After::Ask("launch", "apps:byo-explorer", asked));
        }
        Some(After::Nothing)
    }
}

impl<W: Work> Extra for Desk<W> {
    fn hear(&mut self, command: &Command, tree: &ObjectTree) -> Option<After> {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let after = self.event(kind.as_str(), id_of(id), props, tree)?;
                self.out
                    .batch(|em| em.ack(kind.as_str(), *seq, &[val("handled", "true")]));
                Some(after)
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "web-link" => {
                let is_us = targets.first().is_some_and(|t| id_of(t) == MAIN);
                let answer = match is_us.then(|| self.wanted(props, tree)) {
                    Some(Ok(())) => Vec::new(),
                    Some(Err((word, text))) => vec![val("error", word), val("text", text)],
                    None => vec![val("error", "unknown")],
                };
                self.respond("web-link", *seq, &answer);
                Some(After::Nothing)
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if id_of(target) == MAIN => {
                let link = get(props, "link")
                    .map(id_of)
                    .and_then(|l| l.strip_prefix("link-"));
                match (kind.as_str(), link) {
                    ("web-link", _) => {
                        if let Err((_, why)) = self.wanted(props, tree) {
                            let alert = Alert::new(tr!("The link couldn’t be created")).text(why);
                            self.put("full", alert);
                        }
                    }
                    ("stop-link", Some(link)) => self.stop(link),
                    ("show-link", Some(link)) => {
                        if let Some(view) = self.known.get(link).map(|k| k.view.clone()) {
                            self.show_link(&view);
                        }
                    }
                    ("copy-link", Some(link)) => {
                        return Some(self.copy(link, get(props, "seat").unwrap_or_default()));
                    }
                    ("stop-link" | "show-link" | "copy-link", None) => {}
                    _ => return None,
                }
                Some(After::Nothing)
            }
            _ => None,
        }
    }

    fn look(&mut self, _: &ObjectTree, _: Instant) {
        self.show();
    }

    fn speak(&mut self) {
        for known in self.known.values() {
            self.show_one(&known.view);
            self.show_task(&known.view, known.has_task);
        }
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
        made: Rc<RefCell<Vec<Wanted>>>,
        stopped: Rc<RefCell<Vec<String>>>,
        views: Rc<RefCell<Vec<View>>>,
    }

    impl Work for Fake {
        fn create(&self, wanted: Wanted) -> Option<String> {
            self.made.borrow_mut().push(wanted);
            Some("k1".into())
        }

        fn stop(&self, id: &str) {
            self.stopped.borrow_mut().push(id.into());
        }

        fn views(&self) -> Vec<View> {
            self.views.borrow().clone()
        }
    }

    fn view(phase: Phase, ask: bool) -> View {
        View {
            id: "k1".into(),
            ask,
            names: vec!["Plan.pdf".into()],
            files: 1,
            phase,
            problem: String::new(),
            waits: String::new(),
            link: (phase == Phase::Ready).then(|| "https://a.org/drop#kx.secret".into()),
            is_near: false,
            until: 100,
            uses: 1,
            done: 1,
            total: 2,
            got: Vec::new(),
        }
    }

    #[test]
    fn making_and_copying() {
        let (out, take) = byo_kit::out::test_out();
        let work = Fake::default();
        let mut desk = Desk::new(out, work.clone());
        let tree = ObjectTree::new();
        let say = |desk: &mut Desk<Fake>, text: &str| -> (String, Option<After>) {
            let mut last = None;
            for command in parse(text).unwrap() {
                last = desk.hear(&command, &tree);
            }
            (take(), last)
        };
        let (out, _) = say(&mut desk, "?web-link 1 transfer:files paths=\"a\"");
        assert!(out.contains("error=files"), "{out}");
        let (out, _) = say(
            &mut desk,
            "?web-link 2 transfer:files paths=\"/a/Plan.pdf\"",
        );
        assert!(
            out.contains("+alert make-1") && out.contains("only-people"),
            "{out}"
        );
        assert!(work.made.borrow().is_empty());
        say(&mut desk, "!press 1 transfer:make-1 button=create checked");
        say(&mut desk, "!press 2 transfer:make-1 button=create checked");
        assert_eq!(work.made.borrow().len(), 1);
        assert!(work.made.borrow()[0].is_near);
        work.views.replace(vec![view(Phase::Preparing, false)]);
        desk.look(&tree, Instant::now());
        let (out, _) = say(&mut desk, "");
        assert!(
            out.contains("+task task-link-k1") && !out.contains("+alert"),
            "{out}"
        );
        work.views.replace(vec![view(Phase::Ready, false)]);
        desk.look(&tree, Instant::now());
        let (out, _) = say(&mut desk, "");
        assert!(
            out.contains("-task task-link-k1") && out.contains("+alert link-k1"),
            "{out}"
        );
        // Nobody sees it who doesn't have to.
        assert!(!out.contains("secret"), "{out}");
        let (_, after) = say(&mut desk, "!press 3 transfer:link-k1 button=copy");
        assert!(matches!(after, Some(After::Copy(link, _)) if link.ends_with("secret")));
        say(&mut desk, ".stop-link transfer:files link=transfer:link-k1");
        assert_eq!(*work.stopped.borrow(), ["k1"]);
        // All else is for others.
        let (_, after) = say(&mut desk, ".send transfer:files to=x");
        assert!(after.is_none());
        let (_, after) = say(&mut desk, "!press 4 transfer:ask-a1 button=accept");
        assert!(after.is_none());
    }

    #[test]
    fn what_has_arrived() {
        let (out, take) = byo_kit::out::test_out();
        let work = Fake::default();
        let mut desk = Desk::new(out, work.clone());
        let tree = ObjectTree::new();
        let got = |id: &str| Got {
            id: id.into(),
            from: "Ben".into(),
            paths: vec!["/home/ana/Downloads/a.txt".into()],
        };
        let mut one = view(Phase::Ready, true);
        one.got.push(got("old"));
        work.views.replace(vec![one.clone()]);
        desk.look(&tree, Instant::now());
        assert!(!take().contains("+notification"));
        one.got.push(got("new"));
        work.views.replace(vec![one]);
        desk.look(&tree, Instant::now());
        let out = take();
        assert!(
            out.contains("+notification webnote-new") && !out.contains("webnote-old"),
            "{out}"
        );
        assert!(out.contains("Ben sent “a.txt” to “Downloads”."), "{out}");
        let event = parse("!activate 1 transfer:webnote-new").unwrap();
        let after = desk.hear(&event[0], &tree);
        assert!(matches!(after, Some(After::Ask("launch", _, _))));
    }
}
